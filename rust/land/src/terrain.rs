//! The generated world, as a function of the seed and the position.
//!
//! Nothing is stored: any block can be worked out at any time. Everything uses 32-bit integers, so
//! the result is the same on every machine, and fast on the ESP32.

use crate::{
    ids::{biome, block},
    noise::{ONE, Octave},
};

/// The seed of worlds from before there was a choice.
pub const FIRST_SEED: u32 = 1;

/// Y coordinate of the lowest block.
pub const MIN_Y: i32 = -64;
/// Y coordinate of the highest water block.
pub const WATER_Y: i32 = 62;
/// Below this, stone is deepslate.
pub const DEEPSLATE_Y: i32 = 0;
/// Layers of dirt or sand between the surface block and the stone.
pub const FILLER: i32 = 3;

/// Trees stand in a grid of cells of this size, at most one in each.
const TREE_CELL: i32 = 4;
/// How far leaves reach from the trunk.
const TREE_RADIUS: i32 = 2;

/// The end of wild kelp, which doesn't grow much further.
const KELP_TOP: u16 = block::KELP + 22;
/// The most blocks of wild kelp on top of each other.
const HIGHEST_KELP: u16 = 10;
/// The most blocks of wild sugar cane on top of each other.
pub(crate) const HIGHEST_CANE: i32 = 4;

/// A bush full of berries.
const RIPE_BERRIES: u16 = block::SWEET_BERRY_BUSH + 3;

/// Whether a plant is two blocks high, given as its lower half. The state before is the upper one.
const fn is_tall(plant: u16) -> bool {
    use block::*;
    matches!(
        plant,
        SUNFLOWER | LILAC | ROSE_BUSH | PEONY | TALL_GRASS | LARGE_FERN | TALL_SEAGRASS
    )
}

const fn octave(salt: Salt, shift: u32, halvings: u32, times: i32) -> Octave {
    Octave {
        salt,
        shift,
        halvings,
        times,
    }
}

const LAND: [Octave; 7] = [
    octave(Salt::Land, 9, 0, 28),
    octave(Salt::Land, 8, 0, 14),
    octave(Salt::Land, 7, 1, 14),
    octave(Salt::Detail, 6, 0, 4),
    octave(Salt::Detail, 5, 0, 2),
    octave(Salt::Detail, 4, 0, 1),
    octave(Salt::Detail, 3, 1, 1),
];
/// Where mountains are.
const MOUNTAINS: [Octave; 2] = [
    octave(Salt::Mountains, 9, 0, 2),
    octave(Salt::Mountains, 8, 0, 1),
];
/// The shape of the mountains.
const RIDGES: [(Octave, i32); 3] = [
    (octave(Salt::Ridges, 7, 0, 1), 4),
    (octave(Salt::Ridges, 6, 0, 1), 2),
    (octave(Salt::Ridges, 5, 0, 1), 1),
];
const TEMPERATURE: [Octave; 2] = [
    octave(Salt::Temperature, 9, 0, 2),
    octave(Salt::Temperature, 7, 2, 1),
];
const HUMIDITY: [Octave; 2] = [
    octave(Salt::Humidity, 8, 0, 2),
    octave(Salt::Humidity, 6, 2, 1),
];

/// The average height of the land, in blocks above the sea as a fixed-point number.
const SEA_TO_LAND: i32 = 5 * ONE;

/// Mountains only rise away from the coast. Goes from 0 to [`ONE`].
fn inland(height: i32) -> i32 {
    ((height - 4 * ONE) >> 3).clamp(0, ONE)
}

/// Goes from 0 to [`ONE`]. Mountains only rise in some regions.
fn mountain_strength(noise: i32, inland: i32) -> i32 {
    ((noise - ONE / 8).clamp(0, ONE) * inland) >> 12
}

/// Turns the places where noise changes its sign into ridges.
fn ridge(noise: i32) -> i32 {
    (ONE / 2 - noise.abs()).max(0)
}

fn mountain_height(strength: i32, ridges: i32) -> i32 {
    ((strength * (ridges >> 1)) >> 12) * 45
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terrain {
    seed: u32,
}

/// Everything about one column of blocks, except for trees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    /// Y coordinate of the surface block. Under water, that is the sea floor.
    pub ground: i16,
    pub kind: Kind,
    /// What grows on the surface block, or air. Kelp and sugar cane are told as [`block::KELP`] or
    /// [`block::SUGAR_CANE`] and how high they are, and plants that are two blocks high as their
    /// lower half.
    pub plant: u16,
}

impl Column {
    /// Nothing but zeros, so that the firmware doesn't have to contain them.
    pub const EMPTY: Self = Self {
        ground: 0,
        kind: Kind::DeepOcean,
        plant: block::AIR,
    };

    /// Whether temperature and humidity matter for a column of this height, given as in
    /// [`Self::new`].
    fn has_climate(height: i32) -> bool {
        (3 * ONE..48 * ONE).contains(&height)
    }

    /// Whether the surface block is not that of the landscape. Grass is only white with snow on
    /// top.
    pub(crate) fn has_own_top(&self) -> bool {
        matches!(self.kind, Kind::SnowyPlains | Kind::Taiga) && self.plant != block::SNOW
    }

    /// The surface block.
    pub fn top(&self) -> u16 {
        match self.has_own_top() {
            true => block::GRASS_BLOCK,
            false => self.kind.look().top,
        }
    }

    /// How many blocks high the plant is, if there is one.
    pub(crate) fn plant_height(&self) -> i32 {
        const KELP: u16 = block::KELP + HIGHEST_KELP;
        const CANE: u16 = block::SUGAR_CANE + HIGHEST_CANE as u16;
        i32::from(match self.plant {
            block::KELP..=KELP => self.plant - block::KELP,
            block::SUGAR_CANE..=CANE => self.plant - block::SUGAR_CANE,
            plant => 1 + u16::from(is_tall(plant)),
        })
    }

    /// The blocks that grow on the ground, except for the highest one, and that one.
    pub(crate) fn stalk(&self) -> (u16, u16) {
        const KELP: u16 = block::KELP + HIGHEST_KELP;
        const CANE: u16 = block::SUGAR_CANE + HIGHEST_CANE as u16;
        match self.plant {
            block::KELP..=KELP => (block::KELP_PLANT, KELP_TOP),
            block::SUGAR_CANE..=CANE => (block::SUGAR_CANE, block::SUGAR_CANE),
            plant => (plant, plant - u16::from(is_tall(plant))),
        }
    }

    /// The block at a Y coordinate above the ground, without trees.
    fn above_ground(&self, y: i32) -> u16 {
        match self.part(y) {
            Some(plant) => plant,
            None if y <= WATER_Y => block::WATER,
            None => block::AIR,
        }
    }

    /// The part of the plant at a Y coordinate above the ground, if there is one.
    pub(crate) fn part(&self, y: i32) -> Option<u16> {
        let top = i32::from(self.ground) + self.plant_height();
        let (stalk, end) = self.stalk();
        let is_plant = y <= top && self.plant != block::AIR;
        is_plant.then_some(if y < top { stalk } else { end })
    }

    /// Whether leaves can be where the plant is. Half a plant would be left of higher ones.
    pub(crate) fn gives_way(&self) -> bool {
        self.plant_height() == 1
    }

    /// Whether it is as high as the water, so that there may be water beside it.
    fn is_shore(&self) -> bool {
        self.kind == Kind::Ocean && i32::from(self.ground) == WATER_Y
    }

    /// From fixed-point numbers, with the height in blocks above the sea, and a source of random
    /// numbers for the plants, see [`Kind::plant`].
    fn new(
        mut height: i32,
        temperature: i32,
        humidity: i32,
        random: impl Fn(Salt, u32) -> u32,
    ) -> Self {
        if height < 0 {
            height *= 2; // deeper oceans, with the same coast
        }
        // Keeps the sea floor and the peaks within bounds.
        let height = (height >> 12).clamp(-34, 110);
        let kind = match height {
            ..-16 => Kind::DeepOcean,
            -16..=0 => Kind::Ocean,
            1..=2 => Kind::Beach,
            65.. => Kind::Peaks,
            48.. => Kind::Hills,
            _ if temperature > ONE * 5 / 8 => Kind::Desert,
            _ if temperature < -ONE * 5 / 8 => {
                if humidity > 0 {
                    Kind::Taiga
                } else {
                    Kind::SnowyPlains
                }
            }
            _ if humidity > ONE / 2 => Kind::BirchForest,
            _ if humidity > 0 => Kind::Forest,
            _ => Kind::Plains,
        };
        Self {
            ground: (WATER_Y + height) as i16,
            kind,
            plant: match kind {
                Kind::DeepOcean | Kind::Ocean => sea_plant(kind, -height as u32, random),
                _ => kind.plant(random),
            },
        }
    }
}

/// What grows on the sea floor with some blocks of water above it.
fn sea_plant(kind: Kind, depth: u32, random: impl Fn(Salt, u32) -> u32) -> u16 {
    /// Kelp is common in most squares of this size.
    const WIDE_SHIFT: u32 = 5;
    if depth == 0 {
        return block::AIR;
    }
    let own = random(Salt::Plants, 0);
    let has_kelp = depth > 1
        && own & 3 == 0
        && random(Salt::Patches, PATCH_SHIFT) & 1 == 0
        && random(Salt::Patches, WIDE_SHIFT) & 3 != 0;
    if has_kelp {
        let height = 1 + (own >> 8) % u32::from(HIGHEST_KELP);
        block::KELP + height.min(depth - 1) as u16 // water has to be above it
    } else if own >> 4 & 7 == 0 {
        // Out of 256. The same share as in the original game.
        let tall = match kind {
            Kind::DeepOcean => 205,
            _ => 77,
        };
        match depth > 1 && own >> 7 & 0xFF < tall {
            true => block::TALL_SEAGRASS,
            false => block::SEAGRASS,
        }
    } else {
        block::AIR
    }
}

/// The kind of landscape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    DeepOcean,
    Ocean,
    Beach,
    Plains,
    Forest,
    BirchForest,
    Desert,
    SnowyPlains,
    Taiga,
    Hills,
    Peaks,
}

/// How a kind of landscape looks.
pub struct Look {
    pub biome: u8,
    /// The surface block.
    pub top: u16,
    /// The blocks right below it.
    pub filler: u16,
}

/// What comes down when it rains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Falls {
    Nothing,
    Rain,
    Snow,
}

impl Kind {
    /// What falls at some height. The original also lets the height of the first snow differ a bit
    /// from place to place.
    pub fn falls(self, y: i32) -> Falls {
        const SNOW_LINE: i32 = 120;
        match self {
            Kind::Desert => Falls::Nothing,
            Kind::SnowyPlains | Kind::Taiga | Kind::Peaks => Falls::Snow,
            Kind::Hills if y > SNOW_LINE => Falls::Snow,
            _ => Falls::Rain,
        }
    }

    pub const fn look(self) -> Look {
        use block::*;
        let (biome, top, filler) = match self {
            Kind::DeepOcean => (biome::DEEP_OCEAN, GRAVEL, GRAVEL),
            Kind::Ocean => (biome::OCEAN, SAND, SAND),
            Kind::Beach => (biome::BEACH, SAND, SAND),
            Kind::Plains => (biome::PLAINS, GRASS_BLOCK, DIRT),
            Kind::Forest => (biome::FOREST, GRASS_BLOCK, DIRT),
            Kind::BirchForest => (biome::BIRCH_FOREST, GRASS_BLOCK, DIRT),
            Kind::Desert => (biome::DESERT, SAND, SANDSTONE),
            Kind::SnowyPlains => (biome::SNOWY_PLAINS, SNOWY_GRASS_BLOCK, DIRT),
            Kind::Taiga => (biome::SNOWY_TAIGA, SNOWY_GRASS_BLOCK, DIRT),
            Kind::Hills => (biome::WINDSWEPT_HILLS, STONE, STONE),
            Kind::Peaks => (biome::SNOWY_SLOPES, SNOW_BLOCK, STONE),
        };
        Look { biome, top, filler }
    }

    /// The kind of tree that grows here, and its chance per cell in 1/256.
    const fn trees(self) -> Option<(TreeKind, u32)> {
        match self {
            Kind::Plains => Some((TreeKind::Oak, 3)),
            Kind::Forest => Some((TreeKind::Oak, 90)),
            Kind::BirchForest => Some((TreeKind::Birch, 80)),
            Kind::Desert => Some((TreeKind::Cactus, 5)),
            Kind::SnowyPlains => Some((TreeKind::Spruce, 3)),
            Kind::Taiga => Some((TreeKind::Spruce, 80)),
            _ => None,
        }
    }

    /// What grows on a column. The numbers from `random` are the same for all columns in a square
    /// whose sides are 2^n blocks long.
    ///
    /// A section has space for 16 different blocks. So there are only few kinds of plants in each
    /// chunk, and its number decides which ones. About as many chunks have them as in the original
    /// game.
    fn plant(self, random: impl Fn(Salt, u32) -> u32) -> u16 {
        use block::*;
        let own = random(Salt::Plants, 0);
        let patch = || random(Salt::Patches, PATCH_SHIFT);
        let chunk = || random(Salt::Patches, 4);
        match (self, own & 0xFF) {
            (Kind::Plains | Kind::Forest | Kind::BirchForest, 0..26) => {
                self.rare_plant(own >> 8, patch(), chunk())
            }
            (Kind::Plains | Kind::Forest | Kind::BirchForest, 26..29) => match chunk() >> 28 {
                0..6 => DANDELION,
                6..12 => POPPY,
                _ if matches!(self, Kind::Plains) => OXEYE_DAISY,
                _ => AIR,
            },
            (Kind::Desert, 0..3) => match (chunk() % 3, own >> 8 & 1) {
                (0, 0) => SHORT_DRY_GRASS,
                (0, _) => TALL_DRY_GRASS,
                _ => DEAD_BUSH,
            },
            (Kind::Taiga, _) if own & 3 == 0 && patch() & 0xFF == 0 => RIPE_BERRIES,
            (Kind::Taiga, 1..3) | (Kind::SnowyPlains, 0..8) => SHORT_GRASS,
            (Kind::Taiga, 3..10) => FERN,
            (Kind::Taiga, 10..34) => match chunk() % 5 {
                0 => LARGE_FERN,
                1 => BROWN_MUSHROOM,
                _ => SNOW,
            },
            (Kind::SnowyPlains | Kind::Taiga, _) => SNOW,
            _ => AIR,
        }
    }

    /// Short grass, or what grows in its place in some chunks.
    ///
    /// The original has more of most plants. But in the worlds that exist, there must be nothing
    /// new where there was nothing before, or it would float where someone has dug.
    fn rare_plant(self, own: u32, patch: u32, chunk: u32) -> u16 {
        use block::*;
        const FLOWERS: [u16; 6] = [
            AZURE_BLUET,
            CORNFLOWER,
            ORANGE_TULIP,
            PINK_TULIP,
            RED_TULIP,
            WHITE_TULIP,
        ];
        if patch & 0x1FF == 0 {
            return PUMPKIN;
        }
        let is_open = matches!(self, Kind::Plains);
        let special = match chunk & 0xFF {
            0 => BROWN_MUSHROOM,
            1 if chunk & 0x100 == 0 => RED_MUSHROOM,
            2..34 if is_open => FLOWERS[(chunk >> 16 & 0xFF) as usize % FLOWERS.len()],
            34..90 if is_open => TALL_GRASS,
            90..98 if is_open => SUNFLOWER,
            2..6 => LILAC,
            6..10 => ROSE_BUSH,
            10..14 => PEONY,
            14..22 => LILY_OF_THE_VALLEY,
            98..162 if own & 2 == 0 => BUSH,
            _ => SHORT_GRASS,
        };
        if own & 1 == 0 && special != SHORT_GRASS {
            return special;
        }
        let cover = match self {
            Kind::Forest => LEAF_LITTER,
            Kind::BirchForest => WILDFLOWERS,
            _ => return SHORT_GRASS,
        };
        if patch >> 12 & 1 == 1 || is_tall(special) {
            return SHORT_GRASS;
        }
        let (facing, more) = (chunk >> 9 & 3, 1 + (chunk >> 11) % 3);
        cover + (4 * facing + more) as u16
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TreeKind {
    /// 0 stands for no tree in memory, as with `Mark` in `mc-core`.
    Oak = 1,
    Birch,
    Spruce,
    Cactus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tree {
    pub x: i32,
    pub z: i32,
    /// Y coordinate of the surface block it stands on.
    pub ground: i32,
    /// Blocks of trunk.
    height: i32,
    kind: TreeKind,
}

impl Tree {
    /// Y coordinate of the highest block.
    pub fn top(&self) -> i32 {
        self.ground + self.height + i32::from(self.kind != TreeKind::Cactus)
    }

    /// The blocks of the trunk and the leaves.
    pub fn blocks(&self) -> (u16, u16) {
        match self.kind {
            TreeKind::Oak => (block::OAK_LOG, block::OAK_LEAVES),
            TreeKind::Birch => (block::BIRCH_LOG, block::BIRCH_LEAVES),
            TreeKind::Spruce => (block::SPRUCE_LOG, block::SPRUCE_LEAVES),
            TreeKind::Cactus => (block::CACTUS, block::AIR),
        }
    }

    /// Whether the trunk reaches a Y coordinate above the ground.
    pub fn has_trunk(&self, y: i32) -> bool {
        y <= self.ground + self.height
    }

    /// The leaves at a Y coordinate, if there are any: how far they reach from the trunk along X or
    /// Z, and how far along both together.
    pub fn leaves(&self, y: i32) -> Option<(i32, i32)> {
        let below_top = self.ground + self.height - y;
        match self.kind {
            TreeKind::Oak | TreeKind::Birch => match below_top {
                -1 => Some((1, 1)),
                0 => Some((1, 2)),
                1 | 2 => Some((2, 3)),
                _ => None,
            },
            TreeKind::Spruce => match below_top {
                -1 => Some((0, 0)),
                0 | 2 | 4 => Some((1, 1)),
                1 | 3 | 5 if below_top < self.height - 1 => Some((2, 3)),
                _ => None,
            },
            TreeKind::Cactus => None,
        }
    }

    /// The block at an offset from the trunk and a Y coordinate, if the tree has one there.
    pub fn block(&self, dx: i32, y: i32, dz: i32) -> Option<u16> {
        let (log, leaves) = self.blocks();
        if (dx, dz) == (0, 0) && y > self.ground && self.has_trunk(y) {
            return Some(log);
        }
        let (dx, dz) = (dx.abs(), dz.abs());
        let (radius, both) = self.leaves(y)?;
        (dx.max(dz) <= radius && dx + dz <= both).then_some(leaves)
    }
}

/// Different numbers for each use of the seed, so that they are independent.
#[derive(Clone, Copy)]
pub enum Salt {
    Land = 1,
    Mountains,
    Ridges,
    Detail,
    Temperature,
    Humidity,
    Plants,
    Trees,
    Ores,
    Herds,
    Patches,
    Start,
}

/// Some plants only grow in certain squares with sides of 2^3 blocks.
const PATCH_SHIFT: u32 = 3;

/// A column of blocks with the trees that reach into it.
pub struct Pillar {
    x: i32,
    z: i32,
    pub column: Column,
    trees: [Option<Tree>; 4],
}

impl Pillar {
    /// From all trees that may be near it.
    pub(crate) fn new(
        x: i32,
        z: i32,
        column: Column,
        all_trees: impl Iterator<Item = Tree>,
    ) -> Self {
        let mut trees = [None; 4]; // as many cells of the grid can reach into one column
        let reach = |from: i32, to: i32| from.abs_diff(to) <= TREE_RADIUS as u32;
        let near = all_trees.filter(|tree| reach(tree.x, x) && reach(tree.z, z));
        for (place, tree) in trees.iter_mut().zip(near) {
            *place = Some(tree);
        }
        Self {
            x,
            z,
            column,
            trees,
        }
    }

    pub fn block(&self, y: i32) -> u16 {
        let ground = i32::from(self.column.ground);
        let look = self.column.kind.look();
        if y == MIN_Y {
            return block::BEDROCK;
        } else if y < ground - FILLER {
            return if y < DEEPSLATE_Y {
                block::DEEPSLATE
            } else {
                block::STONE
            };
        } else if y < ground {
            return look.filler;
        } else if y == ground {
            return self.column.top();
        } else if y <= WATER_Y {
            return self.column.above_ground(y); // no tree stands there
        }
        let mut trees = self.trees.iter().flatten();
        let found = trees.find_map(|tree| {
            let (dx, dz) = (self.x - tree.x, self.z - tree.z);
            let is_trunk = (dx, dz) == (0, 0);
            Some((tree.block(dx, y, dz)?, is_trunk))
        });
        match (found, self.column.part(y)) {
            (Some((_, false)), Some(part)) if !self.column.gives_way() => part,
            (Some((block, _)), _) => block,
            _ => self.column.above_ground(y),
        }
    }

    /// Y coordinate above which there is only air.
    pub fn top(&self) -> i32 {
        let plant = i32::from(self.column.ground) + self.column.plant_height();
        let trees = self.trees.iter().flatten().map(Tree::top);
        trees.max().unwrap_or(plant).max(plant).max(WATER_Y)
    }
}

impl Terrain {
    pub const fn new(seed: u32) -> Self {
        Self { seed }
    }

    pub const fn seed(&self) -> u32 {
        self.seed
    }

    /// A repeatable random number for a position.
    pub fn random(&self, salt: Salt, x: i32, z: i32) -> u32 {
        let mut h = self.seed ^ (salt as u32).wrapping_mul(0x9E37_79B9);
        h = (h ^ x as u32).wrapping_mul(0x85EB_CA77);
        h ^= h >> 15;
        h = (h ^ z as u32).wrapping_mul(0xC2B2_AE3D);
        h ^= h >> 13;
        h = h.wrapping_mul(0x27D4_EB2F);
        h ^ h >> 16
    }

    /// Works out one column. [`Self::chunk`] does the same for a whole chunk.
    pub fn column(&self, x: i32, z: i32) -> Column {
        let mut column = self.land(x, z);
        if column.is_shore()
            && let Some(cane) = self.cane(x, z, |x, z| self.land(x, z).ground)
        {
            column.plant = cane;
        }
        column
    }

    /// The sugar cane on a shore, as in [`Column::plant`]. It needs water beside it.
    fn cane(&self, x: i32, z: i32, ground: impl Fn(i32, i32) -> i16) -> Option<u16> {
        let patch = self.random(Salt::Patches, x >> PATCH_SHIFT, z >> PATCH_SHIFT);
        let own = self.random(Salt::Plants, x, z);
        let is_lucky = patch & 3 == 0 && own & 1 == 0;
        let is_wet = |(dx, dz)| {
            let ground = ground(x.wrapping_add(dx), z.wrapping_add(dz));
            i32::from(ground) < WATER_Y
        };
        let can_grow = is_lucky && [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().any(is_wet);
        // From 2 to 4 blocks high, and mostly 2, as in the original game.
        let more = (own >> 16) % ((own >> 8 & 0xFF) % 3 + 1);
        can_grow.then_some(block::SUGAR_CANE + 2 + more as u16)
    }

    /// The same as [`Self::column`], but without sugar cane.
    fn land(&self, x: i32, z: i32) -> Column {
        let sum = |octaves: &[Octave]| -> i32 { octaves.iter().map(|o| o.at(self, x, z)).sum() };
        let mut height = SEA_TO_LAND + sum(&LAND);
        let inland = inland(height);
        if inland > 0 {
            let strength = mountain_strength(sum(&MOUNTAINS), inland);
            if strength > 0 {
                let ridges = RIDGES
                    .iter()
                    .map(|(o, times)| ridge(o.at(self, x, z)) * times);
                height += mountain_height(strength, ridges.sum());
            }
        }
        let (mut temperature, mut humidity) = (0, 0);
        if Column::has_climate(height) {
            (temperature, humidity) = (sum(&TEMPERATURE), sum(&HUMIDITY));
        }
        Column::new(height, temperature, humidity, |salt, shift| {
            self.random(salt, x >> shift, z >> shift)
        })
    }

    /// Works out all columns of the chunk that starts at `x` and `z`. This is several times faster
    /// than going column by column.
    pub fn chunk(&self, x: i32, z: i32, columns: &mut [Column; 256]) {
        self.lands(x, z, columns);
        self.plant_shores(x, z, columns);
    }

    /// Adds sugar cane to a chunk.
    #[inline(never)]
    fn plant_shores(&self, x: i32, z: i32, columns: &mut [Column; 256]) {
        for i in 0..columns.len() {
            if !columns[i].is_shore() {
                continue;
            }
            let ground = |at_x: i32, at_z: i32| {
                known(columns, x, z, at_x, at_z).map_or_else(
                    || self.land(at_x, at_z).ground, // in another chunk
                    |column| column.ground,
                )
            };
            let (dx, dz) = (i as i32 % 16, i as i32 / 16);
            if let Some(cane) = self.cane(x.wrapping_add(dx), z.wrapping_add(dz), ground) {
                columns[i].plant = cane;
            }
        }
    }

    #[inline(never)]
    fn lands(&self, x: i32, z: i32, columns: &mut [Column; 256]) {
        let add = |octaves: &[Octave], sums: &mut [i32; 256]| {
            for octave in octaves {
                octave.add(self, x, z, sums);
            }
        };
        let mut heights = [SEA_TO_LAND; 256];
        add(&LAND, &mut heights);

        let mut strengths = [0; 256];
        let mut ridges = [0; 256];
        if heights.iter().any(|&height| inland(height) > 0) {
            add(&MOUNTAINS, &mut strengths);
            for (strength, &height) in strengths.iter_mut().zip(&heights) {
                *strength = mountain_strength(*strength, inland(height));
            }
        }
        if strengths.iter().any(|&strength| strength > 0) {
            for (octave, times) in &RIDGES {
                let mut noise = [0; 256];
                octave.add(self, x, z, &mut noise);
                for (sum, &noise) in ridges.iter_mut().zip(&noise) {
                    *sum += ridge(noise) * times;
                }
            }
            for ((height, &strength), &ridges) in heights.iter_mut().zip(&strengths).zip(&ridges) {
                *height += mountain_height(strength, ridges);
            }
        }

        // The memory is used again for something else.
        let (temperatures, humidities) = (&mut strengths, &mut ridges);
        if heights.iter().any(|&height| Column::has_climate(height)) {
            temperatures.fill(0);
            humidities.fill(0);
            add(&TEMPERATURE, temperatures);
            add(&HUMIDITY, humidities);
        }

        for (i, column) in columns.iter_mut().enumerate() {
            *column = Column::new(heights[i], temperatures[i], humidities[i], |salt, shift| {
                let (dx, dz) = (i as i32 % 16, i as i32 / 16);
                self.random(
                    salt,
                    x.wrapping_add(dx) >> shift,
                    z.wrapping_add(dz) >> shift,
                )
            });
        }
    }

    /// Every tree that may reach into the square from `x` and `z` with the given size.
    pub fn trees(&self, x: i32, z: i32, size: i32) -> impl Iterator<Item = Tree> {
        self.trees_on(x, z, size, |x, z| self.column(x, z))
    }

    /// The same as [`Self::trees`] for a chunk of which the columns are known.
    pub fn chunk_trees(
        &self,
        x: i32,
        z: i32,
        columns: &[Column; 256],
    ) -> impl Iterator<Item = Tree> {
        self.trees_on(x, z, 16, move |tree_x, tree_z| {
            known(columns, x, z, tree_x, tree_z).unwrap_or_else(|| self.land(tree_x, tree_z))
        })
    }

    fn trees_on(
        &self,
        x: i32,
        z: i32,
        size: i32,
        column: impl Fn(i32, i32) -> Column,
    ) -> impl Iterator<Item = Tree> {
        let cells = move |from: i32| {
            let first = (from - TREE_RADIUS).div_euclid(TREE_CELL);
            first..=(from + size - 1 + TREE_RADIUS).div_euclid(TREE_CELL)
        };
        let places = cells(z).flat_map(move |cz| cells(x).map(move |cx| (cx, cz)));
        places.filter_map(move |(cx, cz)| self.tree(cx, cz, &column))
    }

    fn tree(&self, cell_x: i32, cell_z: i32, column: impl Fn(i32, i32) -> Column) -> Option<Tree> {
        /// The highest chance of any kind of landscape. It spares most cells the slow part.
        const HIGHEST_CHANCE: u32 = 90;
        let random = self.random(Salt::Trees, cell_x, cell_z);
        let chance = random & 0xFF;
        if chance >= HIGHEST_CHANCE {
            return None;
        }
        let x = cell_x * TREE_CELL + (random >> 8 & 3) as i32;
        let z = cell_z * TREE_CELL + (random >> 10 & 3) as i32;
        let column = column(x, z);
        let (kind, needed) = column.kind.trees()?;
        if chance >= needed {
            return None;
        }
        let extra = (random >> 12) as i32;
        let height = match kind {
            TreeKind::Oak => 4 + extra % 3,
            TreeKind::Birch => 5 + extra % 3,
            TreeKind::Spruce => 6 + extra % 4,
            TreeKind::Cactus => 1 + extra % 3,
        };
        Some(Tree {
            x,
            z,
            ground: column.ground.into(),
            height,
            kind,
        })
    }

    /// The block at any position. Slow, because it works out the whole column each time.
    pub fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        self.pillar(x, z).block(y)
    }

    /// Everything between the lowest and the highest block of a column.
    pub fn pillar(&self, x: i32, z: i32) -> Pillar {
        Pillar::new(x, z, self.column(x, z), self.trees(x, z, 1))
    }

    /// The chunk around which players start.
    fn middle(&self) -> (i32, i32) {
        const AWAY: u32 = 64;
        if self.seed == FIRST_SEED {
            return (0, 0);
        }
        // The middle of every world looks much the same, because all noise begins with 0 there.
        let random = |i| (self.random(Salt::Start, i, 0) % (2 * AWAY)) as i32 - AWAY as i32;
        (random(0), random(1))
    }

    /// A dry place in the open near the middle of the world, as the position of a player's feet.
    pub fn spawn(&self) -> (i32, i32, i32) {
        let middle = self.middle();
        for ring in 0..64i32 {
            let steps = -ring..=ring;
            for (cx, cz) in steps
                .clone()
                .flat_map(|x| steps.clone().map(move |z| (x, z)))
            {
                if cx.abs().max(cz.abs()) != ring {
                    continue; // checked in an earlier ring
                }
                let (x, z) = ((middle.0 + cx) * 16 + 8, (middle.1 + cz) * 16 + 8);
                let column = self.column(x, z);
                let dry = i32::from(column.ground) > WATER_Y && column.plant != block::PUMPKIN;
                let dry = dry && column.plant_height() == 1;
                if dry && self.trees(x, z, 1).next().is_none() {
                    return (x, i32::from(column.ground) + 1, z);
                }
            }
        }
        (middle.0 * 16 + 8, WATER_Y + 1, middle.1 * 16 + 8)
    }
}

/// One of the columns of the chunk that starts at `x` and `z`, unless it is outside.
fn known(columns: &[Column; 256], x: i32, z: i32, at_x: i32, at_z: i32) -> Option<Column> {
    let (dx, dz) = (at_x.wrapping_sub(x), at_z.wrapping_sub(z));
    let is_inside = (0..16).contains(&dx) && (0..16).contains(&dz);
    is_inside.then(|| columns[(dz * 16 + dx) as usize])
}

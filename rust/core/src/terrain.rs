//! The generated world, as a function of the seed and the position.
//!
//! Nothing is stored: any block can be worked out at any time. Everything uses 32-bit integers, so
//! the result is the same on every machine, and fast on the ESP32.

use crate::generated::ids::{biome, block};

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
pub const TREE_RADIUS: i32 = 2;

/// 1.0 in the fixed-point numbers used here.
const ONE: i32 = 1 << 12;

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
    /// What grows on the surface block, or air.
    pub plant: u16,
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

impl Kind {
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

    fn plant(self, random: u32) -> u16 {
        let chance = random & 0xFF;
        match self {
            Kind::Plains | Kind::Forest | Kind::BirchForest => match chance {
                0..26 => block::SHORT_GRASS,
                26 => block::DANDELION,
                27 => block::POPPY,
                28 if matches!(self, Kind::Plains) => block::OXEYE_DAISY,
                _ => block::AIR,
            },
            Kind::Desert if chance < 3 => block::DEAD_BUSH,
            Kind::SnowyPlains | Kind::Taiga => block::SNOW,
            _ => block::AIR,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeKind {
    Oak,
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

    /// The block at an offset from the trunk and a Y coordinate, if the tree has one there.
    pub fn block(&self, dx: i32, y: i32, dz: i32) -> Option<u16> {
        let (log, leaves) = match self.kind {
            TreeKind::Oak => (block::OAK_LOG, block::OAK_LEAVES),
            TreeKind::Birch => (block::BIRCH_LOG, block::BIRCH_LEAVES),
            TreeKind::Spruce => (block::SPRUCE_LOG, block::SPRUCE_LEAVES),
            TreeKind::Cactus => (block::CACTUS, block::AIR),
        };
        let top = self.ground + self.height;
        if (dx, dz) == (0, 0) && y > self.ground && y <= top {
            return Some(log);
        }
        let (dx, dz) = (dx.abs(), dz.abs());
        let corner = |radius| dx == radius && dz == radius;
        let below_top = top - y;
        let inside = match self.kind {
            TreeKind::Oak | TreeKind::Birch => match below_top {
                -1 => dx + dz <= 1,
                0 => dx.max(dz) <= 1,
                1 | 2 => dx.max(dz) <= 2 && !corner(2),
                _ => false,
            },
            TreeKind::Spruce => match below_top {
                -1 => dx + dz == 0,
                0 | 2 | 4 => dx + dz <= 1,
                1 | 3 | 5 if below_top < self.height - 1 => dx.max(dz) <= 2 && !corner(2),
                _ => false,
            },
            TreeKind::Cactus => false,
        };
        inside.then_some(leaves)
    }
}

/// Different numbers for each use of the seed, so that they are independent.
#[derive(Clone, Copy)]
pub(crate) enum Salt {
    Land = 1,
    Mountains,
    Ridges,
    Detail,
    Temperature,
    Humidity,
    Plants,
    Trees,
    Ores,
}

impl Terrain {
    pub const fn new(seed: u32) -> Self {
        Self { seed }
    }

    /// A repeatable random number for a position.
    pub(crate) fn random(&self, salt: Salt, x: i32, z: i32) -> u32 {
        let mut h = self.seed ^ (salt as u32).wrapping_mul(0x9E37_79B9);
        h = (h ^ x as u32).wrapping_mul(0x85EB_CA77);
        h ^= h >> 15;
        h = (h ^ z as u32).wrapping_mul(0xC2B2_AE3D);
        h ^= h >> 13;
        h = h.wrapping_mul(0x27D4_EB2F);
        h ^ h >> 16
    }

    /// Smooth noise from about -0.7 to 0.7 (Perlin noise). Its features are `2^shift` blocks wide.
    fn noise(&self, salt: Salt, x: i32, z: i32, shift: u32) -> i32 {
        /// Eight directions of length 1.
        const GRADIENTS: [(i32, i32); 8] = [
            (4096, 0),
            (2896, 2896),
            (0, 4096),
            (-2896, 2896),
            (-4096, 0),
            (-2896, -2896),
            (0, -4096),
            (2896, -2896),
        ];
        let (cell_x, cell_z) = (x >> shift, z >> shift);
        let mask = (1 << shift) - 1;
        let fraction = |v: i32| ((v & mask) << 12) >> shift;
        let (fx, fz) = (fraction(x), fraction(z));
        let corner = |cx: i32, cz: i32| {
            let hash = self.random(salt, cell_x.wrapping_add(cx), cell_z.wrapping_add(cz));
            let (gx, gz) = GRADIENTS[((hash ^ shift) & 7) as usize];
            (gx * (fx - cx * ONE) + gz * (fz - cz * ONE)) >> 12
        };
        let smooth = |t: i32| (((t * t) >> 12) * (3 * ONE - 2 * t)) >> 12;
        let mix = |a: i32, b: i32, t: i32| a + (((b - a) * t) >> 12);
        let (sx, sz) = (smooth(fx), smooth(fz));
        mix(
            mix(corner(0, 0), corner(1, 0), sx),
            mix(corner(0, 1), corner(1, 1), sx),
            sz,
        )
    }

    pub fn column(&self, x: i32, z: i32) -> Column {
        let noise = |salt, shift| self.noise(salt, x, z, shift);

        // In blocks above the sea, as fixed-point numbers.
        let land = noise(Salt::Land, 9) * 2 + noise(Salt::Land, 8) + noise(Salt::Land, 7) / 2;
        let mut height = land * 14 + 5 * ONE;
        let detail = noise(Salt::Detail, 6) * 4 + noise(Salt::Detail, 5) * 2;
        height += detail + noise(Salt::Detail, 4) + noise(Salt::Detail, 3) / 2;

        // Mountains rise only in some regions, and away from the coast.
        let region = (noise(Salt::Mountains, 9) * 2 + noise(Salt::Mountains, 8) - ONE / 8).max(0);
        let inland = ((height - 4 * ONE) / 8).clamp(0, ONE);
        let strength = (region.min(ONE) * inland) >> 12;
        if strength > 0 {
            let ridge = |shift| (ONE / 2 - noise(Salt::Ridges, shift).abs()).max(0) * 2;
            let ridges = (ridge(7) * 2 + ridge(6) + ridge(5) / 2) / 2;
            height += ((strength * ridges) >> 12) * 45;
        }

        if height < 0 {
            height *= 2; // deeper oceans, with the same coast
        }

        // Keeps the sea floor and the peaks within bounds.
        let height = (height >> 12).clamp(-34, 110);
        let ground = WATER_Y + height;

        let temperature = noise(Salt::Temperature, 9) * 2 + noise(Salt::Temperature, 7) / 4;
        let humidity = noise(Salt::Humidity, 8) * 2 + noise(Salt::Humidity, 6) / 4;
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
        Column {
            ground: ground as i16,
            kind,
            plant: kind.plant(self.random(Salt::Plants, x, z)),
        }
    }

    /// Every tree that may reach into the square from `x` and `z` with the given size.
    pub fn trees(&self, x: i32, z: i32, size: i32) -> impl Iterator<Item = Tree> {
        let cells = move |from: i32| {
            let first = (from - TREE_RADIUS).div_euclid(TREE_CELL);
            first..=(from + size - 1 + TREE_RADIUS).div_euclid(TREE_CELL)
        };
        cells(z).flat_map(move |cz| cells(x).filter_map(move |cx| self.tree(cx, cz)))
    }

    fn tree(&self, cell_x: i32, cell_z: i32) -> Option<Tree> {
        /// The highest chance of any kind of landscape. It spares most cells the slow part.
        const HIGHEST_CHANCE: u32 = 90;
        let random = self.random(Salt::Trees, cell_x, cell_z);
        let chance = random & 0xFF;
        if chance >= HIGHEST_CHANCE {
            return None;
        }
        let x = cell_x * TREE_CELL + (random >> 8 & 3) as i32;
        let z = cell_z * TREE_CELL + (random >> 10 & 3) as i32;
        let column = self.column(x, z);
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
        let column = self.column(x, z);
        let ground = i32::from(column.ground);
        let look = column.kind.look();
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
            return look.top;
        } else if y <= WATER_Y {
            return block::WATER;
        }
        let mut trees = self.trees(x, z, 1);
        if let Some(block) = trees.find_map(|tree| tree.block(x - tree.x, y, z - tree.z)) {
            return block;
        }
        if y == ground + 1 {
            column.plant
        } else {
            block::AIR
        }
    }

    /// A dry place in the open near the middle of the world, as the position of a player's feet.
    pub fn spawn(&self) -> (i32, i32, i32) {
        for ring in 0..64i32 {
            let steps = -ring..=ring;
            for (cx, cz) in steps
                .clone()
                .flat_map(|x| steps.clone().map(move |z| (x, z)))
            {
                if cx.abs().max(cz.abs()) != ring {
                    continue; // checked in an earlier ring
                }
                let (x, z) = (cx * 16 + 8, cz * 16 + 8);
                let column = self.column(x, z);
                let dry = i32::from(column.ground) > WATER_Y;
                if dry && self.trees(x, z, 1).next().is_none() {
                    return (x, i32::from(column.ground) + 1, z);
                }
            }
        }
        (8, WATER_Y + 1, 8)
    }
}

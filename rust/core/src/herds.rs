//! Where animals live, and how they are remembered.
//!
//! Herds follow from the seed, just like the landscape, so animals that nobody has touched need no
//! storage: they are back at their place when someone returns. Only what players change is stored:
//! which animals of a herd are gone, and every animal that was hurt, fed, sheared or born.
//!
//! Both are kept for regions of 2 by 2 chunks. Each region gets a chunk of its own far outside the
//! world, where the numbers below are stored as if they were blocks.

use crate::{
    blocks::{Block, Pos, flags},
    edits::{Chunk, Edits, Failed, Flash, MAX_NUMBERS},
    game::MAX_PLAYERS,
    generated::ids::block::{GRASS_BLOCK, SNOWY_GRASS_BLOCK},
    math::Turn,
    mining::Random,
    terrain::{Kind, MIN_Y, Salt, Terrain, WATER_Y},
    walking::Spot,
};

/// Animals in a herd.
pub const HERD: usize = 4;
/// Blocks along each side of a region.
pub const REGION: i32 = 32;
const CHUNKS: i32 = REGION / 16;
/// Regions up to this far away from the one that a player is in have their animals.
const REACH: i32 = 2;
const SIDE: i32 = 2 * REACH + 1;

/// The X coordinate that the chunks for the regions count from. The furthest one in the world is
/// about 1.9 million, and the contents of chests start at twice this.
const REGIONS_X: i32 = 0x2000_0000;
/// The numbers for the herds of a region: which animals are gone, one bit each.
pub const HERDS: usize = (CHUNKS * CHUNKS) as usize;
/// The numbers for each stored animal.
const PARTS: usize = 6;
/// The most animals that are remembered per region.
pub const MOST_STORED: usize = (MAX_NUMBERS - HERDS) / PARTS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Species {
    Chicken,
    Cow,
    Pig,
    Sheep,
    Zombie,
    Skeleton,
    Creeper,
    Spider,
    /// A zombie of the desert.
    Husk,
    /// A skeleton from the snow.
    Stray,
    /// A skeleton of the desert.
    Parched,
}

impl Species {
    /// The order decides about the numbers that are stored.
    pub const ANIMALS: [Self; 4] = [Self::Chicken, Self::Cow, Self::Pig, Self::Sheep];
    pub const MONSTERS: [Self; 7] = [
        Self::Zombie,
        Self::Skeleton,
        Self::Creeper,
        Self::Spider,
        Self::Husk,
        Self::Stray,
        Self::Parched,
    ];

    /// Nothing about monsters is stored.
    pub fn is_monster(self) -> bool {
        Self::MONSTERS.contains(&self)
    }

    pub fn is_zombie(self) -> bool {
        matches!(self, Self::Zombie | Self::Husk)
    }

    /// Whether it has a bow.
    pub fn is_archer(self) -> bool {
        matches!(self, Self::Skeleton | Self::Stray | Self::Parched)
    }

    /// Whether it burns in daylight.
    pub fn fears_sun(self) -> bool {
        matches!(self, Self::Zombie | Self::Skeleton | Self::Stray)
    }

    /// Whether it only appears under the open sky.
    pub fn needs_sky(self) -> bool {
        matches!(self, Self::Husk | Self::Stray | Self::Parched)
    }
}

/// The climates that animals look different in, as in the registries of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Climate {
    Cold,
    Temperate,
    Warm,
}

impl Climate {
    const ALL: [Self; 3] = [Self::Cold, Self::Temperate, Self::Warm];

    pub fn of(kind: Kind) -> Self {
        match kind {
            Kind::SnowyPlains | Kind::Taiga | Kind::Hills | Kind::Peaks => Self::Cold,
            Kind::Desert => Self::Warm,
            _ => Self::Temperate,
        }
    }
}

/// How an animal looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coat {
    pub climate: Climate,
    /// Only sheep have one. The numbers are the same as for dyes.
    pub colour: u8,
    pub sheared: bool,
}

/// The numbers of the colours of wool.
pub mod colour {
    pub const WHITE: u8 = 0;
    pub const PINK: u8 = 6;
    pub const GRAY: u8 = 7;
    pub const LIGHT_GRAY: u8 = 8;
    pub const BROWN: u8 = 12;
    pub const BLACK: u8 = 15;
}

impl Coat {
    /// The looks of a new animal.
    pub fn new(climate: Climate, random: &mut Random) -> Self {
        use colour::*;
        let (rare, rarest, usual) = match climate {
            Climate::Cold => ([LIGHT_GRAY, GRAY, WHITE], BROWN, BLACK),
            Climate::Temperate => ([BLACK, GRAY, LIGHT_GRAY], BROWN, WHITE),
            Climate::Warm => ([GRAY, LIGHT_GRAY, WHITE], BLACK, BROWN),
        };
        let colour = match random.below(100) {
            number @ 0..15 => rare[number as usize / 5],
            15..18 => rarest,
            _ if random.below(500) == 0 => PINK,
            _ => usual,
        };
        Self {
            climate,
            colour,
            sheared: false,
        }
    }

    fn number(self) -> u16 {
        self.climate as u16 | u16::from(self.colour) << 2 | u16::from(self.sheared) << 6
    }

    fn from_number(number: u16) -> Self {
        Self {
            climate: Climate::ALL[usize::from(number & 3).min(2)],
            colour: (number >> 2 & 15) as u8,
            sheared: number >> 6 & 1 != 0,
        }
    }
}

/// What is remembered about an animal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    pub species: Species,
    pub coat: Coat,
    pub spot: Spot,
    pub yaw: Turn,
    pub health: f32,
    /// In ticks. Below zero, it is not grown up yet, and above, it can't have young ones.
    pub age: i16,
}

/// The age of a new-born animal.
pub const NEW_BORN: i16 = -24000;

/// Steps for positions along X and Z, and for heights, in each block.
const STEPS: f32 = 1024.0;
const HEIGHT_STEPS: f32 = 64.0;

impl Record {
    fn numbers(&self) -> [u16; PARTS] {
        let (cell, part) = (self.spot.cell, self.spot.part);
        let along =
            |cell: i32, part: f32| (cell.rem_euclid(REGION) as u16) << 10 | (part * STEPS) as u16;
        let height = (cell.y - MIN_Y).clamp(0, 500) as u16;
        [
            (1 + self.species as u16) | (self.coat.number() << 4),
            along(cell.x, part[0]),
            along(cell.z, part[2]),
            height << 6 | (part[1] * HEIGHT_STEPS) as u16,
            (self.health * 4.0).clamp(1.0, 127.0) as u16 | (self.yaw.0 >> 8) << 7,
            (i32::from(self.age) - i32::from(NEW_BORN)).clamp(0, 0x7FFF) as u16,
        ]
    }

    /// `None` if there is no animal.
    fn from_numbers(region: Chunk, numbers: &[u16; PARTS]) -> Option<Self> {
        let [kind, x, z, y, state, age] = *numbers;
        let species = *Species::ANIMALS.get(usize::from(kind & 15).checked_sub(1)?)?;
        let cell = |region: i32, number: u16| region * REGION + i32::from(number >> 10);
        let part = |number: u16| f32::from(number & 1023) / STEPS;
        Some(Self {
            species,
            coat: Coat::from_number(kind >> 4),
            spot: Spot {
                cell: Pos {
                    x: cell(region.0, x),
                    y: i32::from(y >> 6) + MIN_Y,
                    z: cell(region.1, z),
                },
                part: [part(x), f32::from(y & 63) / HEIGHT_STEPS, part(z)],
            },
            yaw: Turn((state >> 7) << 8),
            health: f32::from(state & 127) / 4.0,
            age: (i32::from(age) + i32::from(NEW_BORN)) as i16,
        })
    }
}

/// Where an animal is remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    /// Nowhere yet.
    New,
    /// It is one of the herd that belongs to a chunk, and nobody has touched it.
    Herd { chunk: Chunk, member: u8 },
    /// It has its own place in a region.
    Stored { region: Chunk, place: u8 },
}

impl Home {
    /// The region that has to be looked at to find the animal again.
    pub fn region(self) -> Option<Chunk> {
        match self {
            Self::New => None,
            Self::Herd { chunk, .. } => Some(herd_of(chunk).0),
            Self::Stored { region, .. } => Some(region),
        }
    }
}

/// The region of a block.
pub fn region_of(at: Pos) -> Chunk {
    (at.x.div_euclid(REGION), at.z.div_euclid(REGION))
}

fn key((x, z): Chunk) -> Chunk {
    (REGIONS_X + x, z)
}

/// The region of a chunk, and the number of its herd there.
fn herd_of(chunk: Chunk) -> (Chunk, usize) {
    let region = (chunk.0.div_euclid(CHUNKS), chunk.1.div_euclid(CHUNKS));
    let place = chunk.0.rem_euclid(CHUNKS) + CHUNKS * chunk.1.rem_euclid(CHUNKS);
    (region, place as usize)
}

/// Everything that is remembered about a region.
pub struct Region {
    region: Chunk,
    numbers: [u16; MAX_NUMBERS],
}

impl Region {
    pub fn load<F: Flash>(edits: &mut Edits<F>, region: Chunk) -> Result<Self, Failed> {
        let mut numbers = [0; MAX_NUMBERS];
        edits.load_numbers(key(region), &mut numbers)?;
        Ok(Self { region, numbers })
    }

    fn records(&self) -> &[[u16; PARTS]] {
        self.numbers[HERDS..].as_chunks().0
    }

    pub fn stored(&self) -> impl Iterator<Item = (Home, Record)> {
        let region = self.region;
        let places = (0..).zip(self.records());
        places.filter_map(move |(place, numbers)| {
            let home = Home::Stored { region, place };
            Some((home, Record::from_numbers(region, numbers)?))
        })
    }

    /// The animals of one of the herds that are still like at the beginning.
    pub fn untouched(&self, terrain: &Terrain, place: usize) -> [Option<(Home, Record)>; HERD] {
        const ALL: u16 = (1 << HERD) - 1;
        let mut left = [None; HERD];
        let gone = self.numbers[place];
        if gone != ALL {
            let (x, z) = (place as i32 % CHUNKS, place as i32 / CHUNKS);
            let chunk = (self.region.0 * CHUNKS + x, self.region.1 * CHUNKS + z);
            for (member, animal) in (0..).zip(herd(terrain, chunk)) {
                let home = Home::Herd { chunk, member };
                let animal = animal.filter(|_| gone >> member & 1 == 0);
                left[usize::from(member)] = animal.map(|animal| (home, animal));
            }
        }
        left
    }
}

/// Stores an animal where it is now, and returns its new home. Costs nothing if everything about it
/// is known already. If there is no space, it keeps the old one, where it is remembered as before.
pub fn store<F: Flash>(edits: &mut Edits<F>, home: Home, record: &Record) -> Result<Home, Failed> {
    let region = region_of(record.spot.cell);
    let put = |edits: &mut Edits<F>, place: u8| {
        let first = HERDS + usize::from(place) * PARTS;
        edits.store_numbers(key(region), first, &record.numbers())
    };
    if let Home::Stored { region: old, place } = home
        && old == region
    {
        put(edits, place)?;
        return Ok(home);
    }
    let known = Region::load(edits, region)?;
    let free = known.records().iter().position(|numbers| numbers[0] == 0);
    let Some(place) = free.map(|place| place as u8) else {
        return Ok(home);
    };
    put(edits, place)?;
    // Only now, so that it doesn't get lost if the power goes out in between.
    forget(edits, home)?;
    Ok(Home::Stored { region, place })
}

/// Notes that an animal is not there any more.
pub fn forget<F: Flash>(edits: &mut Edits<F>, home: Home) -> Result<(), Failed> {
    match home {
        Home::New => Ok(()),
        Home::Stored { region, place } => {
            edits.store_numbers(key(region), HERDS + usize::from(place) * PARTS, &[0])
        }
        Home::Herd { chunk, member } => {
            let (region, place) = herd_of(chunk);
            let mut gone = [0; HERDS];
            edits.load_numbers(key(region), &mut gone)?;
            edits.store_numbers(key(region), place, &[gone[place] | 1 << member])
        }
    }
}

/// The herd that lives in a chunk of the generated world.
pub fn herd(terrain: &Terrain, chunk: Chunk) -> [Option<Record>; HERD] {
    let mut herd = [None; HERD];
    let random = &mut Random::new(terrain.random(Salt::Herds, chunk.0, chunk.1));
    // Its first numbers are not random enough for neighbouring chunks.
    random.below(1);
    if random.below(10) != 0 {
        return herd;
    }
    let corner = (chunk.0 * 16, chunk.1 * 16);
    let middle = terrain.column(corner.0 + 8, corner.1 + 8).kind;
    let Some(species) = species_in(middle, random) else {
        return herd;
    };
    let within = |c: i32| (0..16).contains(&c);
    let first = [random.below(16) as i32, random.below(16) as i32];
    let mut at = first;
    for place in &mut herd {
        for _ in 0..4 {
            let found = meadow(terrain, corner.0 + at[0], corner.1 + at[1]);
            if let Some((cell, kind)) = found {
                let climate = Climate::of(kind);
                *place = Some(new_animal(species, climate, Spot::on(cell), random));
            }
            // The next one is close to it.
            loop {
                let next = at.map(|c| c + random.below(5) as i32 - random.below(5) as i32);
                if next.into_iter().all(within) {
                    at = next;
                    break;
                }
                at = first;
            }
            if found.is_some() {
                break;
            }
        }
    }
    herd
}

/// An animal that has just appeared somewhere. A few of them are young.
pub fn new_animal(species: Species, climate: Climate, spot: Spot, random: &mut Random) -> Record {
    Record {
        species,
        coat: Coat::new(climate, random),
        spot,
        yaw: Turn(random.below(1 << 16) as u16),
        health: species.traits().health,
        age: if random.below(20) == 0 { NEW_BORN } else { 0 },
    }
}

/// A species that lives in some kind of landscape. `None` stands for all that are missing here.
pub fn species_in(kind: Kind, random: &mut Random) -> Option<Species> {
    // How often there are other animals in the original game: horses, wolves and so on.
    let others = match kind {
        Kind::Plains => 6,
        Kind::Forest | Kind::Hills => 5,
        Kind::BirchForest => 0,
        Kind::Taiga => 20,
        _ => return None,
    };
    match random.below(40 + others) {
        0..12 => Some(Species::Sheep),
        12..22 => Some(Species::Pig),
        22..32 => Some(Species::Chicken),
        32..40 => Some(Species::Cow),
        _ => None,
    }
}

/// The place above the grass in a column of the generated world, if animals can stand there.
fn meadow(terrain: &Terrain, x: i32, z: i32) -> Option<(Pos, Kind)> {
    let pillar = terrain.pillar(x, z);
    let kind = pillar.column.kind;
    let ground = i32::from(pillar.column.ground);
    let is_grass = matches!(kind.look().top, GRASS_BLOCK | SNOWY_GRASS_BLOCK);
    let is_free = |y| !Block::of(pillar.block(y)).has(flags::SOLID);
    let y = ground + 1;
    let fits = is_grass && ground >= WATER_Y && is_free(y) && is_free(y + 1);
    fits.then_some((Pos { x, y, z }, kind))
}

/// Which regions have their animals at the moment.
pub struct Near {
    players: [Option<Square>; MAX_PLAYERS],
    /// The player whose turn it is.
    turn: usize,
}

/// The regions around a player.
#[derive(Clone, Copy)]
struct Square {
    middle: Chunk,
    /// One bit for each.
    loaded: u32,
}

const _: () = assert!(SIDE * SIDE <= 32);

impl Square {
    fn index(&self, region: Chunk) -> Option<i32> {
        let (x, z) = (region.0 - self.middle.0, region.1 - self.middle.1);
        let is_corner = x.abs() == REACH && z.abs() == REACH;
        let is_near = x.abs() <= REACH && z.abs() <= REACH;
        (is_near && !is_corner).then_some((z + REACH) * SIDE + x + REACH)
    }

    fn regions(&self) -> impl Iterator<Item = Chunk> + use<> {
        let middle = self.middle;
        let all = (0..SIDE * SIDE)
            .map(move |i| (middle.0 + i % SIDE - REACH, middle.1 + i / SIDE - REACH));
        let square = *self;
        all.filter(move |&region| square.index(region).is_some())
    }

    fn has(&self, region: Chunk) -> bool {
        (self.index(region)).is_some_and(|i| self.loaded >> i & 1 != 0)
    }

    fn set(&mut self, region: Chunk, loaded: bool) {
        if let Some(i) = self.index(region) {
            self.loaded = self.loaded & !(1 << i) | u32::from(loaded) << i;
        }
    }
}

impl Near {
    pub const fn new() -> Self {
        Self {
            players: [None; _],
            turn: 0,
        }
    }

    /// Notes where a player is. `None` if nobody has this place.
    pub fn follow(&mut self, slot: usize, region: Option<Chunk>) {
        let square = &mut self.players[slot];
        let Some(middle) = region else {
            *square = None;
            return;
        };
        let mut new = Square { middle, loaded: 0 };
        if let Some(old) = square {
            if old.middle == middle {
                return;
            }
            old.regions()
                .filter(|&region| old.has(region))
                .for_each(|region| new.set(region, true));
        }
        *square = Some(new);
    }

    /// Whether a region is near enough to a player to have its animals.
    pub fn covers(&self, region: Chunk) -> bool {
        let mut squares = self.players.iter().flatten();
        squares.any(|square| square.index(region).is_some())
    }

    /// Notes whether the animals of a region are there.
    pub fn set(&mut self, region: Chunk, loaded: bool) {
        let squares = self.players.iter_mut().flatten();
        squares.for_each(|square| square.set(region, loaded));
    }

    /// The next region that has to get its animals: the nearest one of some player.
    pub fn missing(&mut self) -> Option<Chunk> {
        for _ in 0..MAX_PLAYERS {
            self.turn = (self.turn + 1) % MAX_PLAYERS;
            let Some(square) = self.players[self.turn] else {
                continue;
            };
            let away = |region: &Chunk| {
                let (x, z) = (region.0 - square.middle.0, region.1 - square.middle.1);
                x * x + z * z
            };
            let missing = square.regions().filter(|&region| !square.has(region));
            for region in missing {
                // Another player may have brought them already.
                let others = self.players.iter().flatten();
                if others.clone().any(|other| other.has(region)) {
                    self.set(region, true);
                }
            }
            let Some(square) = self.players[self.turn] else {
                continue;
            };
            let missing = square.regions().filter(|&region| !square.has(region));
            if let Some(region) = missing.min_by_key(away) {
                return Some(region);
            }
        }
        None
    }
}

impl Default for Near {
    fn default() -> Self {
        Self::new()
    }
}

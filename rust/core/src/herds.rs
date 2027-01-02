//! Where animals live, and how they are remembered.
//!
//! Herds follow from the seed, just like the landscape, so animals that nobody has touched need no
//! storage: they are back at their place when someone returns. Only what players change is stored:
//! which animals of a herd are gone, and every animal that was hurt, fed, sheared or born.
//!
//! Both are kept for regions of 2 by 2 chunks. Each region gets a chunk of its own far outside the
//! world, where the numbers below are stored as if they were blocks.

use crate::{
    bears,
    blocks::{Block, Pos, flags},
    edits::{Chunk, Edits, Failed, Flash, MAX_NUMBERS, kept},
    foxes,
    game::MAX_PLAYERS,
    generated::ids::block::{GRASS_BLOCK, SAND, SNOW_BLOCK, SNOWY_GRASS_BLOCK},
    goats,
    horses::{self, Build},
    leads::Tag,
    math::Turn,
    mining::Random,
    pets::{self, Bond},
    rabbits,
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
    Wolf,
    Cat,
    IronGolem,
    SnowGolem,
    Horse,
    Rabbit,
    Fox,
    Goat,
    PolarBear,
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
    Enderman,
    Witch,
    /// A zombie of the sea.
    Drowned,
    Cod,
    Salmon,
    Squid,
}

impl Species {
    /// Everything that is stored. The order decides about the numbers.
    pub const ANIMALS: [Self; 13] = [
        Self::Chicken,
        Self::Cow,
        Self::Pig,
        Self::Sheep,
        Self::Wolf,
        Self::Cat,
        Self::IronGolem,
        Self::SnowGolem,
        Self::Horse,
        Self::Rabbit,
        Self::Fox,
        Self::Goat,
        Self::PolarBear,
    ];
    pub const MONSTERS: [Self; 10] = [
        Self::Zombie,
        Self::Skeleton,
        Self::Creeper,
        Self::Spider,
        Self::Husk,
        Self::Stray,
        Self::Parched,
        Self::Enderman,
        Self::Witch,
        Self::Drowned,
    ];

    /// Nothing about monsters is stored.
    pub fn is_monster(self) -> bool {
        Self::MONSTERS.contains(&self)
    }

    /// Whether it can belong to a player.
    pub fn is_pet(self) -> bool {
        matches!(self, Self::Wolf | Self::Cat)
    }

    /// Whether it remembers a player: its owner, or whom it trusts.
    fn knows_someone(self) -> bool {
        self.is_pet() || self == Self::Fox
    }

    pub fn is_zombie(self) -> bool {
        matches!(self, Self::Zombie | Self::Husk | Self::Drowned)
    }

    /// Whether it has a bow.
    pub fn is_archer(self) -> bool {
        matches!(self, Self::Skeleton | Self::Stray | Self::Parched)
    }

    /// Whether it burns in daylight.
    pub fn fears_sun(self) -> bool {
        use Species::*;
        matches!(self, Zombie | Skeleton | Stray | Drowned)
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
    /// Of the wool of a sheep or the collar of a pet. The numbers are the same as for dyes. For
    /// golems, whether a player has built them. Horses and rabbits have colours of their own. For
    /// foxes, what is in their mouth, and for goats, their [`looks`](crate::goats::looks).
    pub colour: u8,
    /// Whether a sheep has no wool, or a snow golem no head.
    pub sheared: bool,
}

/// The numbers of the colours of wool.
pub mod colour {
    pub const WHITE: u8 = 0;
    pub const PINK: u8 = 6;
    pub const GRAY: u8 = 7;
    pub const LIGHT_GRAY: u8 = 8;
    pub const BROWN: u8 = 12;
    pub const RED: u8 = 14;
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
    pub bond: Bond,
    /// Only for horses.
    pub build: Build,
    pub spot: Spot,
    pub yaw: Turn,
    pub health: f32,
    /// In ticks. Below zero, it is not grown up yet, and above, it can't have young ones.
    pub age: i16,
    /// What players gave to it. This is stored apart from the rest.
    pub tag: Tag,
}

impl Record {
    /// Whether it belongs to someone, so that it has to be there.
    pub(crate) fn is_kept(&self) -> bool {
        self.bond.owner != 0 || self.species.is_golem() || !self.tag.is_empty()
    }

    /// Makes a new-born animal of a copy of its parent.
    pub(crate) fn become_young(&mut self) {
        (self.age, self.coat.sheared, self.bond.waits) = (NEW_BORN, false, false);
        self.tag = Tag::default();
        if self.species == Species::Horse {
            // It has to be tamed on its own.
            (self.bond.owner, self.build.has_saddle, self.build.armour) = (0, false, 0);
        }
        if self.species == Species::Fox {
            (self.bond.owner, self.coat.colour) = (0, 0);
        }
        if self.species == Species::Goat {
            self.coat.colour &= goats::looks::SCREAMS;
        }
        self.health = pets::most_health(self.species, &self.bond, &self.build);
    }
}

/// The age of a new-born animal.
pub const NEW_BORN: i16 = -24000;

/// Steps for positions along X and Z, and for heights, in each block.
const STEPS: f32 = 1024.0;
const HEIGHT_STEPS: f32 = 64.0;
/// The same for health.
const HEALTH: f32 = 4.0;
/// Pets can have more, and their owner takes the space of their age. So both are less exact, and
/// the direction too. This many ticks are one step.
const PET_HEALTH: f32 = 2.0;
/// The same for golems, because iron ones have a lot.
const GOLEM_HEALTH: f32 = 1.0;
const PET_AGE: u16 = 128;
/// Horses need even more space for what is special about them.
const HORSE_AGE: u16 = 256;

/// How exactly the health of everything but pets is stored.
fn steps(species: Species) -> f32 {
    if species.is_golem() {
        GOLEM_HEALTH
    } else {
        HEALTH
    }
}

impl Record {
    /// Everything about it in numbers of 15 bits, because bigger ones can't be stored.
    fn numbers(&self) -> [u16; PARTS] {
        let (cell, part) = (self.spot.cell, self.spot.part);
        let along =
            |cell: i32, part: f32| (cell.rem_euclid(REGION) as u16) << 10 | (part * STEPS) as u16;
        let height = (cell.y - MIN_Y).clamp(0, 500) as u16;
        let age = (i32::from(self.age) - i32::from(NEW_BORN)).clamp(0, 0x7FFF) as u16;
        let health = |steps: f32| (self.health * steps).clamp(1.0, 127.0) as u16;
        let build = &self.build;
        let (looks, state, last) = if self.species == Species::Horse {
            let looks = u16::from(self.coat.colour & 7)
                | u16::from(self.bond.variant & 7) << 3
                | u16::from(self.bond.owner != 0) << 6
                | u16::from(build.has_saddle) << 7
                | u16::from(build.armour & 7) << 8;
            let state = health(HEALTH)
                | u16::from(build.speed & Build::MOST_SPEED) << 7
                | (self.yaw.0.wrapping_add(1 << 12) >> 13) << 12;
            let last = age.div_ceil(HORSE_AGE).min(127)
                | u16::from(build.jump & Build::MOST) << 7
                | u16::from(build.health & Build::MOST) << 11;
            (looks, state, last)
        } else if self.species.knows_someone() {
            let looks = u16::from(self.bond.variant & 15)
                | u16::from(self.coat.colour) << 4
                | u16::from(self.bond.waits) << 8
                | (self.yaw.0.wrapping_add(1 << 13) >> 14) << 9;
            // Rounded up, so that nobody becomes a child again.
            let state = health(PET_HEALTH) | age.div_ceil(PET_AGE).min(255) << 7;
            (looks, state, self.bond.owner)
        } else {
            (
                self.coat.number(),
                health(steps(self.species)) | (self.yaw.0 >> 8) << 7,
                age,
            )
        };
        [
            (1 + self.species as u16) | looks << 4,
            along(cell.x, part[0]),
            along(cell.z, part[2]),
            height << 6 | (part[1] * HEIGHT_STEPS) as u16,
            state,
            last,
        ]
    }

    /// `None` if there is no animal.
    fn from_numbers(region: Chunk, numbers: &[u16; PARTS]) -> Option<Self> {
        let [kind, x, z, y, state, last] = *numbers;
        let species = *Species::ANIMALS.get(usize::from(kind & 15).checked_sub(1)?)?;
        let cell = |region: i32, number: u16| region * REGION + i32::from(number >> 10);
        let part = |number: u16| f32::from(number & 1023) / STEPS;
        let looks = kind >> 4;
        let mut build = Build::default();
        let (coat, bond, yaw, steps, age) = if species == Species::Horse {
            let coat = Coat {
                climate: Climate::Temperate,
                colour: (looks & 7) as u8,
                sheared: false,
            };
            let bond = Bond {
                owner: if looks >> 6 & 1 != 0 {
                    Bond::SOMEONE
                } else {
                    0
                },
                variant: (looks >> 3 & 7) as u8,
                ..Bond::default()
            };
            build = Build {
                speed: (state >> 7) as u8 & Build::MOST_SPEED,
                jump: (last >> 7) as u8 & Build::MOST,
                health: (last >> 11) as u8 & Build::MOST,
                has_saddle: looks >> 7 & 1 != 0,
                armour: (looks >> 8 & 7) as u8,
            };
            let yaw = (state >> 12) << 13;
            (coat, bond, yaw, HEALTH, (last & 127) * HORSE_AGE)
        } else if species.knows_someone() {
            let coat = Coat {
                climate: Climate::Temperate,
                colour: (looks >> 4 & 15) as u8,
                sheared: false,
            };
            let bond = Bond {
                owner: last,
                variant: (looks & 15) as u8,
                waits: looks >> 8 & 1 != 0,
                ..Bond::default()
            };
            let yaw = (looks >> 9) << 14;
            (coat, bond, yaw, PET_HEALTH, (state >> 7) * PET_AGE)
        } else {
            let (coat, yaw) = (Coat::from_number(looks), (state >> 7) << 8);
            (coat, Bond::default(), yaw, steps(species), last)
        };
        Some(Self {
            species,
            coat,
            bond,
            build,
            spot: Spot {
                cell: Pos {
                    x: cell(region.0, x),
                    y: i32::from(y >> 6) + MIN_Y,
                    z: cell(region.1, z),
                },
                part: [part(x), f32::from(y & 63) / HEIGHT_STEPS, part(z)],
            },
            yaw: Turn(yaw),
            health: f32::from(state & 127) / steps,
            age: (i32::from(age) + i32::from(NEW_BORN)) as i16,
            tag: Tag::default(),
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
    (kept::HERDS_X + x, z)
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

    /// The next animal of it that isn't there, and its number. The first numbers belong to the
    /// herds.
    pub(crate) fn next_missing(
        &self,
        terrain: &Terrain,
        from: usize,
        is_there: impl Fn(Home) -> bool,
    ) -> Option<(usize, Home, Record)> {
        const FIRST: usize = HERDS * HERD;
        for place in from / HERD..HERDS {
            let herd = self.untouched(terrain, place).into_iter().enumerate();
            for (member, animal) in herd {
                let number = place * HERD + member;
                if let Some((home, record)) = animal
                    && number >= from
                    && !is_there(home)
                {
                    return Some((number, home, record));
                }
            }
        }
        for (home, record) in self.stored() {
            if let Home::Stored { place, .. } = home
                && FIRST + usize::from(place) >= from
                && !is_there(home)
            {
                return Some((FIRST + usize::from(place), home, record));
            }
        }
        None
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
    if !Species::ANIMALS.contains(&record.species) {
        return Ok(home);
    }
    let region = region_of(record.spot.cell);
    let put = |edits: &mut Edits<F>, place: u8| {
        let first = HERDS + usize::from(place) * PARTS;
        edits.store_numbers(key(region), first, &record.numbers())
    };
    // The place may be one where another animal was.
    let old_place = matches!(home, Home::Stored { region: old, .. } if old == region);
    if old_place && !record.tag.is_empty() {
        store_tag(edits, home, &record.tag)?;
    }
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
    store_tag(edits, Home::Stored { region, place }, &record.tag)?;
    put(edits, place)?;
    // Only now, so that it doesn't get lost if the power goes out in between.
    forget(edits, home)?;
    Ok(Home::Stored { region, place })
}

fn key_of_tags((x, z): Chunk) -> Chunk {
    (kept::TAGS_X + x, z)
}

/// Stores what players gave to an animal that has a place of its own.
#[inline(never)]
pub(crate) fn store_tag<F: Flash>(
    edits: &mut Edits<F>,
    home: Home,
    tag: &Tag,
) -> Result<(), Failed> {
    let Home::Stored { region, place } = home else {
        return Ok(());
    };
    let first = usize::from(place) * Tag::PARTS;
    edits.store_numbers(key_of_tags(region), first, &tag.numbers())
}

/// What players gave to an animal.
#[inline(never)]
pub(crate) fn tag_of<F: Flash>(edits: &mut Edits<F>, home: Home) -> Result<Tag, Failed> {
    let Home::Stored { region, place } = home else {
        return Ok(Tag::default());
    };
    let mut all = [0; MOST_STORED * Tag::PARTS];
    edits.load_numbers(key_of_tags(region), &mut all)?;
    let tags = all.as_chunks().0;
    Ok(Tag::from_numbers(tags[usize::from(place)]))
}

/// Notes that an animal is not there any more.
pub fn forget<F: Flash>(edits: &mut Edits<F>, home: Home) -> Result<(), Failed> {
    match home {
        Home::New => Ok(()),
        Home::Stored { region, place } => {
            edits.clear_number(key(region), HERDS + usize::from(place) * PARTS)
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
    let mut colour = None;
    for (i, place) in herd.iter_mut().take(size(species, random)).enumerate() {
        for _ in 0..4 {
            let found = meadow(terrain, species, corner.0 + at[0], corner.1 + at[1]);
            if let Some((cell, kind)) = found {
                let mut animal = new_animal(species, kind, Spot::on(cell), random);
                // All of them have the same colour, but horses not the same markings.
                let own = match species {
                    Species::Horse | Species::Rabbit => Some(&mut animal.coat.colour),
                    Species::Fox => Some(&mut animal.bond.variant),
                    _ => None,
                };
                if let Some(own) = own {
                    *own = *colour.get_or_insert(*own);
                }
                foxes::take_place(&mut animal, i);
                bears::take_place(&mut animal, i);
                *place = Some(animal);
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
pub fn new_animal(species: Species, land: Kind, spot: Spot, random: &mut Random) -> Record {
    let mut coat = Coat::new(Climate::of(land), random);
    if species.is_pet() {
        coat.colour = colour::RED;
    }
    if species.is_golem() {
        coat.colour = 0;
    }
    let mut bond = pets::new_bond(species, land, random);
    let mut build = Build::default();
    if species == Species::Horse {
        [coat.colour, bond.variant] = horses::new_looks(random);
        build = Build::new(random);
    }
    if species == Species::Rabbit {
        coat.colour = rabbits::new_looks(land, random);
    }
    if species == Species::Fox {
        [coat.colour, bond.variant] = foxes::new_looks(land, random);
    }
    if species == Species::Goat {
        coat.colour = goats::new_looks(random);
    }
    let mut animal = Record {
        species,
        coat,
        bond,
        build,
        spot,
        yaw: Turn(random.below(1 << 16) as u16),
        health: pets::most_health(species, &bond, &build),
        age: if random.below(20) == 0 { NEW_BORN } else { 0 },
        tag: Tag::default(),
    };
    if species == Species::Goat && animal.age < 0 {
        animal.coat.colour &= goats::looks::SCREAMS; // it has both horns
    }
    animal
}

/// How many of a species come together.
pub fn size(species: Species, random: &mut Random) -> usize {
    match species {
        Species::Rabbit => 2 + random.below(2) as usize,
        Species::Fox => 2 + random.below(3) as usize,
        Species::Goat => 1 + random.below(3) as usize,
        Species::PolarBear => 1 + random.below(2) as usize,
        _ => HERD,
    }
}

/// A species that lives in some kind of landscape. `None` stands for all that are missing here.
pub fn species_in(kind: Kind, random: &mut Random) -> Option<Species> {
    // How often there are wolves or horses, and together with them other animals of the original
    // game, such as foxes. The horses also take the place of the donkeys.
    let (special, others) = match kind {
        Kind::Plains => (6, 6),
        Kind::Forest => (5, 5),
        Kind::Hills => (0, 5),
        Kind::BirchForest => (0, 0),
        Kind::Taiga => (8, 20),
        // Rabbits, and now and then camels.
        Kind::Desert => return (random.below(13) < 12).then_some(Species::Rabbit),
        Kind::SnowyPlains => {
            return Some(match random.below(11) {
                0..10 => Species::Rabbit,
                _ => Species::PolarBear,
            });
        }
        Kind::Peaks => {
            return Some(match random.below(9) {
                0..5 => Species::Goat,
                _ => Species::Rabbit,
            });
        }
        _ => return None,
    };
    match random.below(40 + others) {
        0..12 => Some(Species::Sheep),
        12..22 => Some(Species::Pig),
        22..32 => Some(Species::Chicken),
        32..40 => Some(Species::Cow),
        number if number < 40 + special => Some(match kind {
            Kind::Plains => Species::Horse,
            _ => Species::Wolf,
        }),
        48..52 if kind == Kind::Taiga => Some(Species::Rabbit),
        52.. if kind == Kind::Taiga => Some(Species::Fox),
        _ => None,
    }
}

/// Whether a species comes to such ground.
pub fn lives_on(species: Species, ground: u16) -> bool {
    match ground {
        GRASS_BLOCK | SNOWY_GRASS_BLOCK => true,
        SAND => species == Species::Rabbit,
        SNOW_BLOCK => matches!(species, Species::Rabbit | Species::Goat),
        _ => false,
    }
}

/// The place above the ground in a column of the generated world, if such animals live there.
fn meadow(terrain: &Terrain, species: Species, x: i32, z: i32) -> Option<(Pos, Kind)> {
    let pillar = terrain.pillar(x, z);
    let kind = pillar.column.kind;
    let ground = i32::from(pillar.column.ground);
    let is_home = lives_on(species, kind.look().top);
    let is_free = |y| !Block::of(pillar.block(y)).has(flags::SOLID);
    let y = ground + 1;
    let fits = is_home && ground >= WATER_Y && is_free(y) && is_free(y + 1);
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

    /// How far away a region is from the nearest player, as a square.
    pub fn away(&self, region: Chunk) -> i32 {
        let squares = self.players.iter().flatten();
        let away = squares.map(|square| {
            let (x, z) = (region.0 - square.middle.0, region.1 - square.middle.1);
            x.saturating_mul(x).saturating_add(z.saturating_mul(z))
        });
        away.min().unwrap_or(i32::MAX)
    }

    /// Whether the animals of a region are there.
    pub(crate) fn has(&self, region: Chunk) -> bool {
        let mut squares = self.players.iter().flatten();
        squares.any(|square| square.has(region))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_about_animals_can_be_stored() {
        const LARGEST: u16 = (1 << 15) - 1;
        let random = &mut Random::new(3);
        let region = (-5, 7);
        for i in 0..20_000 {
            let species = Species::ANIMALS[i % Species::ANIMALS.len()];
            let mut below = |n: u32| random.below(n);
            let pet = species.knows_someone();
            let cell = Pos {
                x: region.0 * REGION + below(REGION as u32) as i32,
                y: below(384) as i32 + MIN_Y,
                z: region.1 * REGION + below(REGION as u32) as i32,
            };
            let is_horse = species == Species::Horse;
            let build = Build {
                speed: below(32) as u8,
                jump: below(16) as u8,
                health: below(16) as u8,
                has_saddle: below(2) == 1,
                armour: below(7) as u8,
            };
            let old = Record {
                species,
                build: if is_horse { build } else { Build::default() },
                coat: Coat {
                    climate: match below(3) {
                        1 if !pet && !is_horse => Climate::Cold,
                        2 if !pet && !is_horse => Climate::Warm,
                        _ => Climate::Temperate,
                    },
                    colour: below(if is_horse { 7 } else { 16 }) as u8,
                    sheared: !pet && !is_horse && below(2) == 1,
                },
                bond: match pet {
                    true => Bond {
                        owner: below(u32::from(LARGEST) + 1) as u16,
                        variant: below(11) as u8,
                        waits: below(2) == 1,
                        ..Bond::default()
                    },
                    false if is_horse => Bond {
                        owner: [0, Bond::SOMEONE][below(2) as usize],
                        variant: below(5) as u8,
                        ..Bond::default()
                    },
                    false => Bond::default(),
                },
                spot: Spot {
                    cell,
                    part: [0, 1, 2].map(|_| below(1024) as f32 / 1024.0),
                },
                yaw: Turn(below(1 << 16) as u16),
                health: match species {
                    _ if species.is_golem() => (1 + below(100)) as f32,
                    _ => (1 + below(if pet { 80 } else { 40 })) as f32 / 2.0,
                },
                age: below(30_001) as i16 + NEW_BORN,
                tag: Tag::default(),
            };
            let numbers = old.numbers();
            assert!(numbers.iter().all(|&number| number <= LARGEST), "{old:?}");
            let new = Record::from_numbers(region, &numbers).unwrap();
            assert_eq!(new.species, old.species);
            assert_eq!((new.bond, new.health), (old.bond, old.health));
            assert_eq!(new.coat.colour, old.coat.colour);
            assert_eq!(new.coat.sheared, old.coat.sheared);
            assert!(new.coat.climate as u8 == old.coat.climate as u8);
            assert_eq!(new.spot.cell, old.spot.cell);
            assert!(new.spot.square_to(&old.spot) < 0.001);
            let turned = (new.yaw.0.wrapping_sub(old.yaw.0) as i16).unsigned_abs();
            let most = match species {
                _ if pet => 1 << 13,
                Species::Horse => 1 << 12,
                _ => 1 << 8,
            };
            assert!(turned <= most);
            let aged = i32::from(new.age) - i32::from(old.age);
            let steps = if is_horse { HORSE_AGE } else { PET_AGE };
            assert!((0..i32::from(steps)).contains(&aged));
            assert!(new.age >= 0 || old.age < 0, "nobody becomes a child again");
            assert_eq!(new.build, old.build);
        }
    }
}

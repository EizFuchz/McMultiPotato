//! Remembers where players were when they left and what they had, along with the changes to the
//! world.
//!
//! Each player gets a chunk of their own far outside the world, where the numbers below are stored
//! as if they were blocks. That way they are as safe from power cuts as everything that was built.

use crate::{
    beds::Home,
    blocks::Pos,
    body::MAX_HEALTH,
    edits::{Edits, Failed, Flash, MAX_NUMBERS, kept},
    effects::{self, Effect, Effects},
    experience::Experience,
    feats::{self, Done},
    game::{Mode, Name},
    inventory::{Inventory, SLOTS, Stack},
    math::Turn,
    terrain::MIN_Y,
};

/// Coordinates take 5 numbers of 13 bits each, so that they are exact. Rounding could put someone
/// inside a wall or floor.
const PARTS: usize = 5;
const PART_BITS: usize = 13;

/// Three coordinates, the direction, and a checksum.
const NUMBERS: usize = 3 * PARTS + 2;

/// The player's bed: X and Z in two parts each, then the height and where the player looked. All are
/// 0 if there is none.
const HOME: usize = NUMBERS;
const HOME_NUMBERS: usize = 5;

/// Decides what enchanting tables offer, in two parts.
const SEED: usize = HOME + HOME_NUMBERS + 2;
const SEED_BITS: u32 = 15;
/// The player's advancements, in three parts. There were fewer in the beginning.
const FEATS: [usize; 3] = [HOME + HOME_NUMBERS, HOME + HOME_NUMBERS + 1, SEED + 2];
const FEAT_BITS: usize = feats::BITS / FEATS.len();
const _: () = assert!(FEATS[2] < ITEMS && FEAT_BITS == 15);

/// Further numbers for the inventory: the item in each slot, how many, and the selected place.
///
/// They need no checksum, because it does no harm if some of them are from another time.
const ITEMS: usize = 32;
const COUNTS: usize = ITEMS + SLOTS;
const SELECTED: usize = COUNTS + SLOTS;
const DAMAGES: usize = SELECTED + 1;
/// How the player is doing. These are one more than the number, and 0 if nothing is known.
const SURVIVAL: usize = DAMAGES + SLOTS;
const HEALTH: usize = SURVIVAL + 1;
const FOOD: usize = HEALTH + 1;
const SATURATION: usize = FOOD + 1;
/// The level, how far it is to the next one, and all points in two parts.
const LEVEL: usize = SATURATION + 1;
const PROGRESS: usize = LEVEL + 1;
const POINTS: usize = PROGRESS + 1;
const POINT_BITS: u32 = 15;
/// Two numbers for each effect, and the golden hearts.
const EFFECTS: usize = POINTS + 2;
const GOLD: usize = EFFECTS + 2 * effects::MOST;
const ALL: usize = GOLD + 1;
const _: () = assert!(ALL <= MAX_NUMBERS);

/// The way to the next level is stored in this many steps, and it is never complete.
const STEPS: f32 = 40_000.0;
const MOST_PROGRESS: f32 = 0.99999;
const GOLD_STEPS: f32 = 50.0;

/// How a player is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Condition {
    pub mode: Mode,
    pub health: f32,
    pub food: u8,
    pub saturation: f32,
    pub home: Option<Home>,
    pub experience: Experience,
    pub effects: Effects,
    pub gold: f32,
    pub feats: Done,
    /// What decides the offers of enchanting tables, or 0 if nothing does yet.
    pub seed: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The middle of the player's feet.
    pub at: [f64; 3],
    /// In degrees. These are rounded when they are stored.
    pub yaw: f32,
    pub pitch: f32,
    pub flying: bool,
}

/// A different number for every name, as far as possible.
pub fn hash(name: &Name) -> u32 {
    let mix = |hash: u32, byte: &u8| (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193);
    name.as_str().as_bytes().iter().fold(0x811C_9DC5, mix)
}

/// Not the same as for other names, nor when some of the numbers are from another time.
fn checksum(name: &Name, numbers: &[u16]) -> u16 {
    let mix = |hash: u32, number: &u16| {
        let hash = (hash ^ u32::from(*number)).wrapping_mul(0x85EB_CA77);
        hash ^ hash >> 15
    };
    numbers.iter().fold(hash(name).rotate_left(16), mix) as u16 & 0x7FFF
}

impl Place {
    /// All of them are below 2^15, because that is what a stored change has space for.
    fn numbers(&self, name: &Name) -> [u16; NUMBERS] {
        let mut numbers = [0; NUMBERS];
        for (parts, c) in numbers.as_chunks_mut::<PARTS>().0.iter_mut().zip(self.at) {
            for (i, part) in parts.iter_mut().enumerate() {
                *part = (c.to_bits() >> (i * PART_BITS)) as u16 & ((1 << PART_BITS) - 1);
            }
        }
        // 256 steps for a full turn, and 64 for half a turn.
        let yaw = u16::from((self.yaw.clamp(-1e6, 1e6) * (256.0 / 360.0)) as i32 as u8);
        let pitch = ((self.pitch.clamp(-90.0, 90.0) + 90.0) * (63.0 / 180.0) + 0.5) as u16;
        numbers[3 * PARTS] = yaw << 7 | pitch << 1 | u16::from(self.flying);
        numbers[NUMBERS - 1] = checksum(name, &numbers[..NUMBERS - 1]);
        numbers
    }

    fn from_numbers(numbers: &[u16; NUMBERS], name: &Name) -> Option<Self> {
        if numbers[NUMBERS - 1] != checksum(name, &numbers[..NUMBERS - 1]) {
            return None;
        }
        let mut at = [0.0; 3];
        for (parts, c) in numbers.as_chunks::<PARTS>().0.iter().zip(&mut at) {
            let join = |bits, part: &u16| bits << PART_BITS | u64::from(*part);
            *c = f64::from_bits(parts.iter().rev().fold(0, join));
        }
        let look = numbers[3 * PARTS];
        Some(Self {
            at,
            yaw: f32::from(look >> 7) * (360.0 / 256.0),
            pitch: f32::from(look >> 1 & 63) * (180.0 / 63.0) - 90.0,
            flying: look & 1 != 0,
        })
    }
}

/// More than the world is wide.
const FAR: i32 = 1 << (2 * PART_BITS - 1);
/// Directions for the way out of bed: this many bits of a full turn.
const LOOK_BITS: usize = 6;

fn numbers_of_home(home: &Home) -> [u16; HOME_NUMBERS] {
    let parts = |c: i32| {
        let c = (c + FAR) as u32;
        let low = c & ((1 << PART_BITS) - 1);
        [low as u16, (c >> PART_BITS) as u16]
    };
    let ([a, b], [c, d]) = (parts(home.bed.x), parts(home.bed.z));
    let look = Turn::degrees(home.yaw).0 >> (u16::BITS as usize - LOOK_BITS);
    let height = (home.bed.y - MIN_Y + 1) as u16;
    [a, b, c, d, height << LOOK_BITS | look]
}

fn home_from_numbers(numbers: &[u16; HOME_NUMBERS]) -> Option<Home> {
    let join = |low: u16, high: u16| (i32::from(high) << PART_BITS | i32::from(low)) - FAR;
    let &[a, b, c, d, last] = numbers;
    let height = i32::from(last >> LOOK_BITS)
        .checked_sub(1)
        .filter(|&y| y >= 0)?;
    let bed = Pos {
        x: join(a, b),
        y: height + MIN_Y,
        z: join(c, d),
    };
    let yaw = Turn(last << (u16::BITS as usize - LOOK_BITS)).in_degrees();
    Some(Home { bed, yaw })
}

/// Where a player was, what they had and how they were. There is no place if they are new, or fell
/// out of the world, and no condition if nothing is known about it.
pub fn load<F: Flash>(
    edits: &mut Edits<F>,
    name: &Name,
) -> (Option<Place>, Inventory, Option<Condition>) {
    let mut inventory = Inventory::default();
    let mut numbers = [0; ALL];
    if (edits.load_numbers((kept::PLAYERS_X, hash(name) as i32), &mut numbers)).is_err() {
        return (None, inventory, None);
    }
    for slot in 0..SLOTS {
        let stored = [ITEMS, COUNTS, DAMAGES].map(|first| numbers[first + slot]);
        inventory.set(slot as i32, Stack::from_numbers(stored));
    }
    inventory.select(numbers[SELECTED].into());

    let place = numbers
        .first_chunk()
        .and_then(|n| Place::from_numbers(n, name));
    let is_fine = |p: &Place| p.at.iter().all(|c| c.is_finite()) && p.at[1] >= MIN_Y.into();

    let known = |key: usize| numbers[key].checked_sub(1);
    let condition = known(SURVIVAL).map(|mode| Condition {
        mode: if mode == 1 {
            Mode::Survival
        } else {
            Mode::Creative
        },
        health: (f32::from(known(HEALTH).unwrap_or(2000)) / 100.0).clamp(0.5, MAX_HEALTH),
        food: known(FOOD).unwrap_or(20).min(20) as u8,
        saturation: (f32::from(known(SATURATION).unwrap_or(0)) / 100.0).min(20.0),
        home: numbers[HOME..].first_chunk().and_then(home_from_numbers),
        experience: Experience {
            level: numbers[LEVEL].min(Experience::MOST_LEVELS),
            progress: (f32::from(numbers[PROGRESS]) / STEPS).min(MOST_PROGRESS),
            total: u32::from(numbers[POINTS + 1]) << POINT_BITS | u32::from(numbers[POINTS]),
        },
        effects: Effects(core::array::from_fn(|i| {
            Effect::from_numbers([numbers[EFFECTS + 2 * i], numbers[EFFECTS + 2 * i + 1]])
        })),
        gold: f32::from(numbers[GOLD]) / GOLD_STEPS,
        feats: (FEATS.iter().rev())
            .fold(0, |feats, &at| feats << FEAT_BITS | Done::from(numbers[at])),
        seed: i32::from(numbers[SEED + 1]) << SEED_BITS | i32::from(numbers[SEED]),
    });
    (place.filter(is_fine), inventory, condition)
}

/// Stores where a player is and what they have. Costs nothing if that is known already.
pub fn save<F: Flash>(
    edits: &mut Edits<F>,
    name: &Name,
    place: &Place,
    inventory: &Inventory,
    condition: &Condition,
) -> Result<(), Failed> {
    // What is still in the crafting grid should not get lost.
    let mut inventory = inventory.clone();
    inventory.close(&mut |_| {});
    let mut numbers = [0; ALL];
    numbers[..NUMBERS].copy_from_slice(&place.numbers(name));
    for slot in 0..SLOTS {
        let stored = inventory.get(slot).numbers();
        for (first, number) in [ITEMS, COUNTS, DAMAGES].into_iter().zip(stored) {
            numbers[first + slot] = number;
        }
    }
    if let Some(home) = &condition.home {
        numbers[HOME..][..HOME_NUMBERS].copy_from_slice(&numbers_of_home(home));
    }
    for (part, &at) in FEATS.iter().enumerate() {
        numbers[at] = (condition.feats >> (part * FEAT_BITS)) as u16 & ((1 << FEAT_BITS) - 1);
    }
    numbers[SEED] = (condition.seed & ((1 << SEED_BITS) - 1)) as u16;
    numbers[SEED + 1] = (condition.seed >> SEED_BITS) as u16 & ((1 << SEED_BITS) - 1);
    numbers[SURVIVAL] = 1 + u16::from(condition.mode == Mode::Survival);
    numbers[HEALTH] = 1 + (condition.health * 100.0) as u16;
    numbers[FOOD] = 1 + u16::from(condition.food);
    numbers[SATURATION] = 1 + (condition.saturation * 100.0) as u16;
    let own = &condition.experience;
    numbers[LEVEL] = own.level;
    numbers[PROGRESS] = (own.progress * STEPS + 0.5) as u16;
    numbers[POINTS] = (own.total & ((1 << POINT_BITS) - 1)) as u16;
    numbers[POINTS + 1] = (own.total >> POINT_BITS) as u16;
    let effects = condition.effects.0.iter().map(Effect::numbers);
    for (pair, own) in numbers[EFFECTS..].as_chunks_mut().0.iter_mut().zip(effects) {
        *pair = own;
    }
    numbers[GOLD] = (condition.gold * GOLD_STEPS) as u16;
    numbers[SELECTED] = inventory.selected().into();
    edits.store_numbers((kept::PLAYERS_X, hash(name) as i32), 0, &numbers)
}

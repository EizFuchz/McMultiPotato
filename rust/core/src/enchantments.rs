//! Enchantments: which items can have them, and what an enchanting table offers.
//!
//! The rules, numbers and random numbers are those of the original game, so that the same seed
//! leads to the same offers.

use crate::generated::{
    enchantments::{CURSE, ENCHANTABLE, ENCHANTMENTS, IN_TABLE, NAMES},
    ids::item::{BOOK, ENCHANTED_BOOK},
};

pub use crate::generated::enchantments::kind;

/// What is the same for every item with this enchantment.
pub struct Enchantment {
    /// The highest level.
    pub most: u8,
    pub weight: u8,
    /// How many levels an anvil wants for each level of it.
    pub anvil: u8,
    /// Between which powers each level of it is found: for the first one, and how much more for
    /// each further one.
    pub least: (u8, u8),
    pub highest: (u8, u8),
    /// The groups of items that can have it, and that find it in an enchanting table.
    pub items: u8,
    pub primary: u8,
    /// Others that can't be on the same item, one bit for each.
    pub apart: u64,
}

impl Enchantment {
    pub fn of(kind: u8) -> &'static Self {
        &ENCHANTMENTS[usize::from(kind).min(ENCHANTMENTS.len() - 1)]
    }

    /// The power from which on a level is found.
    pub fn least_power(&self, level: u8) -> u16 {
        let (first, more) = self.least;
        u16::from(first) + u16::from(more) * u16::from(level - 1)
    }

    /// Whether this power is enough for a level, and not too much.
    fn is_found(&self, level: u8, power: i32) -> bool {
        let at =
            |(first, more): (u8, u8)| i32::from(first) + i32::from(more) * i32::from(level - 1);
        (at(self.least)..=at(self.highest)).contains(&power)
    }
}

/// The number of an enchantment.
pub fn by_name(name: &str) -> Option<u8> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    NAMES
        .iter()
        .position(|other| *other == name)
        .map(|i| i as u8)
}

/// The groups that an item belongs to, and how well enchanting works with it.
fn groups_of(item: u16) -> (u32, u8) {
    let place = ENCHANTABLE.binary_search_by_key(&item, |row| row.0);
    place.map_or((0, 0), |i| (ENCHANTABLE[i].1, ENCHANTABLE[i].2))
}

/// Whether an enchanting table can do something with an item that has no enchantments yet.
pub fn is_enchantable(item: u16) -> bool {
    groups_of(item).1 > 0
}

/// Whether an item can have an enchantment.
pub fn fits(kind: u8, item: u16) -> bool {
    groups_of(item).0 >> Enchantment::of(kind).items & 1 != 0
}

pub fn is_curse(kind: u8) -> bool {
    CURSE >> kind & 1 != 0
}

/// Whether two different enchantments can be on the same item.
pub fn go_together(a: u8, b: u8) -> bool {
    a != b && Enchantment::of(a).apart >> b & 1 == 0
}

/// More than any item can have.
pub const MOST: usize = 10;

/// The enchantments of an item, and their levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Enchantments([(u8, u8); MOST]);

impl Enchantments {
    pub fn iter(&self) -> impl Iterator<Item = (u8, u8)> + Clone {
        self.0.iter().copied().take_while(|(_, level)| *level > 0)
    }

    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.0[0].1 == 0
    }

    /// The level of an enchantment, or 0.
    pub fn level(&self, kind: u8) -> u8 {
        let mut all = self.iter();
        all.find(|one| one.0 == kind).map_or(0, |one| one.1)
    }

    /// Adds an enchantment, or changes its level. They are always in the same order, so that equal
    /// ones are equal. Returns whether there was space.
    pub fn set(&mut self, kind: u8, level: u8) -> bool {
        self.retain(|other| other != kind);
        let len = self.len();
        if level == 0 {
            return true;
        }
        if len == MOST || usize::from(kind) >= ENCHANTMENTS.len() {
            return false;
        }
        let place = self.iter().take_while(|one| one.0 < kind).count();
        self.0.copy_within(place..len, place + 1);
        self.0[place] = (kind, level);
        true
    }

    pub fn retain(&mut self, mut stays: impl FnMut(u8) -> bool) {
        let old = core::mem::take(self);
        for (place, one) in (self.0.iter_mut()).zip(old.iter().filter(|one| stays(one.0))) {
            *place = one;
        }
    }
}

/// The random numbers of Java.
pub struct JavaRandom(u64);

impl JavaRandom {
    const FACTOR: u64 = 0x5_DEEC_E66D;
    const MASK: u64 = (1 << 48) - 1;

    pub fn new(seed: i32) -> Self {
        Self((i64::from(seed) as u64 ^ Self::FACTOR) & Self::MASK)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.0 = (self.0.wrapping_mul(Self::FACTOR).wrapping_add(0xB)) & Self::MASK;
        (self.0 as i64 >> (48 - bits)) as i32
    }

    /// From 0 to just below the limit.
    pub fn below(&mut self, limit: i32) -> i32 {
        if limit & (limit - 1) == 0 {
            return ((i64::from(limit) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let result = bits % limit;
            if bits.wrapping_sub(result).wrapping_add(limit - 1) >= 0 {
                return result;
            }
        }
    }

    fn fraction(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }
}

/// Whether an item finds an enchantment when it is enchanted at random.
fn is_found(kind: u8, item: u16, groups: u32) -> bool {
    item == BOOK || groups >> Enchantment::of(kind).primary & 1 != 0
}

/// The highest level of an enchantment that this power is right for.
fn level_for(kind: u8, power: i32) -> Option<u8> {
    let enchantment = Enchantment::of(kind);
    let mut levels = (1..=enchantment.most).rev();
    levels.find(|&level| enchantment.is_found(level, power))
}

/// Chooses random enchantments for an item, out of some kinds. They come in the order in which they
/// were found.
pub fn choose(random: &mut JavaRandom, item: u16, power: i32, from: &[u8], found: &mut Found) {
    *found = Found::default();
    let (groups, value) = groups_of(item);
    if value == 0 {
        return;
    }
    let quarter = i32::from(value) / 4 + 1;
    let power = power + 1 + random.below(quarter) + random.below(quarter);
    let change = (random.fraction() + random.fraction() - 1.0) * 0.15;
    let exact = power as f32 + power as f32 * change;
    let mut power = crate::math::floor(exact + 0.5).max(1);

    let first_power = power;
    let fits = |kind: u8, found: &Found| {
        let goes = found.iter().all(|other| go_together(other.0, kind));
        goes && is_found(kind, item, groups) && level_for(kind, first_power).is_some()
    };
    loop {
        let weight = |kind: &u8| i32::from(Enchantment::of(*kind).weight);
        let kinds = || from.iter().filter(|&&kind| fits(kind, found));
        let total: i32 = kinds().map(weight).sum();
        if total == 0 {
            return;
        }
        let mut left = random.below(total);
        let chosen = kinds().find(|kind| {
            left -= weight(kind);
            left < 0
        });
        if let Some(&kind) = chosen {
            found.add(kind, level_for(kind, first_power).unwrap_or(1));
        }
        if random.below(50) > power {
            return;
        }
        power /= 2;
    }
}

/// What was found, in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    all: [(u8, u8); MOST],
    len: usize,
}

impl Found {
    pub fn iter(&self) -> impl Iterator<Item = (u8, u8)> + '_ {
        self.all[..self.len].iter().copied()
    }

    fn add(&mut self, kind: u8, level: u8) {
        if let Some(place) = self.all.get_mut(self.len) {
            *place = (kind, level);
            self.len += 1;
        }
    }

    fn remove(&mut self, place: usize) {
        self.all.copy_within(place + 1..self.len, place);
        self.len -= 1;
    }
}

/// One of the three offers of an enchanting table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    /// How many levels someone must have, or 0 for no offer.
    pub power: u8,
    /// The enchantment that is told before, and its level.
    pub clue: Option<(u8, u8)>,
}

/// The bookshelves that count.
pub const MOST_SHELVES: u8 = 15;

/// What an enchanting table offers for an item.
pub fn offers(seed: i32, item: u16, shelves: u8) -> [Offer; 3] {
    let mut offers = [Offer::default(); 3];
    if !is_enchantable(item) {
        return offers;
    }
    let mut random = JavaRandom::new(seed);
    let shelves = i32::from(shelves.min(MOST_SHELVES));
    for (i, offer) in offers.iter_mut().enumerate() {
        let power = random.below(8) + 1 + (shelves >> 1) + random.below(shelves + 1);
        let power = match i {
            0 => (power / 3).max(1),
            1 => power * 2 / 3 + 1,
            _ => power.max(shelves * 2),
        };
        offer.power = if power > i as i32 { power as u8 } else { 0 };
    }
    for (i, offer) in offers.iter_mut().enumerate() {
        if offer.power > 0 {
            let (found, mut random) = take(seed, item, i, offer.power);
            if found.len > 0 {
                offer.clue = Some(found.all[random.below(found.len as i32) as usize]);
            }
        }
    }
    offers
}

/// What someone gets who takes an offer, and the random numbers after that.
pub fn take(seed: i32, item: u16, number: usize, power: u8) -> (Found, JavaRandom) {
    let mut random = JavaRandom::new(seed.wrapping_add(number as i32));
    let mut found = Found::default();
    choose(&mut random, item, power.into(), &IN_TABLE, &mut found);
    if item == BOOK && found.len > 1 {
        found.remove(random.below(found.len as i32) as usize);
    }
    (found, random)
}

/// What an item is after it was enchanted.
pub fn enchanted(item: u16) -> u16 {
    if item == BOOK { ENCHANTED_BOOK } else { item }
}

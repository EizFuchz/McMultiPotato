//! How long blocks take to break, and what they drop.

use crate::{
    blocks::{Block, NONE, flags},
    generated::ids::item::SHEARS,
    inventory::Stack,
    items::Item,
};

/// What a block drops.
pub enum Drops {
    Nothing,
    /// One of this item.
    One(u16),
    Rows(&'static [Drop]),
}

/// Something that a block drops under some conditions.
pub struct Drop {
    pub item: u16,
    /// This many, and up to `more` on top. Less than one is nothing.
    pub least: i8,
    pub more: u8,
    /// The chance of each of `more`, in 1/65535. If 0, all counts are equally likely.
    pub each: u16,
    /// The chance of anything at all.
    pub chance: u16,
    /// Whether it takes shears, or anything but shears.
    pub shears: Option<bool>,
    /// The state must meet all of these.
    pub when: &'static [When],
    /// Only possible if the row before it dropped nothing.
    pub otherwise: bool,
}

/// How much the state's number grows with each value of a property, how many values it has, and
/// the number of the wanted one.
pub struct When(pub u16, pub u8, pub u8);

/// Random numbers that are good enough for a game.
pub struct Random(u32);

impl Random {
    pub const fn new(seed: u32) -> Self {
        Self(seed | 1) // it would never leave 0
    }

    fn bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// A number from 0 to `limit - 1`.
    pub fn below(&mut self, limit: u32) -> u32 {
        ((u64::from(self.bits()) * u64::from(limit)) >> 32) as u32
    }

    /// A number from 0 to nearly `limit`.
    #[inline(never)]
    pub fn up_to(&mut self, limit: f32) -> f32 {
        self.below(1000) as f32 * (limit / 1000.0)
    }

    /// A number from nearly `-limit` to nearly `limit`, more likely one in the middle.
    pub(crate) fn around(&mut self, limit: f32) -> f32 {
        self.up_to(limit) - self.up_to(limit)
    }

    /// Whether something with a chance of `share` in 65535 happens.
    fn happens(&mut self, share: u16) -> bool {
        self.below(65535) < share.into()
    }
}

/// How much of a block breaks in each tick. From 1 on, it breaks at once. 0 means never.
pub fn progress(state: u16, item: u16, under_water: bool, on_ground: bool) -> f32 {
    let block = Block::of(state);
    match block.hardness {
        NONE => return 0.0,
        0 => return f32::INFINITY,
        _ => {}
    }
    let mut speed = Item::of(item).tool().speed_on(block);
    if under_water {
        speed /= 5.0;
    }
    if !on_ground {
        speed /= 5.0;
    }
    let slowness = if drops_for(block, item) { 30.0 } else { 100.0 };
    speed * 100.0 / f32::from(block.hardness) / slowness
}

/// Whether a block drops what it consists of when it is broken with this item.
pub(crate) fn is_right(state: u16, item: u16) -> bool {
    drops_for(Block::of(state), item)
}

fn drops_for(block: &Block, item: u16) -> bool {
    !block.has(flags::NEEDS_TOOL) || Item::of(item).tool().is_right_for(block)
}

/// Calls `give` with everything a block drops when it is broken with this item.
pub fn drops(state: u16, item: u16, random: &mut Random, give: impl FnMut(Stack)) {
    if is_right(state, item) {
        leftovers(state, item, random, give);
    }
}

/// The same, but it doesn't matter whether the item is the right one for the block.
pub(crate) fn leftovers(state: u16, item: u16, random: &mut Random, mut give: impl FnMut(Stack)) {
    let block = Block::of(state);
    let rows = match block.drops {
        Drops::Nothing => return,
        Drops::One(item) => return give(Stack::new(item.into(), 1)),
        Drops::Rows(rows) => rows,
    };
    let mut done = false;
    for row in rows {
        done &= row.otherwise;
        let is_so = |&When(stride, count, value): &When| {
            (state - block.first) / stride % u16::from(count) == value.into()
        };
        let applies = !done
            && row.when.iter().all(is_so)
            && row.shears.is_none_or(|shears| shears == (item == SHEARS))
            && random.happens(row.chance);
        if !applies {
            continue;
        }
        done = true;
        let more = match row.each {
            0 => random.below(u32::from(row.more) + 1) as i32,
            each => (0..row.more).map(|_| i32::from(random.happens(each))).sum(),
        };
        let stack = Stack::new(row.item.into(), i32::from(row.least) + more);
        if stack.count > 0 {
            give(stack);
        }
    }
}

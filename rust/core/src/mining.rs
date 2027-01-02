//! How long blocks take to break, and what they drop.

use crate::{
    blocks::{Block, NONE, flags},
    generated::{
        blocks::{CONDITIONS, DROPS},
        ids::item::SHEARS,
    },
    inventory::Stack,
    items::Item,
};

/// What a block drops. Packed into one number, because there are so many blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drops(u16);

impl Drops {
    pub const NOTHING: Self = Self(u16::MAX);
    /// Above the number of an item.
    const ONE: u16 = 1 << 15;
    /// The bits for how many rows there are. Above them is where they begin.
    const COUNT: u32 = 5;

    pub const fn one(item: u16) -> Self {
        assert!(item < Self::ONE);
        Self(Self::ONE | item)
    }

    /// So many rows of [`DROPS`], from here on.
    pub const fn rows(first: u16, count: u16) -> Self {
        assert!(count < 1 << Self::COUNT && first < Self::ONE >> Self::COUNT);
        Self(first << Self::COUNT | count)
    }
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
    pub needs: Needs,
    pub luck: Luck,
    /// Never more than this.
    pub most: u8,
    /// What the state must be, as an index of [`CONDITIONS`].
    pub when: u8,
    /// Only possible if the row before it dropped nothing.
    pub otherwise: bool,
}

/// What the tool that breaks a block has to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    Nothing,
    Shears,
    /// The enchantment with this name.
    SilkTouch,
    NoSilkTouch,
    /// One of shears and silk touch.
    Either,
    Neither,
}

/// What the enchantment Fortune does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Luck {
    Nothing,
    /// The whole count is there several times, up to once more than the level.
    Times,
    /// Up to this many more for each level.
    More(u8),
    /// One more try for each level, see [`Drop::each`].
    Tries,
    /// Another chance, by the number in [`LUCKY`].
    Chance(u8),
}

/// The chances with Fortune, for its three levels.
const LUCKY: [[u16; 3]; 6] = [
    [1456, 1638, 2185],
    [4096, 5461, 6554],
    [36044, 50462, 65535],
    [364, 410, 546],
    [9362, 16384, 65535],
    [1820, 2048, 2731],
];

/// What a block is broken with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Breaker {
    /// 0 is a hand, or anything else that is no tool.
    pub item: u16,
    pub silk_touch: bool,
    /// The level of this enchantment.
    pub fortune: u8,
}

impl Breaker {
    /// Water, for example.
    pub const NOBODY: Self = Self::plain(0);

    /// Something without enchantments.
    pub const fn plain(item: u16) -> Self {
        Self {
            item,
            silk_touch: false,
            fortune: 0,
        }
    }

    fn is(self, needs: Needs) -> bool {
        let shears = self.item == SHEARS;
        match needs {
            Needs::Nothing => true,
            Needs::Shears => shears,
            Needs::SilkTouch => self.silk_touch,
            Needs::NoSilkTouch => !self.silk_touch,
            Needs::Either => shears || self.silk_touch,
            Needs::Neither => !shears && !self.silk_touch,
        }
    }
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
        share == u16::MAX || self.below(65535) < share.into()
    }
}

/// How much of a block breaks in each tick. From 1 on, it breaks at once. 0 means never.
pub fn progress(state: u16, item: u16, efficiency: u8, under_water: bool, on_ground: bool) -> f32 {
    let block = Block::of(state);
    match block.hardness {
        NONE => return 0.0,
        0 => return f32::INFINITY,
        _ => {}
    }
    let mut speed = Item::of(item).tool().speed_on(block);
    if speed > 1.0 && efficiency > 0 {
        speed += f32::from(efficiency * efficiency + 1);
    }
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

/// Calls `give` with everything a block drops when it is broken in this way.
pub fn drops(state: u16, by: Breaker, random: &mut Random, give: impl FnMut(Stack)) {
    if is_right(state, by.item) {
        leftovers(state, by, random, give);
    }
}

/// The same, but it doesn't matter whether the item is the right one for the block.
pub(crate) fn leftovers(state: u16, by: Breaker, random: &mut Random, mut give: impl FnMut(Stack)) {
    let fortune = by.fortune.min(3);
    let block = Block::of(state);
    let rows = match block.drops {
        Drops::NOTHING => return,
        Drops(item @ Drops::ONE..) => {
            return give(Stack::new((item & !Drops::ONE).into(), 1));
        }
        Drops(rows) => {
            let first = usize::from(rows >> Drops::COUNT);
            &DROPS[first..first + usize::from(rows & ((1 << Drops::COUNT) - 1))]
        }
    };
    let mut done = false;
    for row in rows {
        done &= row.otherwise;
        let is_so = |&When(stride, count, value): &When| {
            (state - block.first) / stride % u16::from(count) == value.into()
        };
        let applies = !done
            && CONDITIONS[usize::from(row.when)].iter().all(is_so)
            && by.is(row.needs)
            && random.happens(match row.luck {
                Luck::Chance(i) if fortune > 0 => LUCKY[i as usize][fortune as usize - 1],
                _ => row.chance,
            });
        if !applies {
            continue;
        }
        done = true;
        let tries = row.more + if row.luck == Luck::Tries { fortune } else { 0 };
        let more = match row.each {
            0 => random.below(u32::from(tries) + 1) as i32,
            each => (0..tries).map(|_| i32::from(random.happens(each))).sum(),
        };
        let mut count = i32::from(row.least) + more;
        match row.luck {
            Luck::Times if fortune > 0 => {
                let times = random.below(u32::from(fortune) + 2) as i32;
                count *= times.max(1);
            }
            Luck::More(more) if fortune > 0 => {
                count += random.below(u32::from(more * fortune) + 1) as i32;
            }
            _ => {}
        }
        let stack = Stack::new(row.item.into(), count.min(row.most.into()));
        if stack.count > 0 {
            give(stack);
        }
    }
}

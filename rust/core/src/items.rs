//! What items are good for.

use crate::{
    blocks::Block,
    generated::items::{KIND_OF, KINDS, TOOLS},
};

pub struct Item {
    /// The most that fit in one slot.
    pub most: u8,
    /// How much it can be used before it breaks, or 0 for things that don't wear out.
    pub durability: u16,
    /// Where it is worn, as a slot of the inventory. 0 for nowhere.
    pub slot: u8,
    pub tool: u8,
    /// How much more a hit with it hurts than one with the bare hand, in tenths.
    pub damage: u8,
    /// How many hits at full strength are possible in 10 seconds.
    pub pace: u8,
    /// How much it wears out with each hit.
    pub hit_wear: u8,
    /// How well it protects whoever wears it.
    pub armour: u8,
    /// How well it does so against hard hits.
    pub toughness: u8,
    /// How much less far a hit throws whoever wears it, in tenths.
    pub steadiness: u8,
    /// What else it can do in a fight, one bit each. See [`special`].
    pub special: u8,
    /// The number of the sound when someone puts it on.
    pub sound: u16,
    /// What stays in the crafting grid, such as the bucket after using the milk. 0 for nothing.
    pub leftover: u16,
    /// For how many ticks it keeps a furnace burning.
    pub fuel: u16,
    pub food: Option<Food>,
}

pub mod special {
    /// It also hits everyone beside the target.
    pub const SWEEPS: u8 = 1;
    /// It keeps blows from the front away while it is used.
    pub const BLOCKS: u8 = 1 << 1;
    /// It knocks shields down.
    pub const DISARMS: u8 = 1 << 2;
    /// Fire doesn't harm it.
    pub const FIREPROOF: u8 = 1 << 3;
}

pub struct Food {
    pub nutrition: u8,
    pub saturation: f32,
    /// Whether it can be eaten without hunger.
    pub always: bool,
    /// How long eating it takes.
    pub ticks: u8,
    /// What stays in the hand, such as a bowl. 0 for nothing.
    pub leftover: u16,
    pub effects: &'static [Given],
}

/// What a food does to whoever eats it.
pub struct Given {
    /// The number of the effect, [`ALL_EFFECTS`] or [`AWAY`].
    pub kind: u8,
    /// Starts at 1.
    pub level: u8,
    /// 0 if this ends the effect.
    pub ticks: u16,
    /// How likely it is.
    pub percent: u8,
}

pub const ALL_EFFECTS: u8 = u8::MAX;
/// Moves the player to some place nearby.
pub const AWAY: u8 = u8::MAX - 1;

pub struct Tool {
    pub speed: f32,
    /// How much it wears out with each block.
    pub wear: u8,
    /// The first rule that says something about a block is the one that counts.
    pub rules: &'static [Rule],
    /// What it does to blocks without breaking them.
    pub changes: &'static [Change],
}

/// A group of blocks, how fast the tool breaks them, and whether they drop something then.
pub struct Rule(pub u8, pub Option<f32>, pub Option<bool>);

/// The first state of a block, and what the tool turns it into.
pub struct Change(pub u16, pub u16, pub Way);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The new block keeps the properties of the old one.
    Alike,
    /// It needs air above, and does not work from below.
    Open,
    /// Hanging roots come out of the block.
    Roots,
}

impl Item {
    pub fn of(item: u16) -> &'static Self {
        let kind = KIND_OF.get(usize::from(item)).copied().unwrap_or(0);
        &KINDS[usize::from(kind)]
    }

    /// Whether it has something [`special`] about it.
    pub fn has(&self, special: u8) -> bool {
        self.special & special != 0
    }

    pub fn tool(&self) -> &'static Tool {
        &TOOLS[usize::from(self.tool)]
    }
}

impl Tool {
    fn rules_for(&self, block: &Block) -> impl Iterator<Item = &'static Rule> {
        let groups = block.groups;
        let applies = move |rule: &&Rule| groups >> rule.0 & 1 != 0;
        self.rules.iter().filter(applies)
    }

    pub fn speed_on(&self, block: &Block) -> f32 {
        let speed = self.rules_for(block).find_map(|rule| rule.1);
        speed.unwrap_or(self.speed)
    }

    /// Whether it is good enough for blocks that only drop something for the right tool.
    pub fn is_right_for(&self, block: &Block) -> bool {
        self.rules_for(block)
            .find_map(|rule| rule.2)
            .unwrap_or(false)
    }

    pub fn change_of(&self, block: &Block) -> Option<&'static Change> {
        self.changes.iter().find(|change| change.0 == block.first)
    }
}

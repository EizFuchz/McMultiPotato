//! What a player carries.

use crate::{
    bytes::{Put, Writer},
    generated::blocks::ITEMS,
};

/// Slots as the inventory window numbers them. The first ones are for crafting and always empty.
pub const SLOTS: usize = 46;
const ARMOUR: usize = 5;
const MAIN: usize = 9;
const HOTBAR: usize = 36;
const OTHER_HAND: usize = 45;

/// Some items of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stack {
    /// The kind, or 0 for none.
    pub item: u16,
    pub count: u8,
}

impl Stack {
    /// Nothing if there is no such item. Other clients would not survive hearing about it.
    pub fn new(item: i32, count: i32) -> Self {
        match u16::try_from(item) {
            Ok(item) if item != 0 && usize::from(item) < ITEMS.len() && count > 0 => Self {
                item,
                count: count.min(99) as u8,
            },
            _ => Self::default(),
        }
    }

    pub fn write(self, p: &mut Writer) {
        p.varint(self.count.into());
        if self.count > 0 {
            p.varint(self.item.into());
            p.put(&[0, 0]); // nothing special about it
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inventory {
    stacks: [Stack; SLOTS],
    /// The place in the hotbar.
    selected: u8,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            stacks: [Stack::default(); _],
            selected: 0,
        }
    }
}

/// A set of slots, one bit each.
pub type Slots = u64;

impl Inventory {
    pub fn selected(&self) -> u8 {
        self.selected
    }

    pub fn select(&mut self, place: i32) {
        self.selected = place.clamp(0, 8) as u8;
    }

    fn held_slot(&self) -> usize {
        HOTBAR + usize::from(self.selected)
    }

    /// What is in the main hand.
    pub fn held(&self) -> Stack {
        self.stacks[self.held_slot()]
    }

    pub fn in_other_hand(&self) -> Stack {
        self.stacks[OTHER_HAND]
    }

    pub fn stacks(&self) -> &[Stack; SLOTS] {
        &self.stacks
    }

    /// Puts something into a slot, if it is one that players can use.
    pub fn set(&mut self, slot: i32, stack: Stack) {
        if let Ok(slot @ ARMOUR..SLOTS) = usize::try_from(slot) {
            self.stacks[slot] = stack;
        }
    }

    /// The slots that are not empty.
    pub fn used(&self) -> Slots {
        let used = |(slot, stack): (usize, &Stack)| Slots::from(stack.count > 0) << slot;
        self.stacks.iter().enumerate().map(used).sum()
    }

    /// Swaps what is in the two hands, and returns the slots that changed.
    pub fn swap_hands(&mut self) -> Slots {
        let held = self.held_slot();
        self.stacks.swap(held, OTHER_HAND);
        1 << held | 1 << OTHER_HAND
    }

    /// Removes one of the held items, or all of them.
    pub fn drop_held(&mut self, all: bool) {
        let slot = self.held_slot();
        let held = &mut self.stacks[slot];
        held.count = if all { 0 } else { held.count.saturating_sub(1) };
        if held.count == 0 {
            *held = Stack::default();
        }
    }

    /// Selects an item in the hotbar, after putting it there if necessary. Returns the slot.
    pub fn pick(&mut self, item: i32) -> Slots {
        let stack = Stack::new(item, 1);
        let hotbar = &self.stacks[HOTBAR..OTHER_HAND];
        match hotbar.iter().position(|s| s.item == stack.item) {
            Some(place) => self.selected = place as u8,
            None => {
                let slot = self.held_slot();
                self.stacks[slot] = stack;
            }
        }
        1 << self.held_slot()
    }
}

/// The number of a slot in packets that are only about the player's own things.
pub fn own_number(slot: usize) -> i32 {
    match slot {
        HOTBAR..OTHER_HAND => (slot - HOTBAR) as i32,
        OTHER_HAND => 40,
        MAIN..HOTBAR => slot as i32,
        _ => 39 - (slot as i32 - ARMOUR as i32), // the feet come first there
    }
}

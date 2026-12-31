//! Food on campfires.
//!
//! Campfires with food are in RAM. What lies on them is also stored like the contents of chests, and
//! a list of their places helps to find them again.

use crate::{
    blocks::{Block, Blocks, Pos, Property, TRUE},
    bytes::{Put, Writer, nbt},
    containers::{ENTRY, contents, entry_for, position},
    edits::{Chunk, Edits, Failed, Flash},
    game::{Game, pack},
    generated::{
        ids::{
            block::{CAMPFIRE, SOUL_CAMPFIRE},
            item::*,
            packet::play::clientbound,
            registry::DATA_CAMPFIRE,
        },
        recipes::COOKED,
    },
    growing::is_near,
    inventory::Stack,
    world::World,
};

/// Campfires with food on them. A bigger board can have more.
pub const MAX_CAMPFIRES: usize = 16;
const SLOTS: usize = 4;
const COOKING_TICKS: u16 = 600;
/// This chunk remembers where they are. The one next to it is for burning furnaces.
const COOKING: Chunk = (i32::MAX - 3, 0);

/// What can lie on a campfire, and how the client knows it.
const FOOD: [(u16, &str); 9] = [
    (POTATO, "potato"),
    (BEEF, "beef"),
    (CHICKEN, "chicken"),
    (COD, "cod"),
    (MUTTON, "mutton"),
    (PORKCHOP, "porkchop"),
    (RABBIT, "rabbit"),
    (SALMON, "salmon"),
    (KELP, "kelp"),
];

struct Campfire {
    at: Pos,
    is_lit: bool,
    /// 0 for a free place.
    items: [u16; SLOTS],
    /// How long each one has been there.
    ticks: [u16; SLOTS],
}

pub struct Campfires([Option<Campfire>; MAX_CAMPFIRES]);

pub fn is_campfire(state: u16) -> bool {
    matches!(Block::of(state).default, CAMPFIRE | SOUL_CAMPFIRE)
}

fn is_lit(state: u16) -> bool {
    Block::of(state).get(state, Property::Lit) == Some(TRUE)
}

/// What an item turns into on a campfire.
pub fn cooked(item: u16) -> Option<u16> {
    const ON_CAMPFIRES: u8 = 8;
    let index = COOKED.binary_search_by_key(&item, |row| row.0).ok()?;
    let (_, result, ways, _) = COOKED[index];
    (ways & ON_CAMPFIRES != 0).then_some(result)
}

impl Campfire {
    fn numbers(&self) -> [u16; 2 * SLOTS] {
        let mut numbers = [0; 2 * SLOTS];
        numbers[..SLOTS].copy_from_slice(&self.items);
        numbers[SLOTS..].copy_from_slice(&self.ticks);
        numbers
    }

    fn show(&self, p: &mut Writer) {
        show(self.at, &self.items, p);
    }
}

/// Writes the packet that shows a client what lies on a campfire.
fn show(at: Pos, items: &[u16; SLOTS], p: &mut Writer) {
    let name_of = |item| FOOD.iter().find(|food| food.0 == item).map(|food| food.1);
    let named = || {
        (0..)
            .zip(items)
            .filter_map(|(i, &item)| Some((i, name_of(item)?)))
    };
    p.varint(clientbound::BLOCK_ENTITY_DATA);
    p.i64(pack(at));
    p.varint(DATA_CAMPFIRE);
    p.put(&[nbt::COMPOUND, nbt::LIST]);
    p.nbt_string(&["Items"]);
    p.u8(nbt::COMPOUND);
    p.i32(named().count() as i32);
    for (slot, name) in named() {
        p.u8(nbt::BYTE);
        p.nbt_string(&["Slot"]);
        p.u8(slot);
        p.u8(nbt::STRING);
        p.nbt_string(&["id"]);
        p.nbt_string(&["minecraft:", name]);
        p.u8(nbt::INT);
        p.nbt_string(&["count"]);
        p.i32(1);
        p.u8(nbt::END);
    }
    p.u8(nbt::END);
}

impl Default for Campfires {
    fn default() -> Self {
        Self::new()
    }
}

impl Campfires {
    pub const fn new() -> Self {
        Self([const { None }; _])
    }

    /// Finds the campfires again that had food on them when the power went out.
    pub fn restore<F: Flash>(&mut self, world: &mut World<F>) -> Result<(), Failed> {
        let mut entries = [0; MAX_CAMPFIRES * ENTRY];
        world.edits.load_numbers(COOKING, &mut entries)?;
        for (place, entry) in self.0.iter_mut().zip(entries.as_chunks::<ENTRY>().0) {
            let Some(at) = position(entry) else {
                continue;
            };
            let state = world.block(at);
            if is_campfire(state) {
                let mut numbers = [0; 2 * SLOTS];
                world.edits.load_numbers(contents(at), &mut numbers)?;
                let ([items, ticks], _) = numbers.as_chunks() else {
                    continue;
                };
                *place = Some(Campfire {
                    at,
                    is_lit: is_lit(state),
                    items: *items,
                    ticks: *ticks,
                });
            }
        }
        Ok(())
    }

    fn place_of(&self, at: Pos) -> Option<usize> {
        let is_it = |fire: &Option<Campfire>| fire.as_ref().is_some_and(|fire| fire.at == at);
        self.0.iter().position(is_it)
    }

    /// Writes the packet that shows a client what lies on a campfire, if there is something.
    pub fn show(&self, at: Pos) -> Option<impl FnOnce(&mut Writer)> {
        let fire = self.0[self.place_of(at)?].as_ref()?;
        Some(|p: &mut Writer| fire.show(p))
    }

    /// Notes that a block changed. Returns whether food has nothing to lie on any more.
    pub fn note(&mut self, at: Pos, state: u16) -> bool {
        let place = self.place_of(at);
        let Some(fire) = place.and_then(|place| self.0[place].as_mut()) else {
            return false;
        };
        fire.is_lit = is_lit(state);
        !is_campfire(state)
    }

    /// Stores what lies on the campfire at one of the places, and how far it is.
    pub fn save<F: Flash>(&self, edits: &mut Edits<F>, place: usize) -> Result<(), Failed> {
        match &self.0[place] {
            Some(fire) => edits.store_numbers(contents(fire.at), 0, &fire.numbers()),
            None => Ok(()),
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Puts food on a campfire. Returns whether there was space for it.
    pub(crate) fn put_on_campfire(&mut self, at: Pos, item: u16) -> Result<bool, Failed> {
        let is_lit = is_lit(self.world.block(at));
        let known = self.campfires.place_of(at);
        let free = || self.campfires.0.iter().position(Option::is_none);
        let Some(place) = known.or_else(free) else {
            return Ok(false);
        };
        let fire = self.campfires.0[place].get_or_insert(Campfire {
            at,
            is_lit,
            items: [0; SLOTS],
            ticks: [0; SLOTS],
        });
        let Some(slot) = fire.items.iter().position(|&item| item == 0) else {
            return Ok(false);
        };
        (fire.items[slot], fire.ticks[slot]) = (item, 0);
        self.news.publish(None, |p| fire.show(p));
        self.campfires.save(&mut self.world.edits, place)?;
        if known.is_none() {
            let entry = entry_for(at);
            (self.world.edits).store_numbers(COOKING, place * ENTRY, &entry)?;
        }
        Ok(true)
    }

    /// Lets one tick pass for all food on campfires.
    #[inline(never)]
    pub(crate) fn cook(&mut self) -> Result<(), Failed> {
        if self.campfires.0.iter().all(Option::is_none) {
            return Ok(());
        }
        let chunks = self.chunks_of_players();
        let mut result = Ok(());
        for place in 0..MAX_CAMPFIRES {
            let fire = self.campfires.0[place].as_mut();
            let is_near = |at: Pos| is_near(&chunks, (at.x >> 4, at.z >> 4));
            let Some(fire) = fire.filter(|fire| is_near(fire.at)) else {
                continue;
            };
            let at = fire.at;
            let mut done = [None; SLOTS];
            for (slot, done) in done.iter_mut().enumerate() {
                if fire.items[slot] == 0 {
                    continue;
                }
                let ticks = &mut fire.ticks[slot];
                if !fire.is_lit {
                    *ticks = ticks.saturating_sub(2);
                    continue;
                }
                *ticks += 1;
                if *ticks >= COOKING_TICKS {
                    *done = cooked(fire.items[slot]);
                    (fire.items[slot], fire.ticks[slot]) = (0, 0);
                }
            }
            if done == [None; SLOTS] {
                continue;
            }
            self.news.publish(None, |p| fire.show(p));
            for item in done.into_iter().flatten() {
                self.drop_from(at, Stack::new(item.into(), 1));
            }
            result = result.and(match self.campfires.0[place].as_ref() {
                Some(fire) if fire.items == [0; SLOTS] => self.forget_campfire(place),
                _ => self.campfires.save(&mut self.world.edits, place),
            });
        }
        result
    }

    fn forget_campfire(&mut self, place: usize) -> Result<(), Failed> {
        let Some(fire) = self.campfires.0[place].take() else {
            return Ok(());
        };
        let edits = &mut self.world.edits;
        // In this order, a power cut in between does no harm.
        edits.store_numbers(COOKING, place * ENTRY, &[0])?;
        edits.forget(contents(fire.at))
    }

    /// Lets the food fall down after a campfire was removed.
    pub(crate) fn clear_campfire(&mut self, at: Pos) -> Result<(), Failed> {
        let Some(place) = self.campfires.place_of(at) else {
            return Ok(());
        };
        let items = self.campfires.0[place]
            .as_ref()
            .map_or([0; SLOTS], |f| f.items);
        for item in items.into_iter().filter(|&item| item != 0) {
            self.drop_from(at, Stack::new(item.into(), 1));
        }
        self.forget_campfire(place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_knows_all_food() {
        let known = COOKED.iter().filter(|row| cooked(row.0).is_some());
        assert_eq!(known.clone().count(), FOOD.len());
        for row in known {
            assert!(FOOD.iter().any(|food| food.0 == row.0));
        }
    }
}

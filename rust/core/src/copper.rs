//! Copper that weathers, and lightning that cleans it.
//!
//! The rules and numbers are those of the original game. What gets older is what an axe undoes, so
//! that the list for axes says all about it.

use crate::{
    blocks::{Block, Blocks, Direction, Pos, Property},
    edits::{Failed, Flash},
    game::Game,
    generated::items::{AXE, WAX},
    items::Change,
};

/// The value of [`Property::Tall`] for the upper half of a door, and of [`Property::Chest`] for the
/// right one of a chest. The other half changes together with them.
const UPPER: u8 = 0;
const RIGHT: u8 = 2;

/// Whether this is the first state of copper without wax.
fn is_bare(first: u16) -> bool {
    WAX.iter().any(|wax| wax.0 == first)
}

/// What an axe does to copper without wax, if it isn't new.
fn scraped(state: u16) -> Option<&'static Change> {
    let first = Block::of(state).first;
    let change = AXE.iter().find(|change| change.0 == first);
    change.filter(|_| is_bare(first))
}

/// What time does to copper without wax, if it can still get older.
pub fn weathered(state: u16) -> Option<Change> {
    let first = Block::of(state).first;
    let undone = AXE
        .iter()
        .find(|change| change.1 == first && is_bare(change.0))?;
    Some(Change(first, undone.0, undone.2))
}

/// How old copper without wax is, from 0 to 3.
pub fn age(mut state: u16) -> Option<u8> {
    if !is_bare(Block::of(state).first) {
        return None;
    }
    let mut age = 0;
    while let Some(&Change(from, to, _)) = scraped(state) {
        state = state - from + to;
        age += 1;
    }
    Some(age)
}

/// How likely copper of some age changes now, with so much of the same age and older around it.
fn chance(age: u8, same: u32, older: u32) -> f32 {
    let share = (older + 1) as f32 / (older + same + 1) as f32;
    share * share * if age == 0 { 0.75 } else { 1.0 }
}

impl<F: Flash> Game<'_, F> {
    /// Lets copper get older if it is lucky, and nothing around it is younger.
    #[inline(never)]
    pub(crate) fn weather_copper(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        const NEAR: i32 = 4;
        /// In 1/100,000.
        const LUCK: u32 = 5689;
        if self.random.below(100_000) >= LUCK {
            return Ok(());
        }
        let block = Block::of(state);
        let is_other_half = block.get(state, Property::Tall) == Some(UPPER)
            || block.get(state, Property::Chest) == Some(RIGHT);
        let (Some(change), Some(own)) = (weathered(state), age(state)) else {
            return Ok(());
        };
        if is_other_half {
            return Ok(());
        }
        let (mut same, mut older) = (0, 0);
        for x in -NEAR..=NEAR {
            let left = NEAR - x.abs();
            for y in -left..=left {
                let left = left - y.abs();
                for z in -left..=left {
                    let beside = Pos {
                        x: at.x + x,
                        y: at.y + y,
                        z: at.z + z,
                    };
                    match age(self.world.block(beside)) {
                        _ if beside == at => {}
                        Some(age) if age < own => return Ok(()),
                        Some(age) if age == own => same += 1,
                        Some(_) => older += 1,
                        None => {}
                    }
                }
            }
        }
        if self.random.up_to(1.0) >= chance(own, same, older) {
            return Ok(());
        }
        self.turn_copper(at, &change)
    }

    fn turn_copper(&mut self, at: Pos, change: &Change) -> Result<(), Failed> {
        let changes = self.plan(|draft| draft.turn_into(at, change));
        self.apply(&changes)
    }

    /// Lets lightning clean the copper that it strikes, and some around it.
    #[inline(never)]
    pub(crate) fn clean_copper(&mut self, struck: Pos) -> Result<(), Failed> {
        const SPARKS: i32 = 3002;
        const ALL_SIDES: i32 = -1;
        const TRIES: u32 = 10;
        let at = struck.next(Direction::Down);
        let mut state = self.world.block(at);
        let first = Block::of(state).first;
        if !WAX.iter().any(|wax| wax.0 == first || wax.1 == first) {
            return Ok(());
        }
        while let Some(&Change(from, to, _)) = scraped(state) {
            state = state - from + to;
        }
        let clean = Block::of(state).first;
        if clean != first {
            self.turn_copper(at, &Change(first, clean, crate::items::Way::Alike))?;
        }
        for _ in 0..3 + self.random.below(3) {
            let mut from = at;
            for _ in 0..1 + self.random.below(8) {
                let mut beside = || {
                    let mut step = || self.random.below(3) as i32 - 1;
                    Pos {
                        x: from.x + step(),
                        y: from.y + step(),
                        z: from.z + step(),
                    }
                };
                let places: [Pos; TRIES as usize] = core::array::from_fn(|_| beside());
                let mut places = places.into_iter();
                let Some(next) = places.find(|&at| age(self.world.block(at)).is_some()) else {
                    break;
                };
                if let Some(change) = scraped(self.world.block(next)) {
                    self.turn_copper(next, change)?;
                }
                self.event(None, SPARKS, next, ALL_SIDES);
                from = next;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::{blocks::BLOCKS, ids::block::*};

    #[test]
    fn all_copper_gets_older() {
        let steps = [
            (COPPER_BLOCK, EXPOSED_COPPER),
            (EXPOSED_COPPER, WEATHERED_COPPER),
            (WEATHERED_COPPER, OXIDIZED_COPPER),
            (COPPER_DOOR, EXPOSED_COPPER_DOOR),
            (WEATHERED_LIGHTNING_ROD, OXIDIZED_LIGHTNING_ROD),
        ];
        for (young, old) in steps {
            let Change(from, to, _) = weathered(young).unwrap();
            assert_eq!(young - from + to, old);
            assert_eq!(age(old).unwrap(), age(young).unwrap() + 1);
        }
        for state in [
            OXIDIZED_COPPER,
            WAXED_COPPER_BLOCK,
            OAK_LOG,
            STONE,
            COPPER_ORE,
        ] {
            assert!(weathered(state).is_none(), "{state}");
        }
        assert_eq!(
            [OXIDIZED_COPPER, WAXED_COPPER_BLOCK].map(age),
            [Some(3), None]
        );
        // Fifteen kinds of things are made of copper that weathers.
        let ages = BLOCKS.iter().filter_map(|block| age(block.default));
        let mut counts = [0; 4];
        ages.for_each(|age| counts[usize::from(age)] += 1);
        assert_eq!(counts, [15; 4]);
    }

    #[test]
    fn copper_waits_for_the_rest() {
        assert_eq!(chance(0, 0, 0), 0.75);
        assert_eq!(chance(1, 0, 0), 1.0);
        assert_eq!(chance(1, 3, 0), 1.0 / 16.0);
        assert!((chance(1, 1, 1) - 4.0 / 9.0).abs() < 1e-6);
    }
}

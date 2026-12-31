//! Leaves that wither when nothing holds them any more.
//!
//! Leaves need a log at most 6 steps away, counted from leaf to leaf. In the original game, every
//! leaf knows how many steps it is, and tells its neighbours when that changes. The leaves of the
//! generated world don't know it here, because nothing about them is stored. So this looks up
//! everything around a log or leaf that is gone, and works out what the others still hold.
//!
//! Leaves without a hold are stored with a distance of 7, as in the original. When it is their turn
//! to [`grow`](crate::growing), they look around once more before they wither, so it does no harm
//! that all others have the same distance until then.

use crate::{
    blocks::{Block, Blocks, Direction, Draft, Pos, Property, flags},
    edits::{Failed, Flash},
    game::Game,
    terrain::Terrain,
    world::{World, chunks, pos_of},
};

/// How many steps away a log can be.
const STEPS: i32 = 6;
/// The value of [`Property::Steps`] for leaves without a hold. That is 7 steps.
const FAR: u8 = 6;
/// Leaves that hold don't have to know how far it is, only that it is less.
const NEAR: u8 = 0;
/// Changes that are at most this many steps apart are looked at together.
pub(crate) const TOGETHER: u32 = 2;
/// How many steps away a change can matter for the leaves.
const INSIDE: i32 = STEPS + TOGETHER as i32;
/// How many steps away something can matter for these.
const REACH: i32 = INSIDE + STEPS;
const SIDE: usize = 2 * REACH as usize + 1;
const _: () = assert!(SIDE <= 32, "a row has to fit into 32 bits");
/// The number of rows along X that are not too far away.
const ROWS: usize = (2 * REACH * REACH + 2 * REACH + 1) as usize;
/// The place of the middle row in each layer.
const MIDDLES: [i16; SIDE] = {
    let mut middles = [0; SIDE];
    let (mut layer, mut first) = (0, 0);
    while layer < SIDE {
        let away = (layer as i16 - REACH as i16).abs();
        let half = REACH as i16 - away;
        middles[layer] = first + half;
        first += 2 * half + 1;
        layer += 1;
    }
    middles
};
/// How much [`effort`](World::effort) it is to work out what holds, without looking it up.
const WORK: u32 = 100;
/// How many leaves change at once. If there are more, the rest follows in the next tick.
const AT_ONCE: usize = 64;

/// Whether something is a log or leaves, which hold other leaves.
pub(crate) fn holds_leaves(state: u16) -> bool {
    Block::of(state).has(flags::LOG) || is_leaf(state)
}

pub(crate) fn is_leaf(state: u16) -> bool {
    Block::of(state).knows(Property::Persistent)
}

/// Whether these are leaves that wither unless something holds them.
pub(crate) fn is_loose_leaf(state: u16) -> bool {
    let block = Block::of(state);
    // Players place leaves that stay forever.
    block.get(state, Property::Persistent) == Some(crate::blocks::FALSE)
        && block.get(state, Property::Steps) == Some(FAR)
}

/// Leaves of a tree that somebody grew.
pub(crate) fn held(leaves: u16) -> u16 {
    Block::of(leaves).with(leaves, Property::Steps, NEAR)
}

/// Some of the places at most [`REACH`] steps away from the middle, as one bit for each.
struct Places([u32; ROWS]);

impl Places {
    /// The number of a row, if it is not too far away.
    fn row(y: i32, z: i32) -> Option<usize> {
        let is_near = y.abs() + z.abs() <= REACH;
        is_near.then(|| (i32::from(MIDDLES[(y + REACH) as usize]) + z) as usize)
    }

    fn find([x, y, z]: [i32; 3]) -> Option<(usize, u32)> {
        let is_near = x.abs() + y.abs() + z.abs() <= REACH;
        is_near.then(|| Some((Self::row(y, z)?, 1 << (x + REACH))))?
    }

    fn has(&self, (row, bit): (usize, u32)) -> bool {
        self.0[row] & bit != 0
    }

    fn add(&mut self, (row, bit): (usize, u32)) {
        self.0[row] |= bit;
    }

    fn remove(&mut self, (row, bit): (usize, u32)) {
        self.0[row] &= !bit;
    }

    /// Adds everything that is one step away, but only `within` these places.
    fn grow(&mut self, within: &Self) {
        // The rows as they were, because they must not grow twice.
        let mut below = [0; SIDE + 2];
        for y in -REACH..=REACH {
            let mut layer = [0; SIDE + 2];
            let half = REACH - y.abs();
            let first = (i32::from(MIDDLES[(y + REACH) as usize]) - half) as usize;
            let start = (REACH - half + 1) as usize;
            let len = (2 * half + 1) as usize;
            let mut i = 0;
            while i < len {
                layer[start + i] = self.0[first + i];
                i += 1;
            }
            let mut i = 0;
            while i < len {
                let place = start + i;
                let z = i as i32 - half;
                let above = Self::row(y + 1, z).map_or(0, |row| self.0[row]);
                let old = layer[place];
                let beside = layer[place - 1] | layer[place + 1] | old << 1 | old >> 1;
                self.0[first + i] = old | (beside | below[place] | above) & within.0[first + i];
                i += 1;
            }
            below = layer;
        }
    }
}

fn offset(at: Pos, middle: Pos) -> [i32; 3] {
    [at.x - middle.x, at.y - middle.y, at.z - middle.z]
}

/// The leaves around a place.
struct Crowns {
    /// Leaves that don't hold, or that nothing is known about yet.
    loose: Places,
    held: Places,
}

impl Crowns {
    /// Looks up what is around a place, and finds out which leaves there have a hold. Returns
    /// whether there are stored leaves that could have to change although something holds them.
    #[inline(never)]
    fn look<F: Flash>(&mut self, middle: Pos, world: &mut World<F>) -> Result<bool, Failed> {
        // At first, only `loose` stands for something else than leaves, only `held` for a log, and
        // both together for leaves.
        let Self { loose, held } = self;
        let mut has_doubts = false;
        let mut note = |offset: [i32; 3], is_log: bool, is_leaf: bool| {
            let Some(place) = Places::find(offset) else {
                return false;
            };
            let is_new = !loose.has(place) && !held.has(place);
            if is_new {
                if !is_log {
                    loose.add(place);
                }
                if is_log || is_leaf {
                    held.add(place);
                }
            }
            is_new
        };
        let (corner, size) = around(middle, REACH);
        for chunk in chunks(corner, size) {
            let heights = corner.y..=corner.y + size[1] - 1;
            world.edits.for_each_at(chunk, heights, |position, state| {
                let offset = offset(pos_of(chunk, position), middle);
                let is_log = Block::of(state).has(flags::LOG);
                if note(offset, is_log, is_leaf(state)) && is_loose_leaf(state) {
                    has_doubts = true;
                }
            })?;
        }
        for_each_part(middle, REACH, &world.terrain, &mut |at, _, is_log| {
            note(offset(at, middle), is_log, !is_log);
        });
        world.columns = world.columns.wrapping_add(WORK);
        // From now on, `loose` stands for all leaves, and `held` for everything that holds others.
        for (loose, held) in loose.0.iter_mut().zip(&mut held.0) {
            let leaves = *loose & *held;
            *held &= !*loose;
            *loose = leaves;
        }
        for _ in 0..STEPS {
            held.grow(loose);
        }
        for (loose, held) in loose.0.iter_mut().zip(&held.0) {
            *loose &= !held;
        }
        Ok(has_doubts)
    }
}

/// The box around everything that is this many steps away.
fn around(middle: Pos, steps: i32) -> (Pos, [i32; 3]) {
    let corner = Pos {
        x: middle.x - steps,
        y: middle.y - steps,
        z: middle.z - steps,
    };
    (corner, [2 * steps + 1; 3])
}

/// Calls `found` with every log and leaf of the generated trees that may reach into a box: the
/// place, the state, and whether it is a log.
#[inline(never)] // it exists only once this way
fn for_each_part(
    middle: Pos,
    steps: i32,
    terrain: &Terrain,
    found: &mut dyn FnMut(Pos, u16, bool),
) {
    let (corner, size) = around(middle, steps);
    for tree in terrain.trees(corner.x, corner.z, size[0]) {
        let (log, leaves) = tree.blocks();
        let is_near = tree.ground < corner.y + size[1] && tree.top() >= corner.y;
        if !is_near || !is_leaf(leaves) {
            continue; // far above or below, or a cactus
        }
        for y in tree.ground + 1..=tree.top() {
            let radius = tree.leaves(y).map_or(0, |(radius, _)| radius);
            for x in -radius..=radius {
                for z in -radius..=radius {
                    if let Some(state) = tree.block(x, y, z) {
                        let at = Pos {
                            x: tree.x + x,
                            y,
                            z: tree.z + z,
                        };
                        found(at, state, state == log);
                    }
                }
            }
        }
    }
}

/// Leaves that have to be stored in another state.
struct Changed {
    /// How far they are from the middle, and the new state.
    leaves: [([i8; 3], u16); AT_ONCE],
    len: usize,
    is_full: bool,
}

impl Changed {
    fn add(&mut self, offset: [i32; 3], state: u16) {
        match self.leaves.get_mut(self.len) {
            Some(place) => {
                *place = (offset.map(|c| c as i8), state);
                self.len += 1;
            }
            None => self.is_full = true,
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Notes that a log or leaves are gone. Leaves around it may need another hold.
    pub(crate) fn miss_hold(&mut self, gone: Pos) {
        let mut sides = Direction::ALL.map(|side| gone.next(side)).into_iter();
        if sides.any(|at| is_leaf(self.world.block(at))) {
            self.later.note_leaves(gone);
        }
    }

    /// Lets the leaves of which it is the turn wither if nothing holds them. Otherwise, this finds
    /// out which leaves have lost their hold in the next place that is noted.
    pub(crate) fn settle_leaves(&mut self) -> Result<(), Failed> {
        if let Some(at) = self.later.withering.take() {
            return match self.check_leaves(at)? {
                true => Ok(()),
                false => self.wither(at),
            };
        }
        match self.later.next_leaves() {
            Some(gone) => self.check_leaves(gone).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Finds out which leaves around a place have a hold, and notes that in the world. Returns
    /// whether those in this place have one.
    #[inline(never)]
    fn check_leaves(&mut self, middle: Pos) -> Result<bool, Failed> {
        let mut changed = Changed {
            leaves: [([0; 3], 0); _],
            len: 0,
            is_full: false,
        };
        // This needs a lot of the stack, but not any more when something is stored.
        let holds = self.find_holds(middle, &mut changed)?;
        let changes = || {
            let leaves = changed.leaves[..changed.len].iter();
            leaves.map(|&([x, y, z], state)| {
                let at = Pos {
                    x: middle.x + i32::from(x),
                    y: middle.y + i32::from(y),
                    z: middle.z + i32::from(z),
                };
                (at, state)
            })
        };
        if changed.len > 0 {
            let (corner, size) = around(middle, INSIDE);
            self.world.store(chunks(corner, size), changes)?;
        }
        if changed.is_full {
            self.later.note_leaves(middle);
        }
        Ok(holds)
    }

    /// Finds out which leaves around a place have a hold, and which of them have to change
    /// because of that. Returns whether those in this place have one.
    #[inline(never)]
    fn find_holds(&mut self, middle: Pos, changed: &mut Changed) -> Result<bool, Failed> {
        let mut crowns = Crowns {
            loose: Places([0; _]),
            held: Places([0; _]),
        };
        let has_doubts = crowns.look(middle, &mut self.world)?;
        let place = Places::find([0; 3]);
        let holds = place.is_none_or(|place| !crowns.loose.has(place));
        self.compare_holds(middle, &mut crowns, has_doubts, changed)?;
        Ok(holds)
    }

    /// Finds out for which leaves something else is stored than whether they have a hold.
    #[inline(never)]
    fn compare_holds(
        &mut self,
        middle: Pos,
        crowns: &mut Crowns,
        has_doubts: bool,
        changed: &mut Changed,
    ) -> Result<(), Failed> {
        let Crowns { loose, held } = crowns;
        // Something further away could hold those that are not inside.
        for y in -REACH..=REACH {
            for z in -(REACH - y.abs())..=REACH - y.abs() {
                let Some(row) = Places::row(y, z) else {
                    continue;
                };
                let half = INSIDE - y.abs() - z.abs();
                let inside = match half {
                    0.. => ((2 << (2 * half)) - 1) << (REACH - half),
                    _ => 0,
                };
                loose.0[row] &= inside;
                held.0[row] &= inside;
            }
        }
        if !has_doubts && loose.0.iter().all(|&row| row == 0) {
            return Ok(());
        }
        let (corner, size) = around(middle, INSIDE);
        for chunk in chunks(corner, size) {
            let heights = corner.y..=corner.y + size[1] - 1;
            self.world
                .edits
                .for_each_at(chunk, heights, |position, state| {
                    let offset = offset(pos_of(chunk, position), middle);
                    let Some(place) = Places::find(offset) else {
                        return;
                    };
                    // Only the first one for each place counts.
                    let (is_loose, holds) = (loose.has(place), held.has(place));
                    loose.remove(place);
                    held.remove(place);
                    let block = Block::of(state);
                    let stays =
                        block.get(state, Property::Persistent) != Some(crate::blocks::FALSE);
                    if stays {
                    } else if is_loose && !is_loose_leaf(state) {
                        changed.add(offset, block.with(state, Property::Steps, FAR));
                    } else if holds && is_loose_leaf(state) {
                        changed.add(offset, self::held(state));
                    }
                })?;
        }
        // What is left has never been changed.
        if loose.0.iter().any(|&row| row != 0) {
            let terrain = &self.world.terrain;
            let mut last = None;
            for_each_part(middle, INSIDE, terrain, &mut |at, state, _| {
                let Some(place) = Places::find(offset(at, middle)) else {
                    return;
                };
                if !loose.has(place) {
                    return;
                }
                loose.remove(place);
                // On a slope, there can be ground instead.
                let is_known = last.is_some_and(|(x, z, _)| (x, z) == (at.x, at.z));
                if !is_known {
                    let ground = terrain.column(at.x, at.z).ground;
                    last = Some((at.x, at.z, i32::from(ground)));
                }
                if last.is_some_and(|(_, _, ground)| at.y > ground) {
                    changed.add(offset(at, middle), state);
                }
            });
        }
        Ok(())
    }

    /// Gives leaves without a hold their turn. How it ends, [`Game::settle_leaves`] finds out, one
    /// after the other.
    pub(crate) fn loosen_leaf(&mut self, at: Pos) {
        /// How many of 1,000 leaves would have their turn in the original game until they have one
        /// here.
        const SHARE: u32 = 632;
        if self.random.below(1000) < SHARE {
            self.later.withering = Some(at);
        }
    }

    #[inline(never)]
    fn wither(&mut self, at: Pos) -> Result<(), Failed> {
        let state = self.world.block(at);
        self.drop_block(at, state, 0);
        let mut draft = Draft::new(&mut self.world);
        draft.remove(at);
        let changes = draft.finish();
        self.drop_all(&changes, Some(at), 0);
        // Nothing can miss these.
        let noted = self.later.count_leaves();
        let result = self.apply(&changes);
        self.later.keep_leaves(noted);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(offset: [i32; 3]) -> i32 {
        offset.map(i32::abs).iter().sum()
    }

    #[test]
    fn all_places_nearby_have_a_bit_of_their_own() {
        let mut places = Places([0; _]);
        let all = -REACH..=REACH;
        let mut count = 0;
        for y in all.clone() {
            for z in all.clone() {
                for x in all.clone() {
                    let place = Places::find([x, y, z]);
                    assert_eq!(place.is_some(), steps([x, y, z]) <= REACH);
                    if let Some(place) = place {
                        assert!(!places.has(place));
                        places.add(place);
                        count += 1;
                    }
                }
            }
        }
        assert_eq!(
            places.0.iter().map(|row| row.count_ones()).sum::<u32>(),
            count
        );
        assert!(places.0.iter().all(|&row| row != 0));
    }

    #[test]
    fn everything_grows_one_step_at_a_time() {
        let mut all = Places([0; _]);
        let mut grown = Places([0; _]);
        for y in -REACH..=REACH {
            for z in -REACH..=REACH {
                for x in -REACH..=REACH {
                    if let Some(place) = Places::find([x, y, z]) {
                        all.add(place);
                    }
                }
            }
        }
        let start = [1, -2, 3];
        grown.add(Places::find(start).unwrap());
        for far in 1..=STEPS {
            grown.grow(&all);
            for y in -REACH..=REACH {
                for z in -REACH..=REACH {
                    for x in -REACH..=REACH {
                        if let Some(place) = Places::find([x, y, z]) {
                            let away = [x - start[0], y - start[1], z - start[2]];
                            assert_eq!(grown.has(place), steps(away) <= far, "{x} {y} {z}");
                        }
                    }
                }
            }
        }
    }
}

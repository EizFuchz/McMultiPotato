//! Blocks that change on their own after a moment.

use crate::{
    blocks::{Block, Blocks, Direction, Draft, Need, Pos, Rule},
    edits::{Chunk, Failed, Flash},
    falling,
    game::Game,
    leaves::TOGETHER,
    scaffolds::{BOXES, box_of, is_scaffolding, middle_of},
    terrain::MIN_Y,
    trees::Tree,
    world::pos_of,
};

/// How many can wait. A bigger board can have more.
const MAX_WAITING: usize = 32;
const MAX_UNSETTLED: usize = 32;
const MAX_LEAVES: usize = 16;
const MAX_CHUNKS: usize = 16;
const MAX_SIGNALS: usize = 16;

/// Different places, in the order in which they were added.
pub(crate) struct Places<const MOST: usize = MAX_UNSETTLED> {
    places: [Pos; MOST],
    len: usize,
}

impl<const MOST: usize> Places<MOST> {
    pub(crate) const fn new() -> Self {
        Self {
            places: [Pos { x: 0, y: 0, z: 0 }; _],
            len: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns whether there was space for it.
    pub(crate) fn add(&mut self, at: Pos) -> bool {
        if self.places[..self.len].contains(&at) {
            return true;
        }
        let Some(place) = self.places.get_mut(self.len) else {
            return false;
        };
        *place = at;
        self.len += 1;
        true
    }

    /// Takes the one that has waited longest.
    pub fn next(&mut self) -> Option<Pos> {
        let first = *self.places[..self.len].first()?;
        self.places.copy_within(1..self.len, 0);
        self.len -= 1;
        Some(first)
    }
}

pub struct Later {
    /// Where something is due, and in which tick.
    waiting: [Option<(Pos, u32)>; MAX_WAITING],
    /// Places where the blocks around still have to adapt to a change.
    pub(crate) unsettled: Places,
    /// The same for scaffolding.
    pub(crate) scaffolding: Places,
    /// Where a [signal](crate::signals) could have changed, and blocks that may get another one.
    pub(crate) signals: Places<MAX_SIGNALS>,
    /// Places where leaves could have lost their hold.
    leaves: Places<MAX_LEAVES>,
    /// A tree that is only built in part.
    pub(crate) tree: Option<Tree>,
    /// Leaves that wither unless something holds them.
    pub(crate) withering: Option<Pos>,
    /// Chunks with more of these places, and how far they are looked through: first the boxes with
    /// scaffolding, then the positions of other blocks that could have lost their support.
    chunks: [Option<(Chunk, u32)>; MAX_CHUNKS],
}

impl Default for Later {
    fn default() -> Self {
        Self::new()
    }
}

impl Later {
    pub const fn new() -> Self {
        Self {
            waiting: [None; _],
            unsettled: Places::new(),
            scaffolding: Places::new(),
            signals: Places::new(),
            leaves: Places::new(),
            tree: None,
            withering: None,
            chunks: [None; _],
        }
    }

    pub fn is_waiting(&self, at: Pos) -> bool {
        self.waiting.iter().flatten().any(|waiting| waiting.0 == at)
    }

    /// Returns whether there was space for it.
    pub fn wait(&mut self, at: Pos, until: u32) -> bool {
        let free = self.waiting.iter_mut().find(|waiting| waiting.is_none());
        free.map(|free| *free = Some((at, until))).is_some()
    }

    /// Returns a place where something is due, and forgets it.
    pub fn due(&mut self, ticks: u32) -> Option<Pos> {
        let is_due = |due: u32| ticks.wrapping_sub(due) as i32 >= 0;
        let mut waiting = self.waiting.iter_mut();
        let found = waiting.find(|waiting| waiting.is_some_and(|(_, due)| is_due(due)))?;
        found.take().map(|(at, _)| at)
    }

    /// Notes a place where the blocks around have to adapt.
    pub fn look_at(&mut self, at: Pos) {
        if !self.unsettled.add(at) {
            self.look_around(at);
        }
    }

    /// Notes a place where the scaffolding around has to adapt.
    pub fn note_scaffolding(&mut self, at: Pos) {
        if !self.scaffolding.add(at) {
            self.look_around(at);
        }
    }

    /// Notes a place where a log or leaves are gone. If there are too many, the leaves around stay
    /// until something changes next to them.
    pub fn note_leaves(&mut self, at: Pos) {
        let is_near = |other: &Pos| {
            let away = [(at.x, other.x), (at.y, other.y), (at.z, other.z)];
            away.iter().map(|(a, b)| a.abs_diff(*b)).sum::<u32>() <= TOGETHER
        };
        if !self.leaves.places[..self.leaves.len].iter().any(is_near) {
            self.leaves.add(at);
        }
    }

    pub fn next_leaves(&mut self) -> Option<Pos> {
        self.leaves.next()
    }

    pub fn count_leaves(&self) -> usize {
        self.leaves.len
    }

    /// Forgets all but the first few of these places.
    pub fn keep_leaves(&mut self, count: usize) {
        self.leaves.len = self.leaves.len.min(count);
    }

    /// The neighbours of a place can be in another chunk.
    fn look_around(&mut self, at: Pos) {
        let sides = Direction::ALL.map(|side| at.next(side));
        for at in [at].into_iter().chain(sides) {
            self.look_through((at.x >> 4, at.z >> 4));
        }
    }

    /// Notes a chunk that has to be looked through from the start. If there are too many, the
    /// blocks in it stay until something changes next to them.
    pub fn look_through(&mut self, chunk: Chunk) {
        let is_same = |noted: &Option<(Chunk, u32)>| noted.is_some_and(|noted| noted.0 == chunk);
        let known = self.chunks.iter().position(is_same);
        let place = known.or_else(|| self.chunks.iter().position(Option::is_none));
        if let Some(place) = place {
            self.chunks[place] = Some((chunk, 0));
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Looks for more places in the chunks that are noted, if there are no others left.
    #[inline(never)]
    pub(crate) fn look_for_more(&mut self, effort: u32) -> Result<(), Failed> {
        const AT_ONCE: usize = MAX_UNSETTLED / 2;
        if !self.later.unsettled.is_empty() || !self.later.scaffolding.is_empty() {
            return Ok(());
        }
        let mut chunks = self.later.chunks.iter();
        let Some(place) = chunks.position(Option::is_some) else {
            return Ok(());
        };
        let Some((chunk, from)) = self.later.chunks[place].take() else {
            return Ok(());
        };
        if from < BOXES {
            let mut boxes = [0u32; BOXES.div_ceil(32) as usize];
            self.world.edits.for_each(chunk, |position, state| {
                if is_scaffolding(state) {
                    let number = box_of(position);
                    boxes[number as usize / 32] |= 1 << (number % 32);
                }
            })?;
            let has_pieces = |number: &u32| boxes[*number as usize / 32] >> (number % 32) & 1 != 0;
            let mut boxes = (from..BOXES).filter(has_pieces);
            for number in boxes.by_ref().take(AT_ONCE) {
                self.later.note_scaffolding(middle_of(chunk, number));
            }
            self.later.chunks[place] = Some((chunk, boxes.next().unwrap_or(BOXES)));
            return Ok(());
        }
        let from = from - BOXES;
        // The lowest ones that come next.
        const NONE: u32 = u32::MAX;
        let mut found = [NONE; AT_ONCE];
        let higher = (from >> 8) as i32 + MIN_Y..=i32::MAX;
        self.world
            .edits
            .for_each_at(chunk, higher, |position, state| {
                let last = found[AT_ONCE - 1];
                if position < from || position >= last || !can_lose_support(state) {
                    return;
                }
                if let Err(i) = found.binary_search(&position) {
                    found.copy_within(i..AT_ONCE - 1, i + 1);
                    found[i] = position;
                }
            })?;
        let begin = self.world.effort();
        for position in found.into_iter().take_while(|&position| position != NONE) {
            let at = pos_of(chunk, position);
            let has_time = self.world.effort().wrapping_sub(begin) < effort;
            if !has_time || self.has_to_fall(at) && !self.falling.add(at) {
                self.later.chunks[place] = Some((chunk, BOXES + position));
                return Ok(());
            }
            let state = self.world.block(at);
            if can_lose_support(state)
                && let Some(at) = Draft::new(&mut self.world).unsettled(at)
            {
                self.later.look_at(at);
            }
        }
        if found[AT_ONCE - 1] != NONE {
            self.later.chunks[place] = Some((chunk, BOXES + found[AT_ONCE - 1] + 1));
        }
        Ok(())
    }
}

fn can_lose_support(state: u16) -> bool {
    let block = Block::of(state);
    block.need != Need::Nothing
        || matches!(block.rule, Rule::Chorus | Rule::Vine)
        || falling::is_loose(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(x: i32) -> Pos {
        Pos { x, y: 0, z: 1 }
    }

    #[test]
    fn places_come_back_when_they_are_due() {
        let mut later = Later::new();
        assert!(later.wait(at(1), 5) && later.wait(at(2), u32::MAX));
        assert!(later.is_waiting(at(1)) && !later.is_waiting(at(3)));
        assert_eq!(later.due(u32::MAX - 1), None);
        assert_eq!(
            later.due(3),
            Some(at(2)),
            "the counter starts again after the end"
        );
        assert_eq!(later.due(3), None);
        assert_eq!(later.due(5), Some(at(1)));
        for x in [1, 2, 1, 3] {
            later.look_at(at(x));
        }
        assert_eq!(
            [(); 4].map(|()| later.unsettled.next()),
            [Some(at(1)), Some(at(2)), Some(at(3)), None]
        );
    }

    #[test]
    fn chunks_are_noted_when_there_is_no_space_for_places() {
        let mut later = Later::new();
        (0..MAX_UNSETTLED as i32).for_each(|x| later.look_at(at(x)));
        assert_eq!(later.chunks, [None; _]);
        later.look_at(at(5));
        assert_eq!(later.chunks, [None; _], "it is known");
        later.look_at(at(-1));
        let chunks = later.chunks.iter().flatten().map(|noted| noted.0);
        assert!(chunks.eq([(-1, 0), (0, 0)]), "with the one next to it");
    }
}

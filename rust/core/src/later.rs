//! Blocks that change on their own after a moment.

use crate::blocks::Pos;

/// How many can wait. A bigger board can have more.
const MAX_WAITING: usize = 32;
const MAX_UNSETTLED: usize = 64;

pub struct Later {
    /// Where something is due, and in which tick.
    waiting: [Option<(Pos, u32)>; MAX_WAITING],
    /// Places where the blocks around still have to adapt to a change.
    unsettled: [Pos; MAX_UNSETTLED],
    len: usize,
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
            unsettled: [Pos { x: 0, y: 0, z: 0 }; _],
            len: 0,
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

    /// Notes a place that has to be looked at again. If there are too many, it stays as it is.
    pub fn look_at(&mut self, at: Pos) {
        if self.len < MAX_UNSETTLED && !self.unsettled[..self.len].contains(&at) {
            self.unsettled[self.len] = at;
            self.len += 1;
        }
    }

    /// Returns the place that has waited longest.
    pub fn next_unsettled(&mut self) -> Option<Pos> {
        let first = *self.unsettled[..self.len].first()?;
        self.unsettled.copy_within(1..self.len, 0);
        self.len -= 1;
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_come_back_when_they_are_due() {
        let at = |x| Pos { x, y: 0, z: 0 };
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
            [(); 4].map(|()| later.next_unsettled()),
            [Some(at(1)), Some(at(2)), Some(at(3)), None]
        );
    }
}

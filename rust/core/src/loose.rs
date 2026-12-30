//! Items that lie on the ground.
//!
//! The client moves them on its own. The server does the same in a simpler way, and tells the
//! client the place where they come to rest.

use crate::{
    blocks::{Block, Blocks, Pos, flags},
    body::pos,
    flowing::current,
    inventory::Stack,
};

/// When there are more, the oldest ones disappear.
pub const MAX_LOOSE: usize = 64;
/// Items disappear after 5 minutes.
const LIFETIME: u16 = 6000;
/// As long as an item moves, the clients get its place after this many ticks.
const CORRECTED: u16 = 20;
const HEIGHT: f64 = 0.25;

#[derive(Clone, Copy, Debug)]
pub struct Loose {
    /// The number of the entity.
    pub id: i32,
    /// Counts up with each change the clients have to know about.
    pub revision: u8,
    pub stack: Stack,
    pub at: [f64; 3],
    /// Blocks per tick.
    pub speed: [f32; 3],
    /// In ticks.
    age: u16,
    /// Ticks until someone can take it.
    delay: u8,
    resting: bool,
}

impl Loose {
    pub fn new(id: i32, stack: Stack, at: [f64; 3], speed: [f32; 3], delay: u8) -> Self {
        Self {
            id,
            revision: 0,
            stack,
            at,
            speed,
            age: 0,
            delay,
            resting: false,
        }
    }

    pub fn can_be_taken(&self) -> bool {
        self.delay == 0
    }

    /// Whether a player who stands somewhere reaches it.
    pub fn is_near(&self, player: &[f64; 3]) -> bool {
        const HALF: f64 = HEIGHT / 2.0;
        let beside = |i: usize| (self.at[i] - player[i]).abs() < 1.3 + HALF;
        let height = self.at[1] - player[1];
        beside(0) && beside(2) && height > -0.5 - 2.0 * HALF && height < 1.8 + 0.5
    }

    /// Moves it for one tick. Returns whether it came to rest.
    fn go(&mut self, world: &mut impl Blocks) -> bool {
        const GRAVITY: f32 = 0.04;
        const DRAG: f32 = 0.98;
        const FRICTION: f32 = 0.6 * DRAG;
        let start = self.at;
        let mut depth = 0.0;
        let current = current(world, pos(self.at));
        if let Some(current) = &current {
            depth = (f64::from(pos(self.at).y) - self.at[1]) as f32 + current.height;
        }
        match current {
            Some(current) if depth > 0.0 => {
                let (most, slower): (f32, f32) = if current.is_lava {
                    (0.007 / 3.0, 0.95)
                } else {
                    (0.014, 0.99)
                };
                // The original pulls before and after everything has moved.
                for _ in 0..self.age.min(2) {
                    const LEAST: f32 = 0.0045;
                    let is_slow = self.speed[0].abs() < 0.003 && self.speed[2].abs() < 0.003;
                    let pull = if is_slow { most.max(LEAST) } else { most };
                    let speed = self.speed.iter_mut().zip(current.pull);
                    speed.for_each(|(speed, way)| *speed += way * pull);
                }
                if depth > 0.1 {
                    self.speed[0] *= slower;
                    self.speed[2] *= slower;
                    if self.speed[1] < 0.06 {
                        self.speed[1] += 0.0005;
                    }
                } else {
                    self.speed[1] -= GRAVITY;
                }
            }
            _ => self.speed[1] -= GRAVITY,
        }

        let mut is_solid = |at: [f64; 3]| Block::of(world.block(pos(at))).has(flags::SOLID);
        for i in [0, 2] {
            let mut next = self.at;
            next[i] += f64::from(self.speed[i]);
            if self.speed[i] != 0.0 && is_solid([next[0], next[1] + 0.1, next[2]]) {
                self.speed[i] = 0.0;
            } else {
                self.at = next;
            }
        }
        let next = self.at[1] + f64::from(self.speed[1]);
        let mut landed = false;
        if self.speed[1] <= 0.0 {
            // All the blocks on the way down, in case it is fast.
            let (from, to) = (pos(self.at).y, pos([0.0, next, 0.0]).y);
            let floor = (to..=from).rev().find(|&y| {
                let top = f64::from(y) + 1.0;
                top <= self.at[1] + 0.001 && is_solid([self.at[0], f64::from(y), self.at[2]])
            });
            if let Some(y) = floor
                && next <= f64::from(y) + 1.0
            {
                self.at[1] = f64::from(y) + 1.0;
                self.speed[1] = 0.0;
                landed = true;
            }
        } else if is_solid([self.at[0], next + HEIGHT, self.at[2]]) {
            self.speed[1] = 0.0;
            landed = true; // there is a block above it in the water
        }
        if !landed {
            self.at[1] = next;
        }
        let slower = if landed { FRICTION } else { DRAG };
        self.speed = self.speed.map(|speed| speed * slower);
        // In the water it goes up and down a little for ever, but nobody has to know that.
        let floats = depth > 0.0 && depth < 0.2 && self.speed[1].abs() < 0.05;
        let is_still =
            |i: usize| (self.at[i] - start[i]).abs() < 0.001 && self.speed[i].abs() < 0.01;
        (landed || floats) && is_still(0) && is_still(2)
    }
}

/// All the items on the ground.
pub struct Pile {
    items: [Option<Loose>; MAX_LOOSE],
}

impl Default for Pile {
    fn default() -> Self {
        Self::new()
    }
}

impl Pile {
    pub const fn new() -> Self {
        Self {
            items: [None; MAX_LOOSE],
        }
    }

    pub fn items(&self) -> &[Option<Loose>; MAX_LOOSE] {
        &self.items
    }

    pub fn add(&mut self, item: Loose) {
        if item.stack.is_empty() {
            return;
        }
        let age = |item: &Option<Loose>| item.map_or(u16::MAX, |item| item.age);
        let place = self.items.iter_mut().max_by_key(|item| age(item));
        *place.expect("there are some places") = Some(item);
    }

    /// Lets one tick pass.
    pub fn tick(&mut self, world: &mut impl Blocks) {
        for i in 0..MAX_LOOSE {
            let Some(item) = &mut self.items[i] else {
                continue;
            };
            item.age += 1;
            item.delay = item.delay.saturating_sub(1);
            if item.age >= LIFETIME || item.at[1] < f64::from(crate::terrain::MIN_Y - 64) {
                self.items[i] = None;
                continue;
            }
            if item.resting {
                continue;
            }
            if item.go(world) {
                item.resting = true;
                item.speed = [0.0; 3];
                item.revision = item.revision.wrapping_add(1);
                self.join(i);
            } else if item.age.is_multiple_of(CORRECTED) {
                item.revision = item.revision.wrapping_add(1);
            }
        }
    }

    /// Joins an item that came to rest with others of its kind beside it.
    fn join(&mut self, new: usize) {
        let Some(item) = self.items[new] else {
            return;
        };
        let others = self.items.iter_mut().enumerate();
        let other = others.filter(|&(i, _)| i != new).find_map(|(_, other)| {
            let other = other.as_mut()?;
            let near = |i: usize| (other.at[i] - item.at[i]).abs() < 0.75;
            let mut both = other.stack;
            both.count = both.count.checked_add(item.stack.count)?;
            let fits = both.count <= crate::items::Item::of(both.item).most;
            let same = other.stack.of(1) == item.stack.of(1);
            (other.resting && same && fits && (0..3).all(near)).then_some((other, both))
        });
        if let Some((other, both)) = other {
            other.stack = both;
            other.age = other.age.min(item.age);
            other.revision = other.revision.wrapping_add(1);
            self.items[new] = None;
        }
    }

    /// Lets items move again whose surroundings have changed.
    pub fn wake(&mut self, changed: Pos) {
        for item in self.items.iter_mut().flatten() {
            let at = pos(item.at);
            let beside = |a: i32, b: i32| (a - b).abs() <= 1;
            if beside(at.x, changed.x) && beside(at.y, changed.y) && beside(at.z, changed.z) {
                item.resting = false;
            }
        }
    }

    /// Calls `take` with every item that a player reaches. It returns what is left of the item.
    pub fn collect(&mut self, player: &[f64; 3], mut take: impl FnMut(&Loose) -> Stack) {
        for place in &mut self.items {
            if let Some(item) = place
                && item.can_be_taken()
                && item.is_near(player)
            {
                let left = take(item);
                if left.is_empty() {
                    *place = None;
                } else if left != item.stack {
                    item.stack = left;
                    item.revision = item.revision.wrapping_add(1);
                }
            }
        }
    }
}

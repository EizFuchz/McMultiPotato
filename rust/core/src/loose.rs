//! Items that lie on the ground.
//!
//! The client moves them on its own. The server does the same in a simpler way, and tells the
//! client the place where they come to rest.

use crate::{
    blocks::{Block, Blocks, Pos, flags},
    flowing::{current, is_fluid},
    generated::ids::block::{CACTUS, FIRE, SOUL_FIRE},
    inventory::Stack,
    items::{Item, special::FIREPROOF},
    math::floor,
    walking::{Size, Spot},
};

/// When there are more, the oldest ones disappear.
pub const MAX_LOOSE: usize = 64;
/// Items disappear after 5 minutes.
const LIFETIME: u16 = 6000;
/// As long as an item moves, the clients get its place after this many ticks.
const CORRECTED: u16 = 20;
const HEIGHT: f32 = 0.25;

#[derive(Clone, Copy, Debug)]
pub struct Loose {
    /// The number of the entity.
    pub id: i32,
    /// Counts up with each change the clients have to know about.
    pub revision: u8,
    pub stack: Stack,
    pub spot: Spot,
    /// Blocks per tick.
    pub speed: [f32; 3],
    /// In ticks.
    age: u16,
    /// Ticks until someone can take it.
    delay: u8,
    resting: bool,
}

/// What becomes of something on the ground in a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    Moves,
    /// Nothing happens until something around it changes.
    Rests,
    Breaks,
    /// It breaks in lava, which makes a sound.
    Burns,
}

/// What a small thing ran into when it moved.
pub(crate) struct Slide {
    /// It lies on the ground, or there is a block above it.
    pub landed: bool,
    pub bumped: bool,
    pub touches_cactus: bool,
}

/// Moves a small thing for one tick, until something is in the way.
pub(crate) fn slide(world: &mut impl Blocks, spot: &mut Spot, speed: &mut [f32; 3]) -> Slide {
    let (mut landed, mut bumped, mut touches_cactus) = (false, false, false);
    // Whether something is in the way at some distance.
    let mut is_solid = |spot: &Spot, way: [f32; 3]| {
        let mut place = *spot;
        for (part, way) in place.part.iter_mut().zip(way) {
            *part += way;
        }
        place.settle();
        let block = Block::of(world.block(place.cell));
        touches_cactus |= block.default == CACTUS;
        block.has(flags::SOLID)
    };
    for i in [0, 2] {
        let mut way = [0.0, 0.1, 0.0];
        way[i] = speed[i];
        if speed[i] == 0.0 {
            continue;
        }
        if is_solid(spot, way) {
            speed[i] = 0.0;
            bumped = true;
        } else {
            spot.part[i] += speed[i];
            spot.settle();
        }
    }
    let height = spot.part[1];
    let next = height + speed[1];
    if speed[1] <= 0.0 {
        // All the blocks on the way down, in case it is fast.
        let ground = (floor(next)..=0).rev().map(|y| y as f32).find(|&y| {
            let middle = y + 0.5 - height;
            y + 1.0 <= height + 0.001 && is_solid(spot, [0.0, middle, 0.0])
        });
        if let Some(y) = ground
            && next <= y + 1.0
        {
            spot.part[1] = y + 1.0;
            speed[1] = 0.0;
            landed = true;
        }
    } else if is_solid(spot, [0.0, speed[1] + HEIGHT, 0.0]) {
        speed[1] = 0.0;
        landed = true; // there is a block above it in the water
    }
    if !landed {
        spot.part[1] = next;
    }
    spot.settle();
    Slide {
        landed,
        bumped,
        touches_cactus,
    }
}

impl Loose {
    pub(crate) const SIZE: Size = Size {
        half: HEIGHT / 2.0,
        height: HEIGHT,
    };

    pub fn new(id: i32, stack: Stack, at: [f64; 3], speed: [f32; 3], delay: u8) -> Self {
        Self {
            id,
            revision: 0,
            stack,
            spot: Spot::new(at),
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
    pub fn is_near(&self, player: &Spot) -> bool {
        const HALF: f32 = HEIGHT / 2.0;
        // Most are further away, and whole numbers are faster.
        if self.spot.cell.x.abs_diff(player.cell.x) > 2 {
            return false;
        }
        let [x, y, z] = player.to(&self.spot);
        let is_beside = x.abs().max(z.abs()) < 1.3 + HALF;
        is_beside && y > -0.5 - 2.0 * HALF && y < 1.8 + 0.5
    }

    /// Moves it for one tick.
    fn go(&mut self, world: &mut impl Blocks) -> Fate {
        const GRAVITY: f32 = 0.04;
        const DRAG: f32 = 0.98;
        const FRICTION: f32 = 0.6 * DRAG;
        let start = self.spot;
        let state = world.block(self.spot.cell);
        let is_fireproof = Item::of(self.stack.item).has(FIREPROOF);
        if matches!(Block::of(state).default, FIRE | SOUL_FIRE) && !is_fireproof {
            return Fate::Breaks;
        }
        let current = match is_fluid(state) {
            true => current(world, self.spot.cell),
            false => None,
        };
        let depth = (current.as_ref()).map_or(0.0, |current| current.height - self.spot.part[1]);
        match current {
            Some(current) if depth > 0.0 && current.is_lava && !is_fireproof => {
                return Fate::Burns;
            }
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

        let slide = slide(world, &mut self.spot, &mut self.speed);
        if slide.touches_cactus {
            return Fate::Breaks;
        }
        let landed = slide.landed;
        let slower = if landed { FRICTION } else { DRAG };
        self.speed = self.speed.map(|speed| speed * slower);
        // In the water it goes up and down a little for ever, but nobody has to know that.
        let floats = depth > 0.0 && depth < 0.2 && self.speed[1].abs() < 0.05;
        let moved = start.to(&self.spot);
        let is_still = |i: usize| moved[i].abs() < 0.001 && self.speed[i].abs() < 0.01;
        match (landed || floats) && is_still(0) && is_still(2) {
            true => Fate::Rests,
            false => Fate::Moves,
        }
    }
}

/// Whether a place is in a box or next to it, and at most some blocks above or below it.
pub(crate) fn is_beside(at: Pos, corner: Pos, size: [i32; 3], height: i32) -> bool {
    let is_near =
        |c: i32, first: i32, size: i32, more: i32| (first - more..first + size + more).contains(&c);
    is_near(at.x, corner.x, size[0], 1)
        && is_near(at.y, corner.y, size[1], height)
        && is_near(at.z, corner.z, size[2], 1)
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

    /// Makes an item faster.
    pub(crate) fn pull(&mut self, place: usize, by: [f32; 3]) {
        if let Some(item) = &mut self.items[place] {
            for (speed, by) in item.speed.iter_mut().zip(by) {
                *speed += by;
            }
            item.resting = false;
        }
    }

    pub(crate) fn remove(&mut self, place: usize) {
        self.items[place] = None;
    }

    /// Lets one tick pass. Returns where something has burnt in lava.
    pub fn tick(&mut self, world: &mut impl Blocks) -> Option<Spot> {
        let mut burnt = None;
        for i in 0..MAX_LOOSE {
            let Some(item) = &mut self.items[i] else {
                continue;
            };
            item.age += 1;
            item.delay = item.delay.saturating_sub(1);
            if item.age >= LIFETIME || item.spot.cell.y < crate::terrain::MIN_Y - 64 {
                self.items[i] = None;
                continue;
            }
            if item.resting {
                continue;
            }
            match item.go(world) {
                Fate::Rests => {
                    item.resting = true;
                    item.speed = [0.0; 3];
                    item.revision = item.revision.wrapping_add(1);
                    self.join(i);
                }
                Fate::Moves if item.age.is_multiple_of(CORRECTED) => {
                    item.revision = item.revision.wrapping_add(1);
                }
                Fate::Moves => {}
                Fate::Breaks => self.items[i] = None,
                Fate::Burns => {
                    burnt = Some(item.spot);
                    self.items[i] = None;
                }
            }
        }
        burnt
    }

    /// Joins an item that came to rest with others of its kind beside it.
    fn join(&mut self, new: usize) {
        let Some(item) = self.items[new] else {
            return;
        };
        let others = self.items.iter_mut().enumerate();
        let other = others.filter(|&(i, _)| i != new).find_map(|(_, other)| {
            let other = other.as_mut()?;
            let is_near = other.spot.to(&item.spot).iter().all(|c| c.abs() < 0.75);
            let mut both = other.stack;
            both.count = both.count.checked_add(item.stack.count)?;
            let fits = both.count <= Item::of(both.item).most;
            let same = other.stack.of(1) == item.stack.of(1);
            (other.resting && same && fits && is_near).then_some((other, both))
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
        self.wake_around(changed, [1; 3]);
    }

    /// The same for a box in which many blocks have changed.
    pub(crate) fn wake_around(&mut self, corner: Pos, size: [i32; 3]) {
        for item in self.items.iter_mut().flatten() {
            if item.resting && is_beside(item.spot.cell, corner, size, 1) {
                item.resting = false;
            }
        }
    }

    /// Calls `take` with every item that a player reaches. It returns what is left of the item.
    pub fn collect(&mut self, player: &Spot, mut take: impl FnMut(&Loose) -> Stack) {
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

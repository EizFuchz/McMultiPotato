//! Blocks that fall when there is nothing below them, such as sand.
//!
//! While it falls, a block is an entity. The client moves it on its own, in the same steps as the
//! server.

use crate::{
    blocks::{Block, Blocks, Direction, Pos, Property, flags, is_replaceable, is_wet},
    generated::ids::block::*,
};

/// When all are in use, the next blocks wait until one has landed.
pub const MAX_FALLING: usize = 24;
/// Ticks until a block starts to fall.
const DELAY: u8 = 2;

#[derive(Clone, Copy, Debug)]
pub struct Falling {
    /// The number of the entity, or 0 for a block that hasn't started yet.
    pub id: u16,
    pub state: u16,
    /// The place it has reached.
    pub at: Pos,
    /// How far it is above the lower end of that place.
    pub height: f32,
    /// Blocks per tick, downwards.
    pub speed: f32,
    /// How high it was at the start.
    pub from: i32,
    delay: u8,
}

pub enum Step {
    Falls,
    /// It takes the place it has reached.
    Lands,
    /// It turns into an item, because it can't stay there.
    Breaks,
    /// It left the world.
    Gone,
}

impl Falling {
    /// Lets one tick pass for a block that hasn't started yet. Returns whether it is time.
    pub fn is_due(&mut self) -> bool {
        self.delay = self.delay.saturating_sub(1);
        self.delay == 0
    }

    pub fn start(&mut self, id: u16, state: u16) {
        (self.id, self.state) = (id, state);
    }

    /// Moves it for one tick.
    pub fn fall(&mut self, world: &mut impl Blocks) -> Step {
        const GRAVITY: f32 = 0.04;
        const DRAG: f32 = 0.98;
        self.speed += GRAVITY;
        self.height -= self.speed;
        self.speed *= DRAG;
        while self.height < 0.0 {
            let next = self.at.next(Direction::Down);
            if !next.is_in_world() {
                return Step::Gone;
            }
            let below = world.block(next);
            if is_low(below) {
                return Step::Breaks;
            }
            if Block::of(below).has(flags::SOLID) {
                return if is_replaceable(world.block(self.at)) {
                    Step::Lands
                } else {
                    Step::Breaks
                };
            }
            self.at = next;
            self.height += 1.0;
            if hardened(self.state).is_some() && is_wet(below) && is_replaceable(below) {
                return Step::Lands;
            }
        }
        Step::Falls
    }
}

/// All the blocks that fall, or are about to.
pub struct FallingBlocks {
    blocks: [Option<Falling>; MAX_FALLING],
}

impl FallingBlocks {
    pub const fn new() -> Self {
        Self {
            blocks: [None; MAX_FALLING],
        }
    }

    pub fn get(&self) -> &[Option<Falling>; MAX_FALLING] {
        &self.blocks
    }

    pub fn put(&mut self, place: usize, block: Option<Falling>) {
        self.blocks[place] = block;
    }

    /// Whether there is space for one more.
    pub fn has_space(&self) -> bool {
        self.blocks.iter().any(Option::is_none)
    }

    /// Lets a block fall soon, if there is space.
    pub fn add(&mut self, at: Pos) {
        let waits = |block: &Falling| block.id == 0 && block.at == at;
        if self.blocks.iter().flatten().any(waits) {
            return;
        }
        if let Some(place) = self.blocks.iter_mut().find(|place| place.is_none()) {
            *place = Some(Falling {
                id: 0,
                state: AIR,
                at,
                height: 0.0,
                speed: 0.0,
                from: at.y,
                delay: DELAY,
            });
        }
    }
}

impl Default for FallingBlocks {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether a block needs something below it.
pub fn is_loose(state: u16) -> bool {
    matches!(state, SAND | RED_SAND | GRAVEL | DRAGON_EGG)
        || is_anvil(state)
        || hardened(state).is_some()
}

pub fn is_anvil(state: u16) -> bool {
    (ANVIL..DAMAGED_ANVIL + 4).contains(&state)
}

/// What a hard fall makes of an anvil. `None` means that nothing is left of it.
pub fn worn(anvil: u16) -> Option<u16> {
    // Each kind has one state per direction, and the kinds follow each other.
    const DIRECTIONS: u16 = 4;
    const { assert!(CHIPPED_ANVIL == ANVIL + DIRECTIONS) };
    const { assert!(DAMAGED_ANVIL == CHIPPED_ANVIL + DIRECTIONS) };
    Some(anvil + DIRECTIONS).filter(|&next| is_anvil(next))
}

/// What concrete powder becomes in water.
pub fn hardened(state: u16) -> Option<u16> {
    // Both have the same order of colours.
    const { assert!(BLACK_CONCRETE - WHITE_CONCRETE == 15) };
    const { assert!(BLACK_CONCRETE_POWDER - WHITE_CONCRETE_POWDER == 15) };
    let is_powder = (WHITE_CONCRETE_POWDER..=BLACK_CONCRETE_POWDER).contains(&state);
    is_powder.then(|| state - WHITE_CONCRETE_POWDER + WHITE_CONCRETE)
}

/// Whether what falls on a block ends up in the same place, which has no space for it.
fn is_low(state: u16) -> bool {
    const BOTTOM: u8 = 1;
    let block = Block::of(state);
    let slab = block.get(state, Property::Slab);
    block.has(flags::LOW) && slab.is_none_or(|slab| slab == BOTTOM)
}

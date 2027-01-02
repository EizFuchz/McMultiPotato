//! Fire: how it spreads, what it burns, and when it goes out.
//!
//! In the original game, every fire looks around now and then. Here only a few of them do that at
//! the same time. The others just burn until there is space for them, so that a forest burns down
//! more slowly instead of holding up the game.

use core::num::NonZeroU8;

use crate::{
    blocks::{Block, Blocks, Direction, Pos, burning, flags, is_firm},
    difficulty::Difficulty,
    edits::{Failed, Flash},
    game::Game,
    generated::ids::{
        block::{AIR, FIRE, MAGMA_BLOCK, NETHERRACK},
        item::FIRE_CHARGE,
        registry::{SOUND_FIRECHARGE_USE, SOUND_FLINTANDSTEEL_USE},
    },
    growing::is_near,
    mining::{Breaker, Random},
    tnt::is_tnt,
};

/// Fires that can spread and go out at the same time. A bigger board can have more.
pub const MAX_FIRES: usize = 24;

/// Clients play the sound of a fire that goes out.
pub(crate) const EXTINGUISHED: i32 = 1009;

/// The highest age of a fire.
const OLD: u8 = 15;

/// A fire that has its turns. These 12 bytes also have space for the difference between a fire and
/// none.
#[derive(Clone, Copy)]
struct Fire {
    x: i32,
    z: i32,
    y: i16,
    /// From 0 to [`OLD`]. The older it is, the less it spreads.
    age: u8,
    /// Ticks until its next turn, and one more.
    wait: NonZeroU8,
}

const _: () = assert!(size_of::<Option<Fire>>() == 12);

impl Fire {
    fn at(&self) -> Pos {
        Pos {
            x: self.x,
            y: self.y.into(),
            z: self.z,
        }
    }
}

pub struct Fires([Option<Fire>; MAX_FIRES]);

impl Fires {
    pub const fn new() -> Self {
        Self([None; _])
    }

    fn has_space(&self) -> bool {
        self.0.iter().any(Option::is_none)
    }

    /// Lets a fire that nobody lit just now have turns, like those from before a restart.
    pub(crate) fn find(&mut self, at: Pos, random: &mut Random) {
        if !self.0.iter().flatten().any(|fire| fire.at() == at) {
            self.add(at, 0, random);
        }
    }

    /// Lets a new fire have turns, if there is space for one more.
    fn add(&mut self, at: Pos, age: u8, random: &mut Random) {
        let wait = pause(random);
        let known = (self.0.iter()).position(|fire| fire.is_some_and(|fire| fire.at() == at));
        let place = known.or_else(|| self.0.iter().position(Option::is_none));
        if let Some(place) = place {
            let (Pos { x, z, .. }, y) = (at, at.y as i16);
            self.0[place] = Some(Fire { x, z, y, age, wait });
        }
    }

    /// Lets one tick pass. Returns the place of a fire that has its turn now.
    fn next(&mut self) -> Option<usize> {
        let mut next = None;
        for (i, fire) in self.0.iter_mut().enumerate() {
            let Some(fire) = fire else { continue };
            match NonZeroU8::new(fire.wait.get() - 1) {
                Some(wait) => fire.wait = wait,
                None => next = next.or(Some(i)), // the others wait one more tick
            }
        }
        next
    }
}

impl Default for Fires {
    fn default() -> Self {
        Self::new()
    }
}

/// Ticks between two turns of a fire.
fn pause(random: &mut Random) -> NonZeroU8 {
    const LEAST: NonZeroU8 = NonZeroU8::new(30).unwrap();
    LEAST.saturating_add(random.below(10) as u8)
}

/// How old a fire is that another one lit.
fn younger(age: u8, random: &mut Random) -> u8 {
    (age + random.below(5) as u8 / 4).min(OLD)
}

impl<F: Flash> Game<'_, F> {
    /// Lets fires burn. At most one of them has its turn in every tick.
    #[inline(never)]
    pub(crate) fn go_on_burning(&mut self) -> Result<(), Failed> {
        let Some(place) = self.fires.next() else {
            return Ok(());
        };
        let Some(fire) = &mut self.fires.0[place] else {
            return Ok(());
        };
        let wait = pause(&mut self.random);
        let (at, age) = (fire.at(), fire.age);
        fire.age = (age + self.random.below(3) as u8 / 2).min(OLD);
        fire.wait = wait;
        let chunks = self.chunks_of_players();
        let is_there = Block::of(self.world.block(at)).default == FIRE;
        if !is_there || !is_near(&chunks, (at.x >> 4, at.z >> 4)) {
            self.fires.0[place] = None; // it is found again if someone comes back
            return Ok(());
        }
        let below = self.world.block(at.next(Direction::Down));
        let is_eternal = matches!(below, NETHERRACK | MAGMA_BLOCK);
        if !is_eternal && self.goes_out(at, below, age)? {
            self.fires.0[place] = None;
            return self.change(at, AIR);
        }
        if !is_eternal && !self.is_fed(at) {
            return Ok(());
        }
        let burnt = self.burn_around(at, age);
        burnt.and(self.spread_fire(at, age))
    }

    fn goes_out(&mut self, at: Pos, below: u16, age: u8) -> Result<bool, Failed> {
        /// Without anything to burn, a fire gets this old.
        const SHORT: u8 = 3;
        if self.random.below(100) < 20 + 3 * u32::from(age) && self.rains_near(at)? {
            return Ok(true);
        }
        Ok(match self.is_fed(at) {
            false => age > SHORT || !is_firm(below, Direction::Up),
            true => age == OLD && self.random.below(4) == 0 && burning(below).0 == 0,
        })
    }

    /// Whether there is something beside a fire that burns.
    fn is_fed(&mut self, at: Pos) -> bool {
        (Direction::ALL.into_iter()).any(|side| burning(self.world.block(at.next(side))).0 > 0)
    }

    /// Whether rain falls on a place or right beside it.
    fn rains_near(&mut self, at: Pos) -> Result<bool, Failed> {
        if !self.clock.weather.is_raining() {
            return Ok(false);
        }
        let sides = Direction::ALL
            .into_iter()
            .filter(|side| side.is_horizontal());
        for place in sides.map(|side| at.next(side)).chain([at]) {
            if self.rains_on(place)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Burns some of the blocks beside a fire. New fires take the place of a few of them.
    #[inline(never)]
    fn burn_around(&mut self, at: Pos, age: u8) -> Result<(), Failed> {
        const MOST: u32 = 100;
        let mut result = Ok(());
        for side in Direction::ALL {
            let all = if side.is_horizontal() { 300 } else { 250 };
            let luck = self.random.below(all);
            let place = at.next(side);
            // Looking at the block takes longer than this.
            if luck >= MOST || luck >= burning(self.world.block(place)).1.into() {
                continue;
            }
            result = result.and(self.burn_down(place, age));
        }
        result
    }

    fn burn_down(&mut self, at: Pos, age: u8) -> Result<(), Failed> {
        if is_tnt(self.world.block(at)) {
            return self.light_tnt(at, 0).map(drop);
        }
        let is_lit = self.random.below(u32::from(age) + 10) < 5
            && self.may_spread()
            && !self.rains_on(at)?
            && {
                let age = younger(age, &mut self.random);
                self.ignite(at, age)?
            };
        match is_lit {
            true => Ok(()),
            false => self.change(at, AIR),
        }
    }

    /// Lets a fire jump to places near it. It gets further up than down.
    #[inline(never)]
    fn spread_fire(&mut self, at: Pos, age: u8) -> Result<(), Failed> {
        /// Nothing catches fire more easily than that, which saves looking around most of the time.
        const MOST: u32 = 3;
        if !self.may_spread() {
            return Ok(());
        }
        let eager = 40 + 7 * u32::from(self.clock.difficulty.number());
        let mut result = Ok(());
        for i in 0..3 * 3 * 6 {
            let (x, z, y) = (i / 18 - 1, i / 6 % 3 - 1, i % 6 - 1);
            let luck = self.random.below(100 + 100 * (y - 1).max(0) as u32);
            if luck > MOST || (x, y, z) == (0, 0, 0) {
                continue;
            }
            let (x, y, z) = (at.x + x, at.y + y, at.z + z);
            let place = Pos { x, y, z };
            if !place.is_in_world() || self.world.block(place) != AIR {
                continue;
            }
            let beside = Direction::ALL.map(|side| burning(self.world.block(place.next(side))).0);
            let odds = beside.into_iter().max().unwrap_or(0);
            let chance = (u32::from(odds) + eager) / (u32::from(age) + 30);
            if odds == 0 || chance == 0 || luck > chance || self.rains_near(place)? {
                continue;
            }
            if !self.fires.has_space() {
                break;
            }
            let age = younger(age, &mut self.random);
            result = result.and(self.ignite(place, age).map(drop));
        }
        result
    }

    /// Whether there can be more fires. A part of the storage stays free for players, because
    /// everything that burns down has to be stored.
    fn may_spread(&self) -> bool {
        let (used, all) = self.world.edits.usage();
        self.fires.has_space() && used < all / 4 * 3
    }

    /// Lights a fire. Returns false if nothing keeps it in that place.
    #[inline(never)]
    pub(crate) fn ignite(&mut self, at: Pos, age: u8) -> Result<bool, Failed> {
        let changes = self.plan(|draft| draft.light(at));
        if changes.is_empty() {
            return Ok(false);
        }
        self.fires.add(at, age, &mut self.random);
        self.drop_all(&changes, Some(at), Breaker::NOBODY);
        self.apply(&changes)?;
        Ok(true)
    }

    /// Lights a fire with an item.
    pub(crate) fn light_fire(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        at: Pos,
    ) -> Result<(), Failed> {
        if !at.is_in_world() || self.world.block(at) != AIR || !self.ignite(at, 0)? {
            return Ok(());
        }
        self.hear_lighter(slot, item, at);
        self.use_lighter(slot, hand, item);
        Ok(())
    }

    /// Plays the sound of something that lights fires.
    pub(crate) fn hear_lighter(&mut self, slot: usize, item: u16, at: Pos) {
        let pitch = self.any_pitch();
        match item {
            FIRE_CHARGE => self.sound(None, SOUND_FIRECHARGE_USE, at, 1.0, pitch),
            _ => self.sound(Some(slot), SOUND_FLINTANDSTEEL_USE, at, 1.0, pitch),
        }
    }

    /// Lets lightning light a few fires, unless the world is peaceful or easy.
    #[inline(never)]
    pub(crate) fn light_around(&mut self, at: Pos) -> Result<(), Failed> {
        const TRIES: usize = 4;
        if self.clock.difficulty < Difficulty::Normal {
            return Ok(());
        }
        let mut result = Ok(());
        for i in 0..=TRIES {
            let place = match i {
                0 => at,
                _ => self.place_near(at, 2),
            };
            if place.is_in_world() && self.world.block(place) == AIR {
                result = result.and(self.ignite(place, 0).map(drop));
            }
        }
        result
    }

    /// A place that is at most one block away. `high` says which heights are possible: 0 for the
    /// same one, 1 for the one above, and 2 for all.
    fn place_near(&mut self, at: Pos, high: u8) -> Pos {
        let mut any = || self.random.below(3) as i32 - 1;
        let (x, z) = (at.x + any(), at.z + any());
        let y = at.y
            + match high {
                0 => 0,
                1 => 1,
                _ => any(),
            };
        Pos { x, y, z }
    }

    /// Lets lava light what is near it.
    #[inline(never)]
    pub(crate) fn light_beside_lava(&mut self, lava: Pos) -> Result<(), Failed> {
        let catches = |state| Block::of(state).has(flags::CATCHES);
        if !self.may_spread() {
            return Ok(());
        }
        let steps = self.random.below(3);
        let mut at = lava;
        for _ in 0..steps {
            at = self.place_near(at, 1);
            let state = self.world.block(at);
            if state != AIR {
                if Block::of(state).has(flags::SOLID) {
                    return Ok(());
                }
                continue;
            }
            let mut beside = Direction::ALL.into_iter().map(|side| at.next(side));
            if beside.any(|at| catches(self.world.block(at))) {
                return self.ignite(at, 0).map(drop);
            }
        }
        for _ in 0..if steps == 0 { 3 } else { 0 } {
            let below = self.place_near(lava, 0);
            let at = below.next(Direction::Up);
            if self.world.block(at) == AIR && catches(self.world.block(below)) {
                self.ignite(at, 0)?;
            }
        }
        Ok(())
    }
}

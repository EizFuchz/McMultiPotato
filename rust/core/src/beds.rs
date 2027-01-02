//! Sleeping in beds, and coming back to life beside them.
//!
//! The rules are those of the original game. The night is over once everyone who plays has been in
//! bed for a moment.

use core::fmt::Write;

use crate::{
    blocks::{Block, Blocks, Direction, Pos, Property, is_climbable},
    body::is_wall,
    bytes::{Put, Text, Word},
    edits::{Failed, Flash},
    game::{Game, Mode},
    generated::feats::ADVENTURE_SLEEP_IN_BED,
    generated::ids::{
        block::{
            CACTUS, CAMPFIRE, FIRE, LAVA, LAVA_CAULDRON, MAGMA_BLOCK, POWDER_SNOW, SHELF_MUSHROOM,
            SOUL_CAMPFIRE, SOUL_FIRE, STRAW_BED, SWEET_BERRY_BUSH, WITHER_ROSE,
        },
        packet::play::clientbound,
        registry::SOUND_STRAW_BED_BREAK_LEAVE,
    },
    math::Turn,
    mining::Breaker,
    walking::{Footing, Motion, Size, Spot},
};

/// The part of a bed with the pillow.
const HEAD: u8 = 0;

/// Someone who is in bed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sleep {
    /// The part of the bed with the pillow.
    pub at: Pos,
    /// The tick in which the player went to bed.
    since: u32,
    /// Whether something has woken them up, so that they get up in the next tick. That needs a lot
    /// of the stack, and they are often hurt deep inside of other work.
    pub(crate) is_disturbed: bool,
}

/// Where a player comes back to life.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    /// The part of the bed with the pillow.
    pub bed: Pos,
    /// Where the player looked, in degrees. That decides about the side to get up at.
    pub yaw: f32,
}

/// How many are in the world, and how many of them are in bed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sleepers {
    players: u8,
    asleep: u8,
}

pub(crate) fn is_bed(state: u16) -> bool {
    Block::of(state).knows(Property::Part)
}

fn is_head(state: u16) -> bool {
    Block::of(state).get(state, Property::Part) == Some(HEAD)
}

/// A bed made of straw lasts for one night, and nobody comes back to life beside it.
fn is_straw(state: u16) -> bool {
    Block::of(state).default == STRAW_BED
}

/// Whether a fall onto a block hurts less, because it throws everyone up again.
pub(crate) fn is_springy(state: u16) -> bool {
    is_bed(state) && !is_straw(state) || Block::of(state).default == SHELF_MUSHROOM
}

/// Whether it hurts to stand in this block or on it.
fn is_dangerous(state: u16) -> bool {
    let block = Block::of(state);
    match block.default {
        CAMPFIRE | SOUL_CAMPFIRE => block.get(state, Property::Lit) == Some(crate::blocks::TRUE),
        FIRE | SOUL_FIRE | LAVA | MAGMA_BLOCK | LAVA_CAULDRON | WITHER_ROSE | SWEET_BERRY_BUSH
        | CACTUS | POWDER_SNOW => true,
        _ => false,
    }
}

/// The bottom of a block, in its middle.
fn bottom(at: Pos) -> [f64; 3] {
    [f64::from(at.x) + 0.5, at.y.into(), f64::from(at.z) + 0.5]
}

impl<F: Flash> Game<'_, F> {
    /// Lets a player go to bed, or says why that is not possible.
    #[inline(never)]
    pub(crate) fn use_bed(&mut self, slot: usize, at: Pos) -> Result<(), Failed> {
        let state = self.world.block(at);
        let Some((head, foot)) = self.parts_of_bed(at, state) else {
            return Ok(());
        };
        let mut players = self.players.iter().flatten();
        let is_taken = players.any(|p| p.sleeping.is_some_and(|sleep| sleep.at == head));
        let is_dark = self.clock.is_dark();
        let has_space =
            [head, foot].map(|part| !is_wall(self.world.block(part.next(Direction::Up))));
        let has_monsters = self.has_monsters_near(head);
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        if is_taken {
            player.notice = Some("occupied");
            return Ok(());
        }
        if player.sleeping.is_some() || player.death.is_some() {
            return Ok(());
        }
        let is_near = |part: Pos| {
            let middle = bottom(part);
            let away = |i: usize| (player.at[i] - middle[i]).abs();
            away(0) <= 3.0 && away(1) <= 2.0 && away(2) <= 3.0
        };
        if !is_near(head) && !is_near(foot) {
            player.notice = Some("too_far_away");
            return Ok(());
        }
        if has_space != [true; 2] {
            player.notice = Some("obstructed");
            return Ok(());
        }
        if !is_straw(state) {
            player.has_new_home = player.home.is_none_or(|home| home.bed != head);
            let yaw = player.yaw;
            player.home = Some(Home { bed: head, yaw });
        }
        if !is_dark {
            player.notice = Some("no_sleep");
        } else if player.mode == Mode::Survival && has_monsters {
            player.notice = Some("not_safe");
        } else {
            const STRAW: f64 = 5.0;
            const MATTRESS: f64 = 9.0;
            let height = if is_straw(state) { STRAW } else { MATTRESS };
            let [x, y, z] = bottom(head);
            player.sleeping = Some(Sleep {
                at: head,
                since: ticks,
                is_disturbed: false,
            });
            player.achieve(ADVENTURE_SLEEP_IN_BED);
            player.put_at([x, y + height / 16.0 + 0.125, z]);
        }
        self.save(slot)
    }

    /// Where the head and the foot of a bed are. `None` if one is missing.
    fn parts_of_bed(&mut self, at: Pos, state: u16) -> Option<(Pos, Pos)> {
        let block = Block::of(state);
        let facing = block.facing(state)?;
        let is_head = |state| block.get(state, Property::Part) == Some(HEAD);
        let other = match is_head(state) {
            true => at.next(facing.opposite()),
            false => at.next(facing),
        };
        let partner = self.world.block(other);
        let fits = Block::of(partner).is(block) && is_head(partner) != is_head(state);
        let parts = match is_head(state) {
            true => (at, other),
            false => (other, at),
        };
        fits.then_some(parts)
    }

    /// Whether monsters are so close to a bed that nobody can sleep there.
    fn has_monsters_near(&self, bed: Pos) -> bool {
        const BESIDE: f32 = 8.0;
        const ABOVE: f32 = 5.0;
        let middle = Spot::new(bottom(bed));
        self.mobs.list().iter().flatten().any(|mob| {
            let size = mob.size();
            let [x, y, z] = middle.to(&mob.motion.spot);
            mob.species.is_monster()
                && x.abs().max(z.abs()) < BESIDE + size.half
                && (-ABOVE - size.height..ABOVE).contains(&y)
        })
    }

    /// Lets a player get up, if they are in bed.
    #[inline(never)]
    pub(crate) fn get_up(&mut self, slot: usize) -> Result<(), Failed> {
        match self.leave_bed(slot) {
            Some((bed, facing)) => self.use_up(bed, facing),
            None => Ok(()),
        }
    }

    /// Moves a player out of bed. Returns where it is and in which direction, if it is made of
    /// straw.
    #[inline(never)]
    fn leave_bed(&mut self, slot: usize) -> Option<(Pos, Direction)> {
        let player = self.players[slot].as_mut()?;
        let Sleep { at: bed, .. } = player.sleeping.take()?;
        let (id, yaw, at) = (player.id, player.yaw, player.at);
        self.news.publish(None, |p| {
            const WAKES_UP: u8 = 0;
            p.varint(clientbound::ANIMATE);
            p.varint(id);
            p.u8(WAKES_UP);
        });
        let state = self.world.block(bed);
        let facing = Block::of(state).facing(state).filter(|_| is_bed(state));
        let mut place = (at, None);
        if let Some(facing) = facing {
            let stands = self.beside_bed(bed, facing, yaw).unwrap_or_else(|| {
                let [x, y, z] = bottom(bed);
                [x, y + 1.1, z]
            });
            place = (stands, Some(yaw_to(stands, bed)));
        }
        if let Some(player) = &mut self.players[slot] {
            player.put_at(place.0);
            if let Some(yaw) = place.1 {
                (player.yaw, player.pitch) = (yaw, 0.0);
                player.has_turned = true;
            }
        }
        facing
            .filter(|_| is_straw(state))
            .map(|facing| (bed, facing))
    }

    /// Removes a bed of straw after the night. Nothing is left of it.
    #[inline(never)]
    fn use_up(&mut self, bed: Pos, facing: Direction) -> Result<(), Failed> {
        const BLOCK_BREAKS: i32 = 2001;
        self.sound(None, SOUND_STRAW_BED_BREAK_LEAVE, bed, 1.0, 1.0);
        let foot = bed.next(facing.opposite());
        let state = self.world.block(foot);
        self.event(None, BLOCK_BREAKS, foot, state.into());
        let changes = self.plan(|draft| draft.remove(bed));
        self.drop_all(&changes, Some(bed), Breaker::NOBODY);
        self.apply(&changes)
    }

    /// Wakes up everyone who can't sleep any more, and ends the night if everybody sleeps.
    #[inline(never)]
    pub(crate) fn sleep(&mut self) -> Result<(), Failed> {
        /// It takes this many ticks to fall asleep.
        const DEEP: u32 = 100;
        let mut result = Ok(());
        let mut now = Sleepers::default();
        let mut deep = 0;
        for slot in 0..self.players.len() {
            let Some(player) = &self.players[slot] else {
                continue;
            };
            now.players += 1;
            let Some(sleep) = player.sleeping else {
                continue;
            };
            let state = self.world.block(sleep.at);
            let is_whole = is_head(state) && self.parts_of_bed(sleep.at, state).is_some();
            if sleep.is_disturbed || !is_whole || !self.clock.is_dark() {
                result = result.and(self.get_up(slot));
                continue;
            }
            now.asleep += 1;
            deep += u8::from(self.ticks.wrapping_sub(sleep.since) >= DEEP);
        }
        let old = core::mem::replace(&mut self.sleepers, now);
        if old != now && old.asleep.max(now.asleep) > 0 {
            self.tell_sleepers();
        }
        if now.players > 0 && deep == now.players {
            self.clock.clear_up();
            result = result.and(self.set_time(0));
            for slot in 0..self.players.len() {
                result = result.and(self.get_up(slot));
            }
            self.sleepers.asleep = 0; // everyone sees that already
        }
        result
    }

    /// Shows everyone how many are in bed.
    fn tell_sleepers(&mut self) {
        let Sleepers { players, asleep } = self.sleepers;
        self.news.publish(None, |p| {
            p.varint(clientbound::SYSTEM_CHAT);
            if asleep >= players {
                p.translated(&["sleep.skipping_night"], &[]);
            } else {
                let [mut some, mut all] = [Text::<4>::new(), Text::<4>::new()];
                let _ = write!(some, "{asleep}").and(write!(all, "{players}"));
                let words = [Word::Name(some.text()), Word::Name(all.text())];
                p.translated(&["sleep.players_sleeping"], &words);
            }
            p.bool(true); // above the hotbar
        });
    }

    /// Where a player comes back to life beside their bed, and where they look then. `None` if it
    /// is gone, or if there is no space.
    #[inline(never)]
    pub(crate) fn at_home(&mut self, home: Home) -> Option<([f64; 3], f32)> {
        let state = self.world.block(home.bed);
        if !is_bed(state) || is_straw(state) {
            return None;
        }
        let facing = Block::of(state).facing(state)?;
        let at = self.beside_bed(home.bed, facing, home.yaw)?;
        Some((at, yaw_to(at, home.bed)))
    }

    /// Finds a place to stand beside a bed, or on it.
    fn beside_bed(&mut self, bed: Pos, facing: Direction, yaw: f32) -> Option<[f64; 3]> {
        /// Steps to the side and towards the head, in the order in which they are tried.
        const AROUND: [(i32, i32); 10] = [
            (1, 0),
            (1, -1),
            (1, -2),
            (0, -2),
            (-1, -2),
            (-1, -1),
            (-1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ];
        const ON_TOP: [(i32, i32); 2] = [(0, 0), (0, -1)];
        let side = facing.clockwise();
        let [look_x, look_z] = Turn::degrees(yaw).way();
        let (x, _, z) = side.step();
        let looks_there = look_x * x as f32 + look_z * z as f32 > 0.0;
        let side = if looks_there { side.opposite() } else { side }.step();
        let ahead = facing.step();
        let below = bed.next(Direction::Down);
        let is_bunk = is_bed(self.world.block(below));
        for careful in [true, false] {
            for (from, steps, counts) in [
                (bed, &AROUND[..], true),
                (below, &AROUND[..], is_bunk),
                (bed, &ON_TOP[..], true),
            ] {
                for &(aside, along) in steps.iter().filter(|_| counts) {
                    let at = Pos {
                        x: from.x + aside * side.0 + along * ahead.0,
                        y: from.y,
                        z: from.z + aside * side.2 + along * ahead.2,
                    };
                    if let Some(found) = self.stand_in(at, careful) {
                        return Some(found);
                    }
                }
            }
        }
        None
    }

    /// Where a player's feet are who stands in the middle of a block, if that is possible.
    fn stand_in(&mut self, at: Pos, careful: bool) -> Option<[f64; 3]> {
        let [x, _, z] = bottom(at);
        self.stand_at(at, [x, z], careful)
    }

    /// The same for any other place in a block. Every block in the way counts as if it were as wide
    /// as a whole one.
    pub(crate) fn stand_at(
        &mut self,
        at: Pos,
        [x, z]: [f64; 2],
        careful: bool,
    ) -> Option<[f64; 3]> {
        const PLAYER: Size = Size {
            half: 0.3,
            height: 1.8,
        };
        let state = self.world.block(at);
        if careful && is_dangerous(state) {
            return None;
        }
        let below = at.next(Direction::Down);
        let height = |world: &mut crate::world::World<F>, at: Pos| {
            let climbable = is_climbable(world.block(at));
            if climbable {
                0
            } else {
                world.footing(at).height()
            }
        };
        let mut floor = height(&mut self.world, at);
        if floor == 0 {
            floor = height(&mut self.world, below).checked_sub(Footing::FULL)?;
            if careful && floor == 0 && is_dangerous(self.world.block(below)) {
                return None;
            }
        }
        if floor >= Footing::FULL {
            return None;
        }
        let feet = [x, f64::from(at.y) + f64::from(floor) / 16.0, z];
        let fits = Motion::new(Spot::new(feet)).has_space(&mut self.world, PLAYER);
        fits.then_some(feet)
    }
}

/// The direction from a place to the middle of a bed's head, in degrees.
fn yaw_to(from: [f64; 3], bed: Pos) -> f32 {
    let [x, _, z] = Spot::new(from).to(&Spot::new(bottom(bed)));
    let yaw = Turn::along(x, z).in_degrees();
    if yaw >= 180.0 { yaw - 360.0 } else { yaw }
}

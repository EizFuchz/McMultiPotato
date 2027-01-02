//! Rabbits: what they look like, how they hop, and how they get at ripe carrots.
//!
//! The rules are those of the original game. They are shy, so its players rarely come close to one
//! without a carrot in their hand.

use crate::{
    blocks::{Block, Blocks as _, Pos, Property, TRUE},
    edits::{Failed, Flash},
    game::Game,
    generated::ids::{
        block::{CARROTS, SWEET_BERRY_BUSH},
        registry::SOUND_RABBIT_JUMP,
    },
    herds::Species,
    mining::Random,
    mobs::{Mob, NEUTRAL},
    terrain::Kind as Land,
    walking::{Drive, Spot},
    world::{chunks, pos_of},
};

/// The looks, as in the game.
const BROWN: u8 = 0;
const WHITE: u8 = 1;
const BLACK: u8 = 2;
const SPOTTED: u8 = 3;
const GOLD: u8 = 4;
const SALT: u8 = 5;

/// What grown carrots are, and what is left of them after a bite.
const RIPE: u16 = CARROTS + 7;

/// Whether an animal likes what is on a plant: ripe carrots, or the berries that foxes pick.
pub(crate) fn tempts(species: Species, state: u16) -> bool {
    let block = Block::of(state);
    match species {
        Species::Rabbit => state == RIPE,
        _ if block.default == SWEET_BERRY_BUSH => block.get(state, Property::Age) >= Some(2),
        _ => block.get(state, Property::Berries) == Some(TRUE),
    }
}

/// How a new rabbit looks.
pub(crate) fn new_looks(land: Land, random: &mut Random) -> u8 {
    let number = random.below(100);
    match land {
        Land::SnowyPlains | Land::Taiga | Land::Peaks if number < 80 => WHITE,
        Land::SnowyPlains | Land::Taiga | Land::Peaks => SPOTTED,
        Land::Desert => GOLD,
        _ if number < 50 => BROWN,
        _ if number < 90 => SALT,
        _ => BLACK,
    }
}

impl Mob {
    /// How much faster than normal a frightened rabbit goes.
    pub(crate) const RABBIT_RUSH: f32 = 2.2;

    /// Lets a rabbit that wants to go somewhere do that in hops: it only moves in the air. `up` is
    /// how much higher the next place is.
    pub(crate) fn hop(&mut self, drive: &mut Drive, up: f32) {
        if self.motion.depth > 0.0 {
            const PADDLES: f32 = 1.5;
            drive.speed = self.species.traits().pace * PADDLES;
            return;
        }
        if !self.motion.on_ground {
            return;
        }
        if self.jump_pause > 0 {
            drive.speed = 0.0;
            return;
        }
        const SLOW: f32 = 0.6;
        let height = match self.hurry() {
            _ if up > 0.5 => 0.5,
            ..=SLOW => 0.2,
            _ => 0.3,
        };
        // It pushes itself off, and young ones more forwards than upwards.
        let (ahead, more) = match self.is_young() {
            true => (0.0894, 0.0447),
            false => (0.0555, 0.0832),
        };
        drive.jumps = true;
        drive.leap = Some((ahead, height + more));
    }
}

impl<F: Flash> Game<'_, F> {
    /// Call this after a rabbit has moved, with whether it was on the ground before.
    pub(crate) fn notice_hop(&mut self, mob: &mut Mob, stood: bool) {
        const HOPS: u8 = 1;
        match (stood, mob.motion.on_ground) {
            (true, false) if mob.motion.speed[1] > 0.0 && mob.idle == 0 => {
                let (at, pitch) = (mob.motion.spot.exact(), 0.8 * self.pitch());
                self.tell(mob.id, HOPS);
                self.play(SOUND_RABBIT_JUMP, NEUTRAL, at, 1.0, pitch);
            }
            (false, true) => {
                let is_fast = mob.hurry() >= Mob::RABBIT_RUSH;
                mob.jump_pause = 1 + if is_fast { 3 } else { 10 };
            }
            _ => {}
        }
    }

    /// How the young one of two rabbits looks: mostly like one of them.
    pub(crate) fn looks_of_kitten(&mut self, parents: [u8; 2], at: &Spot) -> u8 {
        if self.random.below(20) == 0 {
            let land = self.world.terrain.column(at.cell.x, at.cell.z).kind;
            return new_looks(land, &mut self.random);
        }
        parents[self.random.below(2) as usize]
    }

    /// Lets a rabbit look for ripe carrots now and then, or a fox for berries, and returns where
    /// they are. Ways can be too long to be found in one go, so it may take a few walks.
    #[inline(never)]
    pub(crate) fn find_garden(&mut self, mob: &mut Mob) -> Result<Option<Pos>, Failed> {
        let species = mob.species;
        let reach = if species == Species::Fox { 12 } else { 16 };
        let side = 2 * reach + 1;
        const WALKS: u8 = 4;
        let walks = core::mem::take(&mut mob.hunger);
        let is_bored = walks == 0 && self.random.below(2) == 0;
        if !self.clock.mob_griefing || is_bored || walks == 1 {
            return Ok(None);
        }
        let here = mob.motion.spot.cell;
        let corner = Pos {
            x: here.x - reach,
            y: here.y - 1,
            z: here.z - reach,
        };
        let mut nearest: Option<(u32, Pos)> = None;
        // Only players plant these, so they are among the changed blocks.
        for chunk in chunks(corner, [side, 3, side]) {
            // One bit for each place, because only the newest change there counts.
            let mut known = [0u32; 3 * 256 / 32];
            let heights = corner.y..=corner.y + 2;
            let edits = &mut self.world.edits;
            edits.for_each_at(chunk, heights, |position, state| {
                let at = pos_of(chunk, position);
                let up = (at.y - corner.y) as usize;
                let i = up << 8 | ((at.z & 15) << 4 | at.x & 15) as usize;
                let is_old = known[i / 32] >> (i % 32) & 1 != 0;
                known[i / 32] |= 1 << (i % 32);
                let away = at.x.abs_diff(here.x).max(at.z.abs_diff(here.z));
                let is_nearer = nearest.is_none_or(|(near, _)| away < near);
                if tempts(species, state) && !is_old && is_nearer && away <= reach as u32 {
                    nearest = Some((away, at));
                }
            })?;
        }
        if nearest.is_some() {
            mob.hunger = walks.checked_sub(1).unwrap_or(WALKS);
        }
        Ok(nearest.map(|(_, at)| at))
    }

    /// Lets a rabbit eat as soon as it has reached the carrots that it was looking for.
    #[inline(never)]
    pub(crate) fn raid(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const CLOSE: f32 = 1.0;
        const BLOCK_BREAKS: i32 = 2001;
        let mut spot = mob.motion.spot;
        spot.rise(0.1); // farmland is a bit lower than other blocks
        for (x, z) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            let Pos { x: cx, y, z: cz } = spot.cell;
            let at = Pos {
                x: cx + x,
                y,
                z: cz + z,
            };
            let is_close = spot.square_to(&Spot::on(at)) < CLOSE * CLOSE;
            if is_close && self.world.block(at) == RIPE {
                self.event(None, BLOCK_BREAKS, at, RIPE.into());
                self.change(at, RIPE - 1)?;
                mob.hunger = 0;
                mob.stop();
                break;
            }
        }
        Ok(())
    }
}

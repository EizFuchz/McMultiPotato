//! Explosions.
//!
//! The rules are those of the original game: many rays go out from the middle, and each of them
//! breaks blocks until these have used up its strength. That takes far too long for one tick, so
//! everyone nearby is hurt right away, and the blocks disappear over the next few ticks.

use crate::{
    blocks::{Block, Blocks, Draft, Pos, Property, is_sign, is_wet},
    body::Cause,
    bytes::Put,
    campfires::is_campfire,
    containers::Kind,
    edits::{Failed, Flash},
    fighting::{Foe, Impact, Target},
    game::Game,
    generated::ids::{block::*, packet::play::clientbound::EXPLODE, registry::*},
    inventory::Stack,
    math::{Turn, floor, root},
    mining,
    mobs::Mob,
    sight,
    walking::{Size, Spot},
    world::{Grid, PILLAR, World, chunks, pos_of},
};

/// Blocks further away than this from the middle always stay.
const REACH: i32 = 6;
const SIDE: i32 = 2 * REACH + 1;
pub(crate) const CELLS: usize = (SIDE * SIDE * SIDE) as usize;

/// The strength of a creeper's explosion. More than 4 would reach further than [`REACH`].
pub(crate) const CREEPER: f32 = 3.0;

/// What is known about a block: 0 for air, and more the more of a ray it holds.
mod cell {
    pub const AIR: u8 = 0;
    pub const STRONGEST: u8 = 127;
    pub const UNKNOWN: u8 = 255;
    /// This bit means that the block breaks.
    pub const BROKEN: u8 = 128;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Nothing explodes at the moment.
    Rest,
    /// Looks up all blocks around.
    Look,
    /// Sends out rays, from this one on.
    Rays(u16),
    /// Takes away the broken blocks, from this layer on.
    Clear(u8),
    /// Lets what is around the hole react, from this block on.
    Settle(u16),
}

/// The explosion that is going on. There is only one at a time.
pub struct Blast {
    step: Step,
    middle: Spot,
    strength: f32,
    cells: [u8; CELLS],
}

impl Blast {
    pub const fn new() -> Self {
        Self {
            step: Step::Rest,
            middle: Spot::on(Pos { x: 0, y: 0, z: 0 }),
            strength: 0.0,
            cells: [cell::AIR; _],
        }
    }

    pub fn is_over(&self) -> bool {
        self.step == Step::Rest
    }

    /// Space that others can use for a moment while nothing explodes.
    pub(crate) fn spare_cells(&mut self) -> Option<&mut [u8; CELLS]> {
        self.is_over().then_some(&mut self.cells)
    }

    /// The first block of the box that is looked at.
    fn corner(&self) -> Pos {
        let Pos { x, y, z } = self.middle.cell;
        Pos {
            x: x - REACH,
            y: y - REACH,
            z: z - REACH,
        }
    }

    fn index([x, y, z]: [i32; 3]) -> Option<usize> {
        let is_inside = [x, y, z].iter().all(|c| (0..SIDE).contains(c));
        is_inside.then_some(((y * SIDE + z) * SIDE + x) as usize)
    }

    fn at(&self, i: usize) -> Pos {
        let (i, corner) = (i as i32, self.corner());
        Pos {
            x: corner.x + i % SIDE,
            y: corner.y + i / SIDE / SIDE,
            z: corner.z + i / SIDE % SIDE,
        }
    }

    fn look<F: Flash>(&mut self, world: &mut World<F>) -> Result<(), Failed> {
        let corner = self.corner();
        self.cells = [cell::UNKNOWN; _];
        for chunk in chunks(corner, [SIDE; 3]) {
            world.edits.for_each(chunk, |position, state| {
                let at = pos_of(chunk, position);
                let offset = [at.x - corner.x, at.y - corner.y, at.z - corner.z];
                if let Some(i) = Self::index(offset)
                    && self.cells[i] == cell::UNKNOWN
                {
                    self.cells[i] = hold(state);
                }
            })?;
        }
        world.columns = world.columns.wrapping_add(PILLAR * (SIDE * SIDE) as u32);
        for x in 0..SIDE {
            for z in 0..SIDE {
                let pillar = world.terrain.pillar(corner.x + x, corner.z + z);
                for y in 0..SIDE {
                    let at = Pos {
                        x: corner.x + x,
                        y: corner.y + y,
                        z: corner.z + z,
                    };
                    if let Some(i) = Self::index([x, y, z])
                        && self.cells[i] == cell::UNKNOWN
                    {
                        self.cells[i] = match at.is_in_world() {
                            true => hold(pillar.block(at.y)),
                            false => cell::STRONGEST,
                        };
                    }
                }
            }
        }
        Ok(())
    }

    /// Sends out one ray. The numbers count the surface of a cube of 16 by 16 by 16.
    fn ray(&mut self, number: u16, luck: f32) {
        const LAST: i32 = 15;
        const FAR: f32 = 0.3;
        const LOSS: f32 = 0.225;
        let n = i32::from(number);
        let from = [n >> 8, n >> 4 & 15, n & 15];
        if !from.iter().any(|&c| c == 0 || c == LAST) {
            return; // inside of the cube
        }
        let way = from.map(|c| (2 * c - LAST) as f32);
        let long = root(way.iter().map(|c| c * c).sum());
        let step = way.map(|c| c / long * FAR);
        let mut at = self.middle.part.map(|part| part + REACH as f32);
        let mut power = self.strength * (0.7 + 0.6 * luck);
        while power > 0.0 {
            // Nothing is below 0 here, so that cutting off is rounding down.
            let Some(i) = Self::index(at.map(|c| c as i32)) else {
                return;
            };
            let known = self.cells[i] & !cell::BROKEN;
            if known != cell::AIR {
                let resistance = f32::from(known - 1) / 10.0;
                power -= (resistance + 0.3) * 0.3;
                if known == cell::STRONGEST {
                    return;
                }
                if power > 0.0 {
                    self.cells[i] |= cell::BROKEN;
                }
            }
            for (at, step) in at.iter_mut().zip(step) {
                *at += step;
            }
            power -= LOSS;
        }
    }

    fn is_broken(&self, i: usize) -> bool {
        self.cells[i] & cell::BROKEN != 0
    }

    /// Whether anything beside a broken block is still there.
    fn is_at_edge(&self, i: usize) -> bool {
        let (i, side) = (i as i32, SIDE);
        let [x, y, z] = [i % side, i / side / side, i / side % side];
        let around = [
            [x + 1, y, z],
            [x - 1, y, z],
            [x, y + 1, z],
            [x, y - 1, z],
            [x, y, z + 1],
            [x, y, z - 1],
        ];
        around.into_iter().any(|at| {
            Self::index(at).is_none_or(|i| !self.is_broken(i) && self.cells[i] != cell::AIR)
        })
    }
}

impl Default for Blast {
    fn default() -> Self {
        Self::new()
    }
}

/// How much of a ray a block holds.
fn hold(state: u16) -> u8 {
    if matches!(state, AIR | CAVE_AIR | VOID_AIR) {
        return cell::AIR;
    }
    match Block::of(state).resistance {
        _ if is_wet(state) => cell::STRONGEST,
        resistance => (resistance.saturating_add(1)).min(cell::STRONGEST),
    }
}

/// Items that pop out of a hole, the same ones together.
struct Loot {
    stacks: [(Stack, Pos); 8],
}

impl Loot {
    const MOST: u8 = 16;

    fn add(&mut self, at: Pos, stack: Stack) {
        let place = self.stacks.iter_mut().find(|(other, _)| {
            other.is_empty() || other.is_like(stack) && other.count + stack.count <= Self::MOST
        });
        // What has no space is lost, like most of it.
        if let Some((other, place)) = place {
            if other.is_empty() {
                (*other, *place) = (stack, at);
            } else {
                other.count += stack.count;
            }
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets something explode, which hurts everyone around. The blocks follow in the next ticks.
    /// Call this only if no other explosion is going on.
    #[inline(never)]
    pub(crate) fn explode(&mut self, strength: f32, foe: &Foe) -> Result<(), Failed> {
        let middle = foe.at;
        self.blast.step = Step::Look;
        self.blast.middle = middle;
        self.blast.strength = strength;
        self.news.publish(None, |p| {
            p.varint(EXPLODE);
            middle.exact().iter().for_each(|&c| p.f64(c));
            p.f32(strength);
            p.i32(100); // about as many blocks as usual
            p.bool(false); // players learn in another packet where it throws them
            p.varint(PARTICLE_EXPLOSION);
            p.varint(SOUND_GENERIC_EXPLODE + 1);
            // What flies away from the blocks: the size, the speed, and how often.
            p.varint(2);
            for (particle, size) in [(PARTICLE_POOF, 0.5), (PARTICLE_SMOKE, 1.0)] {
                p.varint(particle);
                p.f32(size);
                p.f32(1.0);
                p.varint(1);
            }
            p.bool(true); // with the sound
        });
        let mut result = Ok(());
        for target in Target::all() {
            result = result.and(self.blow(target, strength, foe));
        }
        result
    }

    /// Lets an explosion hurt someone, and throws them back.
    fn blow(&mut self, target: Target, strength: f32, foe: &Foe) -> Result<(), Failed> {
        let reach = 2.0 * strength;
        let Some((spot, size)) = self.place_of(target) else {
            return Ok(());
        };
        let away = root(foe.at.square_to(&spot)) / reach;
        if away > 1.0 || self.id_of(target) == Some(foe.id) {
            return Ok(());
        }
        let seen = self.share_in_sight(&foe.at, &spot, size);
        let force = (1.0 - away) * seen;
        let amount = (force * force + force) / 2.0 * 7.0 * reach + 1.0;
        let mut head = spot;
        head.rise(size.height * 0.9);
        let way = foe.at.to(&head);
        let long = root(way.iter().map(|c| c * c).sum()).max(0.01);
        let push = way.map(|c| c / long * force);
        match target {
            Target::Player(slot) => {
                let felt = self.hurt(slot, Cause::Explosion, amount, Some(foe));
                if let Some(player) = &mut self.players[slot]
                    && !player.flying
                {
                    let from = Turn::along(-way[0], -way[2]);
                    player.stance.impact = Some(Impact {
                        speed: push,
                        tilt: felt.then(|| from.in_degrees() + 90.0 - player.yaw),
                    });
                }
            }
            Target::Mob(i) => {
                let act = |game: &mut Self, mob: &mut Mob| {
                    for (speed, push) in mob.motion.speed.iter_mut().zip(push) {
                        *speed += push;
                    }
                    mob.motion.on_ground = false;
                    game.wound(mob, amount, DAMAGE_PLAYER_EXPLOSION, Some(foe))
                };
                self.with_mob(i, act).unwrap_or(Ok(false))?;
            }
        }
        Ok(())
    }

    /// How much of someone an explosion reaches without a block in between.
    fn share_in_sight(&mut self, from: &Spot, feet: &Spot, size: Size) -> f32 {
        let across = 1.0 / (4.0 * size.half + 1.0);
        let up = 1.0 / (2.0 * size.height + 1.0);
        let count = |step: f32| floor(1.0 / step);
        // The points along X and Z are in the middle of the space, but not those along Y.
        let border = (1.0 - count(across) as f32 * across) / 2.0;
        let base = from.to(feet);
        let (mut all, mut free) = (0, 0);
        for x in 0..=count(across) {
            for y in 0..=count(up) {
                for z in 0..=count(across) {
                    let side = |i: i32| (border + i as f32 * across - 0.5) * 2.0 * size.half;
                    let to = [
                        base[0] + side(x),
                        base[1] + y as f32 * up * size.height,
                        base[2] + side(z),
                    ];
                    all += 1;
                    free += i32::from(sight::first_block(&mut self.world, from, to).is_none());
                }
            }
        }
        free as f32 / all as f32
    }

    /// Goes on with an explosion.
    #[inline(never)]
    pub(crate) fn go_on_exploding(&mut self) -> Result<(), Failed> {
        /// More than half of these numbers don't stand for a ray.
        const RAYS: u16 = 16 * 16 * 16;
        const RAYS_AT_ONCE: u16 = RAYS / 2;
        /// As many as fit into a [`Grid`].
        const LAYERS: u8 = 6;
        let step = self.blast.step;
        let mut result = Ok(());
        self.blast.step = match step {
            Step::Rest => return Ok(()),
            Step::Look => match self.blast.look(&mut self.world) {
                Ok(()) => Step::Rays(0),
                Err(failed) => {
                    result = Err(failed);
                    Step::Rest
                }
            },
            Step::Rays(first) => {
                for number in first..first + RAYS_AT_ONCE {
                    let luck = self.random.below(1000) as f32 / 1000.0;
                    self.blast.ray(number, luck);
                }
                match first + RAYS_AT_ONCE {
                    RAYS => Step::Clear(0),
                    next => Step::Rays(next),
                }
            }
            Step::Clear(first) => {
                let last = (first + LAYERS).min(SIDE as u8);
                result = self.clear_layers(first.into(), last.into());
                match i32::from(last) {
                    SIDE => Step::Settle(0),
                    _ => Step::Clear(last),
                }
            }
            Step::Settle(first) => match self.settle_from(first.into()) {
                Ok(Some(next)) => Step::Settle(next as u16),
                Ok(None) => Step::Rest,
                Err(failed) => {
                    result = Err(failed);
                    Step::Rest
                }
            },
        };
        result
    }

    /// Takes away the broken blocks in some layers, all at once.
    #[inline(never)]
    fn clear_layers(&mut self, first: i32, last: i32) -> Result<(), Failed> {
        let corner = self.blast.corner();
        let corner = Pos {
            y: corner.y + first,
            ..corner
        };
        let mut grid = Grid::new(corner, [SIDE, last - first, SIDE]);
        let mut loot = Loot {
            stacks: [(Stack::default(), corner); _],
        };
        let mut result = Ok(());
        let layer = (SIDE * SIDE) as usize;
        for i in first as usize * layer..last as usize * layer {
            if !self.blast.is_broken(i) {
                continue;
            }
            let at = self.blast.at(i);
            let state = self.world.block(at);
            if hold(state) == cell::AIR {
                continue;
            }
            // About as much gets lost as in the original.
            let survives = self.random.below(100) as f32 * self.blast.strength < 100.0;
            if survives {
                mining::leftovers(state, 0, &mut self.random, |stack| loot.add(at, stack));
            }
            let has_partner = [Property::Tall, Property::Part, Property::Chest];
            let has_partner = has_partner.map(|p| Block::of(state).get(state, p).is_some());
            if has_partner.contains(&true) || Self::holds_things(state) {
                let mut draft = Draft::new(&mut self.world);
                draft.remove(at);
                let changes = draft.finish();
                self.drop_all(&changes, Some(at), 0);
                result = result.and(self.apply(&changes));
            } else {
                grid.set(at, 1);
            }
        }
        self.world.fill(&grid, &[AIR])?;
        self.show_all(&grid, &[AIR]);
        for (at, _) in grid.iter() {
            self.pile.wake(at);
            self.mobs.wake(at);
        }
        for (stack, at) in loot.stacks {
            if !stack.is_empty() {
                self.drop_from(at, stack);
            }
        }
        result
    }

    /// Lets things fall, flow and break around the hole, as far as there is time in this tick.
    /// Returns where to go on.
    #[inline(never)]
    fn settle_from(&mut self, first: usize) -> Result<Option<usize>, Failed> {
        /// About 3 ms on the ESP32.
        const EFFORT: u32 = 300;
        let begin = self.world.effort();
        for i in first..CELLS {
            if !self.blast.is_broken(i) || !self.blast.is_at_edge(i) {
                continue;
            }
            if self.world.effort().wrapping_sub(begin) > EFFORT {
                return Ok(Some(i));
            }
            let at = self.blast.at(i);
            let state = self.world.block(at);
            self.reveal_ores(at)?;
            let mut draft = Draft::new(&mut self.world);
            draft.put(at, state);
            let changes = draft.finish();
            self.drop_all(&changes, Some(at), 0);
            self.apply(&changes)?;
        }
        Ok(None)
    }

    /// Whether a block has contents that spill out when it breaks.
    fn holds_things(state: u16) -> bool {
        Kind::of(state).is_some_and(Kind::spills) || is_sign(state) || is_campfire(state)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// How many blocks break when everything around is made of the same, and the middle is at the
    /// height of the ground.
    fn hole(state: u16) -> usize {
        let mut blast = Blast::new();
        blast.strength = CREEPER;
        for i in 0..CELLS {
            if blast.at(i).y < 0 {
                blast.cells[i] = hold(state);
            }
        }
        for number in 0..16 * 16 * 16 {
            blast.ray(number, 0.5);
        }
        (0..CELLS).filter(|&i| blast.is_broken(i)).count()
    }

    #[test]
    fn weak_blocks_break_more_easily() {
        let [sand, dirt, planks, stone, obsidian] =
            [SAND, DIRT, OAK_PLANKS, STONE, OBSIDIAN].map(hole);
        std::println!("sand {sand}, dirt {dirt}, planks {planks}, stone {stone}");
        assert!(sand >= dirt && dirt > planks && planks > stone);
        assert!((20..45).contains(&dirt) && (1..5).contains(&stone));
        assert_eq!(obsidian, 0);
        assert_eq!(hole(WATER), 0, "water holds everything");
    }
}

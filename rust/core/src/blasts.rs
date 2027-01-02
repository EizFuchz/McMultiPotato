//! Explosions.
//!
//! The rules are those of the original game: many rays go out from the middle, and each of them
//! breaks blocks until these have used up its strength. That takes far too long for one tick, so
//! everyone nearby is hurt right away, and the blocks disappear over the next few ticks.

use crate::{
    blocks::{Block, Blocks, Draft, Need, Pos, Property, Rule, flags, is_sign, is_wet},
    boats,
    body::Cause,
    bytes::Put,
    campfires::is_campfire,
    containers::Kind,
    edits::{Failed, Flash},
    experience::points_in,
    falling::is_loose,
    fighting::{Foe, Impact, Target, Who},
    game::Game,
    generated::ids::{block::*, packet::play::clientbound::EXPLODE, registry::*},
    inventory::Stack,
    items::Item,
    math::{Turn, floor, root},
    mining::{self, Breaker},
    mobs::Mob,
    sight,
    tnt::{self, is_tnt},
    walking::{Size, Spot},
    world::{Grid, PILLAR, World, chunks, pos_of},
};

/// Blocks further away than this from the middle always stay.
const REACH: i32 = 6;
const SIDE: i32 = 2 * REACH + 1;
pub(crate) const CELLS: usize = (SIDE * SIDE * SIDE) as usize;
/// The strength of a creeper's explosion. That of TNT is 4. More can reach further than [`REACH`],
/// but only through air and very soft blocks.
pub(crate) const CREEPER: f32 = 3.0;

/// What is known about a block: 0 for air, or 1 more than the place of its resistance in
/// [`RESISTANCES`]. Two other bits tell more.
mod cell {
    pub const AIR: u8 = 0;
    pub const UNKNOWN: u8 = 30;
    /// It stops all rays.
    pub const STRONGEST: u8 = 31;
    pub const LEVEL: u8 = 31;
    /// It doesn't care about what is beside it.
    pub const QUIET: u8 = 32;
    /// It breaks.
    pub const BROKEN: u8 = 128;
}

/// How much of an explosion blocks can hold, in tenths. What holds more never breaks.
const RESISTANCES: [u8; 25] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 14, 15, 18, 20, 25, 28, 30, 35, 40, 42, 48, 50, 60, 90, 100,
];
/// How much power each of them takes from a ray at each step.
const LOSSES: [f32; RESISTANCES.len()] = {
    let mut losses = [0.0; RESISTANCES.len()];
    let mut i = 0;
    while i < losses.len() {
        losses[i] = (RESISTANCES[i] as f32 / 10.0 + 0.3) * 0.3;
        i += 1;
    }
    losses
};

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
    /// The number of the entity that is to blame, or 0.
    pub(crate) by: u16,
    cells: [u8; CELLS],
}

impl Blast {
    pub const fn new() -> Self {
        Self {
            step: Step::Rest,
            middle: Spot {
                cell: Pos { x: 0, y: 0, z: 0 },
                part: [0.0; _],
            },
            strength: 0.0,
            by: 0,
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
        let heights = corner.y..=corner.y + SIDE - 1;
        for chunk in chunks(corner, [SIDE; 3]) {
            world
                .edits
                .for_each_at(chunk, heights.clone(), |position, state| {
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
        // As far as a ray without anything in its way.
        let far = self.strength * (1.3 * 0.3 / 0.225);
        for x in 0..SIDE {
            for z in 0..SIDE {
                let away = (x - REACH).pow(2) + (z - REACH).pow(2);
                if away as f32 > far * far {
                    continue; // unknown blocks stop rays
                }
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
            let level = self.cells[i] & cell::LEVEL;
            if level != cell::AIR {
                let Some(loss) = LOSSES.get(usize::from(level) - 1) else {
                    return;
                };
                power -= loss;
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

    /// Whether a block breaks beside something that stays. The second answer is whether that could
    /// react.
    fn is_at_edge(&self, i: usize) -> (bool, bool) {
        let (at_edge, reacts) = (true, true);
        if !self.is_broken(i) {
            return (false, false);
        }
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
        let known = around.map(|at| Self::index(at).map_or(cell::UNKNOWN, |i| self.cells[i]));
        let mut stays = known
            .into_iter()
            .filter(|known| known & cell::BROKEN == 0 && known & cell::LEVEL != cell::AIR);
        match stays.next() {
            None => (!at_edge, !reacts),
            Some(first) => {
                let is_loud = |known: u8| known & cell::QUIET == 0;
                (at_edge, is_loud(first) || stays.any(is_loud))
            }
        }
    }

    /// The first layer from some other one on in which something breaks.
    fn next_layer(&self, from: usize) -> Option<usize> {
        const LAYER: usize = (SIDE * SIDE) as usize;
        let mut layers = self.cells.chunks(LAYER).enumerate().skip(from);
        let breaks = |layer: &[u8]| layer.iter().any(|known| known & cell::BROKEN != 0);
        layers.find(|(_, layer)| breaks(layer)).map(|(y, _)| y)
    }
}

impl Default for Blast {
    fn default() -> Self {
        Self::new()
    }
}

fn is_air(state: u16) -> bool {
    matches!(state, AIR | CAVE_AIR | VOID_AIR)
}

/// What an explosion has to know about a block.
fn hold(state: u16) -> u8 {
    if is_air(state) {
        return cell::AIR;
    }
    let block = Block::of(state);
    let place = RESISTANCES.iter().position(|&r| r >= block.resistance);
    let level = match place {
        Some(place) if !is_wet(state) => place as u8 + 1,
        _ => cell::STRONGEST,
    };
    level | if is_quiet(block) { cell::QUIET } else { 0 }
}

/// Whether nothing happens to a block when the one beside it disappears.
fn is_quiet(block: &Block) -> bool {
    let is_whole = block.has(flags::OPAQUE) && block.rule == Rule::Plain;
    let has_one_look = || (block.properties().iter()).all(|info| info.0 == Property::Axis);
    is_whole && block.need == Need::Nothing && has_one_look() && !is_loose(block.default)
}

/// What happens to a broken block: it just disappears, it needs more, or there was nothing.
const PLAIN: u8 = 1;
const SPECIAL: u8 = 2;
const GONE: u8 = 3;

/// Items that pop out of a hole, the same ones together.
struct Loot {
    stacks: [(Stack, Pos); 8],
    /// Experience from ores, and where the last of them was.
    points: u32,
    source: Pos,
}

impl Loot {
    const MOST: u8 = 16;

    fn add(&mut self, at: Pos, stack: Stack) {
        let fits = |other: &Stack, most| other.is_like(stack) && other.count + stack.count <= most;
        let mut stacks = self.stacks.iter();
        let place = stacks.position(|(other, _)| other.is_empty() || fits(other, Self::MOST));
        // Without more space, the stacks become larger than in the original.
        let most = Item::of(stack.item).most;
        let place = place.or_else(|| self.stacks.iter().position(|(other, _)| fits(other, most)));
        let place = place.map(|place| &mut self.stacks[place]);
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

/// How much an explosion hurts someone who feels it with a force.
fn harm(force: f32, strength: f32) -> f32 {
    (force * force + force) * 7.0 * strength + 1.0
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
        self.blast.by = foe.id as u16;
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
        self.blow_things(&middle, strength);
        self.blow_boats(&middle, strength);
        if matches!(foe.who, Who::Monster(..)) && !self.clock.mob_griefing {
            self.blast.step = Step::Rest; // all blocks stay
        } else {
            result = result.and(self.blow_down(&middle, strength));
        }
        result
    }

    fn blow_boats(&mut self, middle: &Spot, strength: f32) {
        for place in 0..boats::MAX_BOATS {
            let spot = self.boats.list()[place].map(|boat| boat.spot);
            let force = spot.map_or(0.0, |spot| self.force(middle, &spot, boats::SIZE, strength));
            if force > 0.0 {
                self.hit_boat(place, harm(force, strength), false);
            }
        }
    }

    /// How strongly someone feels an explosion: from 0 to 1, or less than 0 if they are too far
    /// away.
    pub(crate) fn force(&mut self, middle: &Spot, feet: &Spot, size: Size, strength: f32) -> f32 {
        let away = root(middle.square_to(feet)) / (2.0 * strength);
        if away > 1.0 {
            return -1.0;
        }
        (1.0 - away) * self.share_in_sight(middle, feet, size)
    }

    /// Lets an explosion hurt someone, and throws them back.
    fn blow(&mut self, target: Target, strength: f32, foe: &Foe) -> Result<(), Failed> {
        let Some((spot, size)) = self.place_of(target) else {
            return Ok(());
        };
        // Only monsters are gone, but not players who lit TNT.
        let is_gone = matches!(foe.who, Who::Monster(..)) && self.id_of(target) == Some(foe.id);
        if is_gone {
            return Ok(());
        }
        let force = self.force(&foe.at, &spot, size, strength);
        if force < 0.0 {
            return Ok(());
        }
        let amount = harm(force, strength);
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
    pub(crate) fn share_in_sight(&mut self, from: &Spot, feet: &Spot, size: Size) -> f32 {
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
        const LAYERS: usize = 6;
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
                    let luck = self.random.up_to(1.0);
                    self.blast.ray(number, luck);
                }
                match first + RAYS_AT_ONCE {
                    RAYS => Step::Clear(0),
                    next => Step::Rays(next),
                }
            }
            Step::Clear(first) => match self.blast.next_layer(first.into()) {
                None => Step::Settle(0),
                Some(first) => {
                    let last = (first + LAYERS).min(SIDE as usize);
                    result = self.clear_layers(first as i32, last as i32);
                    Step::Clear(last as u8)
                }
            },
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
            points: 0,
            source: corner,
        };
        self.sort_out(&mut grid, &mut loot)?;
        let mut result = Ok(());
        for i in (first * SIDE * SIDE) as usize..(last * SIDE * SIDE) as usize {
            let at = self.blast.at(i);
            if grid.get(at) != SPECIAL {
                continue;
            }
            let state = self.world.block(at);
            if is_tnt(state) {
                if self.kindle(at) {
                    grid.set(at, PLAIN);
                } else if !self.later.is_waiting(at) {
                    self.later.wait(at, self.ticks);
                }
            } else if !is_air(state) {
                let mut draft = Draft::new(&mut self.world);
                draft.remove(at);
                let changes = draft.finish();
                self.drop_all(&changes, Some(at), Breaker::NOBODY);
                result = result.and(self.apply(&changes));
            }
        }
        grid.keep_first();
        self.world.fill(&grid, &[AIR])?;
        self.show_all(&grid, &[AIR]);
        self.pile.wake_around(grid.corner, grid.size);
        self.orbs.wake_around(grid.corner, grid.size);
        self.boats.wake_around(grid.corner, grid.size);
        self.mobs.wake_around(grid.corner, grid.size);
        for (stack, at) in loot.stacks {
            if !stack.is_empty() {
                self.drop_from(at, stack);
            }
        }
        // Like someone who breaks the blocks by hand, whoever lit the TNT gets something for them.
        let by = i32::from(self.blast.by);
        if loot.points > 0 && self.players.iter().flatten().any(|player| player.id == by) {
            let Pos { x, y, z } = loot.source;
            self.award([x, y, z].map(|c| f64::from(c) + 0.5), loot.points);
        }
        result
    }

    /// Finds out which of the broken blocks in a box just disappear, and which need more. This goes
    /// through all changes in these chunks once, because looking up each block takes much longer.
    #[inline(never)]
    fn sort_out(&mut self, grid: &mut Grid, loot: &mut Loot) -> Result<(), Failed> {
        let Self {
            world,
            blast,
            random,
            ..
        } = self;
        // About as much gets lost as in the original, which is nothing for TNT.
        let keeps_all = blast.strength >= tnt::STRENGTH;
        let (corner, size) = (blast.corner(), grid.size);
        let is_open = |grid: &Grid, at: Pos| {
            let i = Blast::index([at.x - corner.x, at.y - corner.y, at.z - corner.z]);
            i.is_some_and(|i| blast.is_broken(i)) && grid.has(at) && grid.get(at) == 0
        };
        let mut sort = |grid: &mut Grid, at: Pos, state: u16| {
            let has_partner = [Property::Tall, Property::Part, Property::Chest];
            let block = Block::of(state);
            let number = match () {
                _ if is_air(state) => GONE,
                _ if is_tnt(state) => SPECIAL,
                _ => {
                    let points = points_in(state, random);
                    if points > 0 {
                        loot.points += points;
                        loot.source = at;
                    }
                    if keeps_all || random.below(100) as f32 * blast.strength < 100.0 {
                        mining::leftovers(state, Breaker::NOBODY, random, |stack| {
                            loot.add(at, stack)
                        });
                    }
                    let is_simple = !has_partner.into_iter().any(|p| block.knows(p));
                    match is_simple && !Self::holds_things(state) {
                        true => PLAIN,
                        false => SPECIAL,
                    }
                }
            };
            grid.set(at, number);
        };
        for chunk in grid.chunks() {
            world
                .edits
                .for_each_at(chunk, grid.heights(), |position, state| {
                    let at = pos_of(chunk, position);
                    if is_open(grid, at) {
                        sort(grid, at, state);
                    }
                })?;
        }
        let Pos { x, y, z } = grid.corner;
        for (x, z) in (x..x + size[0]).flat_map(|x| (z..z + size[2]).map(move |z| (x, z))) {
            let mut pillar = None;
            for y in y..y + size[1] {
                let at = Pos { x, y, z };
                if is_open(grid, at) {
                    let pillar = pillar.get_or_insert_with(|| world.terrain.pillar(x, z));
                    sort(grid, at, pillar.block(y));
                }
            }
        }
        Ok(())
    }

    /// Lets things fall, flow and break around the hole, as far as there is time in this tick.
    /// Returns where to go on.
    #[inline(never)]
    fn settle_from(&mut self, first: usize) -> Result<Option<usize>, Failed> {
        /// About 3 ms on the ESP32.
        const EFFORT: u32 = 300;
        let begin = self.world.effort();
        for i in first..CELLS {
            let (at_edge, reacts) = self.blast.is_at_edge(i);
            if !at_edge {
                continue;
            }
            if self.world.effort().wrapping_sub(begin) > EFFORT {
                return Ok(Some(i));
            }
            let at = self.blast.at(i);
            self.reveal_ores(at)?;
            if !reacts {
                continue;
            }
            let state = self.world.block(at);
            let mut draft = Draft::new(&mut self.world);
            draft.put(at, state);
            let changes = draft.finish();
            self.drop_all(&changes, Some(at), Breaker::NOBODY);
            self.apply(&changes)?;
            self.miss_hold(at);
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
        blast.middle = Spot::on(Pos { x: 0, y: 0, z: 0 });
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
    fn every_resistance_is_known() {
        for block in &crate::generated::blocks::BLOCKS {
            let strongest = block.resistance > 100;
            assert!(strongest || RESISTANCES.contains(&block.resistance));
        }
        assert!(RESISTANCES.len() < cell::UNKNOWN.into());
        let is_quiet = |state| hold(state) & cell::QUIET != 0;
        assert!(
            [STONE, DIRT, OAK_PLANKS, OAK_LOG, TERRACOTTA]
                .into_iter()
                .all(is_quiet)
        );
        let others = [
            SAND,
            GRAVEL,
            WATER,
            GRASS_BLOCK,
            OAK_FENCE,
            TORCH,
            OAK_LEAVES,
            TNT,
            WHITE_CONCRETE_POWDER,
        ];
        assert!(!others.into_iter().any(is_quiet));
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

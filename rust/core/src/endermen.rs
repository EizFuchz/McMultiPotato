//! Endermen: they get angry at whoever looks into their eyes, are somewhere else in an instant, and
//! carry blocks around.
//!
//! The rules and numbers are those of the original game.

use crate::{
    blocks::{Block, Blocks, Direction, Pos, flags},
    edits::{Failed, Flash},
    game::Game,
    generated::ids::{
        block::{AIR, BEDROCK},
        item::CARVED_PUMPKIN,
        registry::*,
    },
    herds::Species,
    inventory::HELMET,
    math::{floor, root},
    mining::Breaker,
    mobs::{Mob, People, Person, Task},
    monsters::{HOSTILE, Hunt, mood},
    sight,
    terrain::MIN_Y,
    view,
    walking::{Matter, Motion, Spot},
};

impl Mob {
    pub(crate) fn is_enderman(&self) -> bool {
        self.species == Species::Enderman
    }
}

impl<F: Flash> Game<'_, F> {
    /// Everything that endermen do besides walking and hunting, once per tick.
    #[inline(never)]
    pub(crate) fn haunt(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        /// How long someone has to look at it, in ticks.
        const PATIENCE: u8 = 5;
        /// How often in a row it looks for its prey before it forgets it.
        const MEMORY: u32 = Hunt::MOST;
        if matches!(mob.task, Task::Hunt(_)) {
            mob.pause = mob.pause.saturating_sub(1);
        } else {
            mob.pause = 0;
            let mut others = people.iter().flatten();
            match others.find(|person| person.is_prey && self.is_stared_at(mob, person)) {
                Some(person) => {
                    mob.swell += 1;
                    mob.gaze = Some((person.slot as u8, 2));
                    mob.set_mood(mood::STARED);
                    if mob.swell >= PATIENCE {
                        mob.swell = 0;
                        mob.start_hunting(person.slot, MEMORY);
                    }
                }
                None => {
                    mob.swell = 0;
                    mob.set_mood(0);
                }
            }
        }
        // By day, they calm down after a while, and don't stay under the open sky.
        let is_restless = mob.pause == 0 && self.clock.is_sunny() && self.random.below(25) == 0;
        if is_restless && self.world.sees_sky(mob.motion.spot.cell)? {
            mob.give_up();
            self.vanish(mob);
        }
        let is_in_water = mob.motion.depth > 0.0 && !mob.motion.in_lava;
        let may_be_wet = is_in_water || self.ticks.is_multiple_of(4);
        if may_be_wet && (is_in_water || self.rains_on(mob.motion.spot.cell)?) {
            self.harm(mob, 1.0, DAMAGE_DROWN)?;
        }
        if mob.dying == 0 && self.clock.mob_griefing {
            match mob.carries {
                AIR if self.random.below(20) == 0 => self.take_block(mob)?,
                AIR => {}
                _ if self.random.below(2000) == 0 => self.put_block(mob)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether a player looks into its eyes. Nobody does so with a carved pumpkin on their head.
    pub(crate) fn is_stared_at(&mut self, mob: &Mob, person: &Person) -> bool {
        const FAR: f32 = 64.0;
        /// How exactly someone has to look, at a distance of one block.
        const EXACT: f32 = 0.025;
        let Some(player) = self.players.get(person.slot).and_then(Option::as_ref) else {
            return false;
        };
        if player.inventory.get(HELMET).item == CARVED_PUMPKIN {
            return false;
        }
        let from = Spot::new(player.eyes());
        let look = view::direction(player.yaw, player.pitch);
        let mut eyes = mob.motion.spot;
        eyes.rise(mob.eyes());
        let way = from.to(&eyes);
        let away = root(way.iter().map(|c| c * c).sum()).max(0.01);
        let along: f32 = way.iter().zip(look).map(|(way, look)| way * look).sum();
        away < FAR
            && along / away > 1.0 - EXACT / away
            && sight::first_block(&mut self.world, &from, way).is_none()
    }

    /// How endermen hunt: they stand still while their prey looks at them, and come closer in an
    /// instant when it is far away. Returns whether it goes on like other monsters.
    pub(crate) fn stalk(&mut self, mob: &mut Mob, person: &Person) -> bool {
        const CALMS: u16 = 600;
        const CLOSE: f32 = 4.0 * 4.0;
        const FAR: f32 = 16.0 * 16.0;
        const SOON: u8 = 30;
        if !mob.is_in(mood::ATTACKS) {
            mob.pause = CALMS;
        }
        mob.set_mood(mood::ATTACKS | mood::STARED);
        let away = mob.motion.spot.square_to(&person.spot);
        if self.is_stared_at(mob, person) {
            mob.swell = 0;
            if away < CLOSE {
                self.vanish(mob);
            }
            if away <= FAR {
                mob.stop();
                return false;
            }
        } else if away > FAR {
            mob.swell += 1;
            if mob.swell >= SOON && self.appear_near(mob, person) {
                mob.swell = 0;
            }
            mob.swell = mob.swell.min(SOON);
        }
        true
    }

    /// Lets an enderman appear somewhere else. Returns whether there was a place.
    pub(crate) fn vanish(&mut self, mob: &mut Mob) -> bool {
        const FAR: f32 = 64.0;
        let mut to = mob.motion.spot;
        to.shift([(); 2].map(|()| self.random.up_to(FAR) - FAR / 2.0));
        to.cell.y += self.random.below(FAR as u32) as i32 - FAR as i32 / 2;
        self.appear_at(mob, to)
    }

    /// Lets an enderman avoid something that flies at it.
    #[inline(never)]
    pub(crate) fn dodge(&mut self, mob: &mut Mob) {
        const TRIES: u32 = 64;
        let _ = (0..TRIES).any(|_| self.vanish(mob));
    }

    /// Lets an enderman appear 16 blocks closer to its prey, more or less.
    fn appear_near(&mut self, mob: &mut Mob, person: &Person) -> bool {
        const STEP: f32 = 16.0;
        let mut middle = mob.motion.spot;
        middle.rise(mob.size().height / 2.0);
        let mut eyes = person.spot;
        eyes.rise(person.size.height * 0.9);
        let [x, y, z] = middle.to(&eyes);
        let scale = STEP / root(x * x + y * y + z * z).max(1.0);
        let mut aside = || self.random.up_to(8.0) - 4.0;
        let mut to = mob.motion.spot;
        to.shift([x * scale + aside(), z * scale + aside()]);
        to.cell.y += floor(y * scale) + self.random.below(16) as i32 - 8;
        self.appear_at(mob, to)
    }

    /// Lets an enderman appear on the ground below a place, if there is enough space for it.
    #[inline(never)]
    fn appear_at(&mut self, mob: &mut Mob, mut to: Spot) -> bool {
        const DEEPEST: i32 = 64;
        const EFFECT: i32 = 2018;
        const MOST: i32 = 127;
        let lowest = (to.cell.y - DEEPEST).max(MIN_Y);
        let below = loop {
            let below = to.cell.next(Direction::Down);
            if to.cell.y <= lowest {
                return false;
            }
            if self.world.footing(below).height() > 0 {
                break below;
            }
            to.cell = below;
        };
        to.part[1] = 0.0;
        let is_bad = self.world.footing(below).matter() == Matter::Harmful
            || self.world.block(below) == BEDROCK;
        let motion = Motion::new(to);
        if is_bad || !motion.has_space(&mut self.world, mob.size()) {
            return false;
        }
        let mut cells = (0..3).map(|up| Pos {
            y: to.cell.y + up,
            ..to.cell
        });
        if cells.any(|at| self.world.footing(at).is_wet()) {
            return false;
        }
        let from = mob.motion.spot;
        mob.motion = motion;
        mob.stop();
        mob.wake();
        let part = |new: i32, old: i32| (new - old).clamp(-MOST, MOST) + MOST;
        let way = part(to.cell.x, from.cell.x) << 16
            | part(to.cell.y, from.cell.y) << 8
            | part(to.cell.z, from.cell.z);
        self.event(None, EFFECT, from.cell, way);
        for at in [from, to] {
            self.play(SOUND_ENDERMAN_TELEPORT, HOSTILE, at.exact(), 1.0, 1.0);
        }
        true
    }

    /// A random place beside an enderman, up to this far away, and not higher than `height`.
    fn reached_by(&mut self, mob: &Mob, far: f32, height: u32) -> Pos {
        let mut spot = mob.motion.spot;
        spot.shift([(); 2].map(|()| self.random.up_to(2.0 * far) - far));
        spot.cell.y += self.random.below(height) as i32;
        spot.cell
    }

    /// Lets an enderman take a block that it sees, if it likes what it has picked.
    #[inline(never)]
    fn take_block(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        let at = self.reached_by(mob, 2.0, 3);
        let state = self.world.block(at);
        if !at.is_in_world() || !Block::of(state).has(flags::CARRIED) {
            return Ok(());
        }
        let middle = |at: Pos| {
            let mut spot = Spot::on(at);
            spot.rise(0.5);
            spot
        };
        let from = middle(Pos {
            y: at.y,
            ..mob.motion.spot.cell
        });
        let way = from.to(&middle(at));
        let first = sight::first_block(&mut self.world, &from, way);
        if first.is_some_and(|(_, first)| first != at) {
            return Ok(());
        }
        mob.carries = Block::of(state).default;
        mob.change_looks();
        let changes = self.plan(|draft| draft.remove(at));
        self.drop_all(&changes, Some(at), Breaker::NOBODY);
        self.apply(&changes)
    }

    /// Lets an enderman put down what it carries, if that can stay there.
    #[inline(never)]
    fn put_block(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        let at = self.reached_by(mob, 1.0, 2);
        let below = self.world.block(at.next(Direction::Down));
        let is_good = at.is_in_world()
            && self.world.block(at) == AIR
            && below != BEDROCK
            && Block::of(below).has(flags::FULL);
        if !is_good || self.is_someone_in(at) {
            return Ok(());
        }
        let carries = mob.carries;
        let changes = self.plan(|draft| draft.put(at, carries));
        let mut now = changes.iter().filter(|(place, _)| *place == at);
        if !now.any(|(_, state)| Block::of(state).is(Block::of(carries))) {
            return Ok(());
        }
        mob.carries = AIR;
        mob.change_looks();
        self.apply(&changes)?;
        self.assemble(at)
    }

    /// Whether a player, an animal or a monster is where a block would be.
    fn is_someone_in(&self, at: Pos) -> bool {
        let is_in = |mob: &Mob| {
            let [x, y, z] = Spot::on(at).to(&mob.motion.spot);
            let size = mob.size();
            x.abs().max(z.abs()) < 0.5 + size.half && y < 1.0 && y > -size.height
        };
        let mut players = self.players.iter().flatten();
        players.any(|player| player.is_in(at)) || self.mobs.list().iter().flatten().any(is_in)
    }
}

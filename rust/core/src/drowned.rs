//! Drowned: zombies of the sea. They swim after players in the water, walk on its ground otherwise,
//! and come on land at night. Some throw tridents. Zombies that stay under water turn into them.
//!
//! The rules and numbers are those of the original game.

use crate::{
    blocks::{Direction, Pos},
    edits::{Failed, Flash},
    game::Game,
    generated::ids::registry::SOUND_DROWNED_SHOOT,
    herds::Species,
    math::{Turn, root},
    mobs::{Mob, People, Person, Task},
    monsters::{HOSTILE, Hunt, mood},
    shots::Kind,
    terrain::WATER_Y,
    walking::Drive,
};

/// For how long the head of a zombie is under water until it begins to shake, in units of
/// [`SOAKS`] ticks, and until it is something else.
pub(crate) const SHAKES: u8 = 60;
const DONE: u8 = 90;
/// How often [`Game::drown`] has to be called, in ticks.
pub(crate) const SOAKS: u32 = 10;

impl<F: Flash> Game<'_, F> {
    /// Whether someone is in the water. Nobody is who sits in a boat.
    fn is_in_water(&mut self, person: &Person) -> bool {
        let player = self.players.get(person.slot).and_then(Option::as_ref);
        let sits = player.is_some_and(|player| player.seat.is_some());
        !sits && self.world.footing(person.spot.cell).is_wet()
    }

    /// Whether a monster attacks someone at all: drowned don't by day, except in the water.
    pub(crate) fn is_fair_game(&mut self, mob: &Mob, person: &Person) -> bool {
        mob.species != Species::Drowned || self.clock.is_dark() || self.is_in_water(person)
    }

    /// Lets one tick pass for a drowned in the water. It swims if there is someone in the water to
    /// reach, or to get to the surface at night. Otherwise, it walks on the ground.
    #[inline(never)]
    pub(crate) fn dive(&mut self, mob: &mut Mob, people: &People) {
        const DRAG: f32 = 0.9;
        const SINKS: f32 = 0.008;
        const RISES: f32 = 0.002;
        /// At night, they swim up if they are deeper than this.
        const DEEP: i32 = WATER_Y - 1;
        let spot = mob.motion.spot;
        let prey = match mob.task {
            Task::Hunt(hunt) => self.hunted(people, hunt.slot),
            _ => None,
        };
        let goal = match prey {
            _ if mob.dying > 0 => None,
            Some(person) => self.is_in_water(&person).then_some(person.spot),
            None => {
                let mut above = spot;
                above.rise(1.0);
                (self.clock.is_dark() && spot.cell.y < DEEP).then_some(above)
            }
        };
        let mut eyes = spot;
        eyes.rise(mob.eyes());
        let is_under = self.world.footing(eyes.cell).is_wet();
        mob.swims(goal.is_some() && is_under);
        let Some(goal) = goal else {
            if !mob.motion.on_ground {
                mob.motion.speed[1] -= SINKS;
            }
            mob.travel(&mut self.world, false, None);
            return;
        };
        let size = mob.size();
        let [x, y, z] = spot.to(&goal);
        let pace = mob.walking_pace();
        let mut drive = Drive::default();
        let speed = &mut mob.motion.speed;
        if y > 0.0 {
            speed[1] += RISES;
        }
        if prey.is_none() || mob.is_going() {
            let far = root(x * x + y * y + z * z).max(0.01);
            // They look at a place on the way that is not further away than a block.
            let near = pace / far.max(1.0);
            let speed = &mut mob.motion.speed;
            speed[0] += x * near * 0.005;
            speed[1] += y / far * pace * 0.1;
            speed[2] += z * near * 0.005;
            if prey.is_some() {
                let way = Turn::along(x, z);
                mob.turn_to(way, 90.0);
                (drive.way, drive.speed) = (way.way(), pace);
            }
        }
        if !is_under {
            mob.motion.go(&mut self.world, size, &drive);
            return;
        }
        const PUSH: f32 = 0.01;
        const CLIMBS: f32 = 0.1;
        let speed = &mut mob.motion.speed;
        speed[0] += drive.way[0] * drive.speed * PUSH;
        speed[2] += drive.way[1] * drive.speed * PUSH;
        let is_blocked = mob.motion.travel(&mut self.world, size, false);
        mob.motion.speed = mob.motion.speed.map(|speed| speed * DRAG);
        if is_blocked {
            // Over whatever is in the way.
            mob.motion.speed[1] = mob.motion.speed[1].max(CLIMBS);
        }
        mob.motion.fluid(&mut self.world);
    }

    /// Whether a drowned would rather be somewhere else: by day in the water, and on land at night.
    pub(crate) fn is_out_of_place(&mut self, mob: &Mob) -> bool {
        const TRIED: u32 = 5;
        /// The same when it looks for a beach, every ten seconds or so.
        const RARELY: u32 = 150;
        if mob.species != Species::Drowned {
            return false;
        }
        match (self.clock.is_dark(), mob.motion.depth > 0.0) {
            (false, false) => self.random.below(TRIED) == 0,
            (true, true) => mob.motion.spot.cell.y >= WATER_Y - 2 && self.random.below(RARELY) == 0,
            _ => false,
        }
    }

    /// Where a drowned goes that has nobody to hunt.
    pub(crate) fn place_for_drowned(&mut self, mob: &Mob) -> Option<Pos> {
        const TRIES: u32 = 10;
        let from = mob.motion.spot.cell;
        let (is_wet, is_dark) = (mob.motion.depth > 0.0, self.clock.is_dark());
        for _ in 0..TRIES {
            let mut some =
                |least: i32, most: i32| least + self.random.below((most - least + 1) as u32) as i32;
            let (x, z) = (from.x + some(-10, 10), from.z + some(-10, 10));
            let y = from.y + if is_wet { some(-2, 2) } else { some(-8, 2) };
            let at = Pos { x, y, z };
            let is_good = match is_wet {
                // A beach.
                true if is_dark && from.y >= WATER_Y - 2 => self.can_stand(at),
                true => self.world.footing(at).is_wet(),
                false => !is_dark && self.world.footing(at).is_wet(),
            };
            if is_good {
                return Some(at);
            }
        }
        match is_wet || !is_dark {
            true => None,
            false => self.random_place(from, 10, 7),
        }
    }

    /// How drowned with a trident attack: they stay where they are and throw it again and again.
    pub(crate) fn lob(&mut self, mob: &mut Mob, hunt: &mut Hunt, person: &Person) {
        const NEAR: f32 = 10.0 * 10.0;
        const ENOUGH: i8 = 5;
        const PAUSE: u8 = 40;
        const SPEED: f32 = 1.6;
        hunt.watched = match hunt.sees {
            true => hunt.watched.saturating_add(1),
            false => 0,
        };
        let away = mob.motion.spot.square_to(&person.spot);
        if away > NEAR || hunt.watched < ENOUGH {
            self.chase(mob, hunt, person);
        } else {
            mob.stop();
        }
        mob.set_mood(mood::ATTACKS | mood::DRAWS);
        hunt.draws += 1;
        if hunt.draws < PAUSE {
            return;
        }
        hunt.draws = 0;
        if hunt.sees {
            let shot = self.aim_at(mob, person, Kind::TRIDENT, SPEED);
            self.shoot(shot);
            let pitch = 1.0 / (0.8 + self.random.up_to(0.4));
            let at = mob.motion.spot.exact();
            self.play(SOUND_DROWNED_SHOOT, HOSTILE, at, 1.0, pitch);
        }
    }

    /// Lets a zombie whose head is under water for long turn into a drowned, and a husk into a
    /// zombie. It goes on even if it leaves the water before.
    #[inline(never)]
    pub(crate) fn drown(&mut self, mob: &mut Mob) {
        const TO_DROWNED: i32 = 1040;
        const TO_ZOMBIE: i32 = 1041;
        let (species, event) = match mob.species {
            Species::Zombie => (Species::Drowned, TO_DROWNED),
            Species::Husk => (Species::Zombie, TO_ZOMBIE),
            _ => return,
        };
        if mob.soaked < SHAKES {
            let mut eyes = mob.motion.spot;
            eyes.rise(mob.eyes());
            let is_under = self.world.footing(eyes.cell).is_wet();
            mob.soaked = if is_under { mob.soaked + 1 } else { 0 };
            if mob.soaked == SHAKES {
                mob.change_looks();
            }
            return;
        }
        mob.soaked += 1;
        if mob.soaked < DONE {
            return;
        }
        self.event(None, event, mob.motion.spot.cell, 0);
        mob.give_up();
        (mob.species, mob.soaked, mob.credit) = (species, 0, 0);
        mob.health = species.traits().health;
        if species == Species::Drowned {
            (mob.gear.breaks_doors, mob.friends) = (false, 0);
        }
        // For clients, it is someone else.
        mob.id = self.new_id() as u16;
    }

    /// Picks a place above the ground of the sea where a drowned might appear.
    pub(crate) fn deep_place(&mut self, x: i32, z: i32, ground: i32) -> Option<Pos> {
        /// The others don't lead to one.
        const OFTEN: u32 = 3;
        const HIGHEST: i32 = WATER_Y - 5;
        let heights = (HIGHEST - ground) as u32;
        if ground >= HIGHEST || self.random.below(OFTEN) > 0 {
            return None;
        }
        let y = ground + 1 + self.random.below(heights) as i32;
        Some(Pos { x, y, z })
    }

    /// Whether a drowned can appear in some place in the water. The deeper it is, the darker.
    pub(crate) fn is_murky(&mut self, at: Pos) -> Result<bool, Failed> {
        const ANY: u8 = 1;
        let depth = (WATER_Y + 1 - at.y).clamp(0, 15) as u8;
        let from_sky = 15 - depth;
        let sky = self.clock.sky_for_monsters().saturating_sub(depth);
        if u32::from(from_sky) > self.random.below(32) || u32::from(sky) > self.random.below(8) {
            return Ok(false);
        }
        let around = [at, at.next(Direction::Down), at.next(Direction::Up)];
        let is_wet = (around.into_iter()).all(|at| self.world.footing(at).is_wet());
        Ok(is_wet && !self.world.is_near_light(at, ANY)?)
    }
}

// Half a minute, and a quarter of one.
const _: () = assert!(SHAKES as u32 * SOAKS == 600 && DONE as u32 * SOAKS == 900);

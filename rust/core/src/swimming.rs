//! Fish and squid.
//!
//! Like monsters, they appear near players and vanish far away from them, and nothing about them is
//! stored. They share the places in the list with the animals.

use crate::{
    blocks::{Blocks, Direction, Pos},
    bytes::Put,
    edits::{Failed, Flash},
    fighting::PLAYERS,
    game::{Game, MAX_PLAYERS, Mode},
    generated::feats::HUSBANDRY_TACTICAL_FISHING,
    generated::ids::{
        block::WATER,
        item::{COD_BUCKET, SALMON_BUCKET, WATER_BUCKET},
        packet::play::clientbound::SET_ENTITY_MOTION,
        registry::{
            DAMAGE_DROWN, PARTICLE_SQUID_INK, SOUND_BUCKET_FILL_FISH, SOUND_COD_FLOP,
            SOUND_SALMON_FLOP, SOUND_SQUID_SQUIRT,
        },
    },
    herds::Species,
    inventory::Stack,
    math::{Turn, root},
    mobs::{DEATH, Mob, NEUTRAL, People, Task, nearest, owner},
    others::write_speed,
    terrain::{Kind, WATER_Y},
    walking::{Drive, Matter, Spot},
};

/// The most that appear around all players together. A bigger board can have more.
const MAX_SWIMMERS: usize = 8;
/// For how long they survive outside of the water, in ticks, and the time between two times that
/// it hurts them.
pub(crate) const BREATH: u16 = 320;
const CHOKING: u16 = 20;
/// Ticks for one stroke of a squid.
const STROKE: u8 = 42;

impl Species {
    pub const SWIMMERS: [Self; 3] = [Self::Cod, Self::Salmon, Self::Squid];

    pub fn is_swimmer(self) -> bool {
        Self::SWIMMERS.contains(&self)
    }

    /// The bucket for a fish.
    fn bucket(self) -> Option<u16> {
        match self {
            Self::Cod => Some(COD_BUCKET),
            Self::Salmon => Some(SALMON_BUCKET),
            _ => None,
        }
    }

    /// The fish in a bucket.
    pub(crate) fn from_bucket(item: u16) -> Option<Self> {
        let mut all = Self::SWIMMERS.into_iter();
        all.find(|species| species.bucket() == Some(item))
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets one tick pass for a fish or a squid.
    #[inline(never)]
    pub(crate) fn swim(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        let size = mob.size();
        let is_wet = mob.motion.fluid(&mut self.world).is_some() && !mob.motion.in_lava;
        if !is_wet {
            mob.motion.go(&mut self.world, size, &Drive::default());
            return match mob.dying {
                0 => self.gasp(mob),
                _ => Ok(()),
            };
        }
        mob.pause = BREATH;
        if mob.dying == 0 {
            match mob.species {
                Species::Squid => self.pulse(mob, people),
                _ => self.dart(mob, people),
            }
        }
        if mob.motion.travel(&mut self.world, size, false) {
            mob.stop(); // there is a wall, so it goes somewhere else
        }
        if mob.species != Species::Squid {
            const DRAG: f32 = 0.9;
            mob.motion.speed = mob.motion.speed.map(|speed| speed * DRAG);
        }
        Ok(())
    }

    /// Fish jump around on land, and nobody there can breathe.
    fn gasp(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const HARM: f32 = 2.0;
        let flop = match mob.species {
            Species::Cod => SOUND_COD_FLOP,
            Species::Salmon => SOUND_SALMON_FLOP,
            _ => 0,
        };
        if mob.motion.on_ground && flop != 0 {
            let mut side = || self.random.up_to(0.1) - 0.05;
            let (x, z) = (side(), side());
            let [old_x, _, old_z] = mob.motion.speed;
            mob.motion.speed = [old_x + x, 0.4, old_z + z];
            mob.motion.on_ground = false;
            let at = mob.motion.spot.exact();
            self.play(flop, NEUTRAL, at, 1.0, 1.0);
        }
        mob.pause = mob.pause.saturating_sub(1);
        if mob.pause == 0 {
            mob.pause = CHOKING;
            return self.harm(mob, HARM, DAMAGE_DROWN);
        }
        Ok(())
    }

    /// Lets a fish swim around, with others of its kind, and away from players.
    fn dart(&mut self, mob: &mut Mob, people: &People) {
        const SHY: f32 = 8.0;
        const PACE: f32 = 0.7;
        const HURRY: f32 = 1.5;
        /// Ticks until it gives up to reach a place.
        const PATIENCE: u8 = 100;
        let danger = nearest(mob, people, SHY, |_| true).map(|person| person.spot);
        let flees = danger.is_some() || mob.fright > 0;
        if flees != (mob.task == Task::Flee) {
            mob.task = if flees { Task::Flee } else { Task::Nothing };
            mob.stop();
        }
        if !mob.is_going() && (flees || self.random.below(40) == 0) {
            self.pick_water(mob, danger);
        }
        let Some(goal) = mob.next.to(&mob.motion.spot) else {
            return;
        };
        let [x, y, z] = mob.motion.spot.to(&Spot::on(goal));
        let away = root(x * x + y * y + z * z);
        mob.tried += 1;
        if away < 1.0 || mob.tried > PATIENCE {
            mob.stop();
            return;
        }
        let pace = if flees { PACE * HURRY } else { PACE };
        let way = Turn::along(x, z);
        mob.turn_to(way, 90.0);
        mob.head = way;
        let [x, z] = way.way();
        let speed = &mut mob.motion.speed;
        speed[0] += x * pace * 0.01;
        speed[1] += y / away * pace * 0.1;
        speed[2] += z * pace * 0.01;
    }

    /// Looks for a place in the water where a fish could go. If there is a danger, it is further
    /// away from there.
    fn pick_water(&mut self, mob: &mut Mob, danger: Option<Spot>) {
        const TRIES: u32 = 10;
        const NEAR: f32 = 11.0;
        let spot = mob.motion.spot;
        // They follow the first one of their kind.
        let others = self.mobs.animals();
        let leader = others.filter(|other| {
            let is_kin = other.species == mob.species && other.id < mob.id && other.dying == 0;
            is_kin && other.motion.spot.square_to(&spot) < NEAR * NEAR
        });
        let leader = leader.min_by_key(|other| other.id);
        let leader = leader.map(|leader| leader.motion.spot.cell);
        let (from, reach) = match (danger, leader) {
            (None, Some(leader)) => (leader, [2, 1, 2]),
            _ => (spot.cell, [10, 7, 10]),
        };
        for _ in 0..TRIES {
            let [x, y, z] = reach.map(|most| self.random.below(2 * most + 1) as i32 - most as i32);
            let (x, y, z) = (from.x + x, from.y + y, from.z + z);
            let at = Pos { x, y, z };
            let is_better =
                |danger: Spot| danger.square_to(&Spot::on(at)) > danger.square_to(&spot);
            if danger.is_none_or(is_better) && self.world.footing(at).matter() == Matter::Water {
                mob.go_straight_to(at);
                return;
            }
        }
    }

    /// Lets a squid go on with a stroke. It glides after each of them.
    fn pulse(&mut self, mob: &mut Mob, people: &People) {
        const PUSH: core::ops::Range<u8> = 16..STROKE / 2;
        const DRAG: f32 = 0.9;
        const PACE: f32 = 0.2;
        const HURRY: f32 = 2.0;
        /// Clients let the arms begin again.
        const BEGINS: u8 = 19;
        let task = mob.task;
        let is_new = !matches!(task, Task::Swim { .. });
        let (mut rise, mut time) = match task {
            Task::Swim { rise, time } => (rise, time + 1),
            _ => (0, 0),
        };
        if time >= STROKE {
            time = 0;
            self.tell(mob.id, BEGINS);
        }
        let flees = mob.fright > 0;
        if is_new || time == 0 && flees || self.random.below(50) == 0 {
            let mut way = Turn(self.random.below(1 << 16) as u16);
            if flees && let Some(person) = nearest(mob, people, 10.0, |_| true) {
                let [x, _, z] = person.spot.to(&mob.motion.spot);
                way = Turn::along(x, z);
            }
            mob.turn_to(way, 180.0);
            rise = self.random.below(21) as i8 - 10;
        }
        mob.task = Task::Swim { rise, time };
        if PUSH.contains(&time) {
            let pace = if flees { PACE * HURRY } else { PACE };
            let [x, z] = mob.facing();
            mob.motion.speed = [x * pace, f32::from(rise) * 0.01, z * pace];
            if time == PUSH.start {
                // Clients turn its body into this direction.
                let speed = mob.motion.speed;
                self.news.publish(None, |p| {
                    p.varint(SET_ENTITY_MOTION);
                    p.varint(mob.id.into());
                    write_speed(speed, p);
                });
            }
        } else {
            mob.motion.speed = mob.motion.speed.map(|speed| speed * DRAG);
        }
    }

    /// Lets a squid that was hurt leave a cloud of ink.
    pub(crate) fn squirt(&mut self, mob: &Mob) {
        const COUNT: i32 = 30;
        let at = mob.motion.spot;
        self.show_particles(PARTICLE_SQUID_INK, &at, [0.1; 3], 0.1, COUNT);
        self.play(SOUND_SQUID_SQUIRT, NEUTRAL, at.exact(), 0.4, 1.0);
    }

    /// Whether a fish or a squid is still near enough to somebody.
    pub(crate) fn stays_near(&mut self, mob: &Mob) -> bool {
        const GONE: f32 = 64.0;
        const FAR: f32 = 32.0;
        const LONG: u16 = 600;
        let players = self.players.iter().flatten();
        let away = players.map(|player| mob.motion.spot.square_to(&Spot::new(player.at)));
        let away = away.fold(f32::MAX, f32::min);
        let is_bored = mob.idle > LONG && away > FAR * FAR;
        away < GONE * GONE && !(is_bored && self.random.below(80) == 0)
    }

    /// Lets fish and squid appear in the sea around players.
    #[inline(never)]
    pub(crate) fn bring_swimmers(&mut self, people: &People) {
        const EVERY: u32 = 20;
        const NEAR: i32 = 24;
        const FAR: u32 = 48;
        /// How far below the surface they appear, at most.
        const DEEP: u32 = 13;
        if !self.ticks.is_multiple_of(EVERY) {
            return;
        }
        let online = people.iter().flatten().count();
        let lucky = self.random.below(online as u32) as usize;
        let Some(&person) = people.iter().flatten().nth(lucky) else {
            return;
        };
        let swimmers = self.mobs.animals().filter(|mob| mob.species.is_swimmer());
        let own = swimmers.filter(|mob| owner(people, &mob.motion.spot) == Some(person.slot));
        let share = MAX_SWIMMERS / online;
        let mut left = share.saturating_sub(own.count());
        if left == 0 {
            return;
        }
        let mut side = || self.random.below(2 * FAR + 1) as i32 - FAR as i32;
        let (dx, dz) = (side(), side());
        let (x, z) = (person.spot.cell.x + dx, person.spot.cell.z + dz);
        let kind = self.world.terrain.column(x, z).kind;
        if dx.abs().max(dz.abs()) < NEAR || !matches!(kind, Kind::Ocean | Kind::DeepOcean) {
            return;
        }
        let y = WATER_Y - self.random.below(DEEP + 1) as i32;
        let (species, count) = match self.random.below(11) {
            0 => (Species::Squid, 1 + self.random.below(4)),
            _ => (Species::Cod, 3 + self.random.below(4)),
        };
        left = left.min(count as usize);
        for _ in 0..2 * count {
            let mut side = || self.random.below(9) as i32 - 4;
            let at = Pos {
                x: x + side(),
                y,
                z: z + side(),
            };
            let below = self.world.footing(at.next(Direction::Down)).matter();
            if below != Matter::Water || self.world.block(at.next(Direction::Up)) != WATER {
                continue;
            }
            let Some(place) = self.mobs.free().filter(|_| left > 0) else {
                return;
            };
            self.add_monster(place, species, at);
            left -= 1;
        }
    }

    /// Lets a fish or a squid come out of an egg or a bucket. Returns whether there was space.
    pub(crate) fn release_swimmer(&mut self, slot: usize, species: Species, at: Pos) -> bool {
        let place = self.mobs.free();
        if let Some(place) = place {
            self.add_monster(place, species, at);
        } else if let Some(player) = &mut self.players[slot] {
            player.hint = Some("There are as many animals as the server can handle");
        }
        place.is_some()
    }

    /// Catches a fish with a bucket of water.
    pub(crate) fn scoop(&mut self, slot: usize, hand: usize, mob: &mut Mob) {
        let Some(player) = &self.players[slot] else {
            return;
        };
        let holds_water = player.inventory.get(hand).item == WATER_BUCKET;
        let Some(full) = mob.species.bucket().filter(|_| holds_water) else {
            return;
        };
        let survival = player.mode == Mode::Survival;
        let at = mob.motion.spot.exact();
        self.play(SOUND_BUCKET_FILL_FISH, PLAYERS, at, 1.0, 1.0);
        self.with_inventory(slot, |inventory, thrown| match survival {
            true => inventory.use_up(hand, Stack::one(full), thrown),
            false => {
                inventory.add(&mut Stack::new(full.into(), 1));
            }
        });
        mob.dying = DEATH + 1; // without anyone noticing
        self.achieve(slot, HUSBANDRY_TACTICAL_FISHING);
    }
}

/// Whether a bucket has water in it, perhaps with a fish.
pub(crate) fn holds_water(item: u16) -> bool {
    item == WATER_BUCKET || Species::from_bucket(item).is_some()
}

const _: () = assert!(MAX_SWIMMERS >= MAX_PLAYERS);

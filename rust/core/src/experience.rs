//! Experience: the levels of players, and the orbs that lie around until someone takes them.

use crate::{
    blocks::{Block, Blocks, Pos},
    bytes::Put,
    edits::Flash,
    fighting::PLAYERS,
    flowing::Current,
    game::{Game, MAX_PLAYERS},
    generated::ids::{
        block::{self, CACTUS, FIRE, SOUL_FIRE},
        packet::play::clientbound,
        registry::SOUND_PLAYER_LEVELUP,
    },
    loose::{Fate, is_beside},
    mark::Mark,
    math::root,
    mining::Random,
    terrain::MIN_Y,
    walking::{Motion, Size, Spot},
    world::World,
};

/// When there are more, the ones that are next to each other become one.
pub const MAX_ORBS: usize = 16;
/// Orbs disappear after 5 minutes.
const LIFETIME: u16 = 6000;
/// How long everyone has to wait between two orbs, in ticks.
const PAUSE: u8 = 2;
/// The points that an orb can stand for. Each has a different size and colour.
const VALUES: [u16; 11] = [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3, 1];
const SIZE: Size = Size {
    half: 0.25,
    height: 0.5,
};

/// What a player has learned since the last death.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Experience {
    pub level: u16,
    /// How far it is to the next level, from 0 to just below 1.
    pub progress: f32,
    /// All the points together.
    pub total: u32,
}

impl Experience {
    /// More than anyone gets. These numbers can still be stored.
    pub const MOST_LEVELS: u16 = 40_000;
    pub const MOST_POINTS: u32 = (1 << 30) - 1;

    /// How many points lead from this level to the next one.
    fn needed(&self) -> f32 {
        let level = f32::from(self.level);
        match self.level {
            0..15 => 7.0 + level * 2.0,
            15..30 => 37.0 + (level - 15.0) * 5.0,
            _ => 112.0 + (level - 30.0) * 9.0,
        }
    }

    pub fn add(&mut self, points: u32) {
        self.total = self.total.saturating_add(points).min(Self::MOST_POINTS);
        self.progress += points as f32 / self.needed();
        while self.progress >= 1.0 && self.level < Self::MOST_LEVELS {
            let left = (self.progress - 1.0) * self.needed();
            self.level += 1;
            self.progress = left / self.needed();
        }
    }

    /// The points that lie around where someone died.
    pub fn left_behind(&self) -> u32 {
        (u32::from(self.level) * 7).min(100)
    }
}

/// The points in a block, for whoever breaks it with the right tool.
pub(crate) fn points_in(state: u16, random: &mut Random) -> u32 {
    use block::*;
    let (least, most) = match Block::of(state).default {
        COAL_ORE | DEEPSLATE_COAL_ORE => (0, 2),
        NETHER_GOLD_ORE => (0, 1),
        LAPIS_ORE | DEEPSLATE_LAPIS_ORE | NETHER_QUARTZ_ORE => (2, 5),
        REDSTONE_ORE | DEEPSLATE_REDSTONE_ORE => (1, 5),
        DIAMOND_ORE | DEEPSLATE_DIAMOND_ORE | EMERALD_ORE | DEEPSLATE_EMERALD_ORE => (3, 7),
        SCULK => (1, 1),
        SCULK_SENSOR | CALIBRATED_SCULK_SENSOR | SCULK_CATALYST | SCULK_SHRIEKER => (5, 5),
        SPAWNER => return 15 + random.below(15) + random.below(15),
        _ => return 0,
    };
    least + random.below(most - least + 1)
}

/// One or more orbs with the same number of points, which look like a single one.
#[derive(Clone, Copy, Debug)]
pub struct Orb {
    _mark: Mark,
    /// The number of the entity.
    pub id: u16,
    /// Counts up with each change the clients have to know about.
    pub revision: u8,
    pub value: u16,
    pub count: u16,
    pub spot: Spot,
    /// Blocks per tick.
    pub speed: [f32; 3],
    /// In ticks.
    age: u16,
    resting: bool,
}

/// Players who attract orbs: where their feet are.
type People = [Option<Spot>; MAX_PLAYERS];

impl Orb {
    /// Whether two orbs can become one. Most don't, so that there is still something to see.
    fn is_like(&self, id: u32, value: u16) -> bool {
        const GROUPS: u32 = 40;
        self.value == value && u32::from(self.id) % GROUPS == id % GROUPS
    }

    /// Whether a player who stands somewhere reaches it.
    fn is_near(&self, player: &Spot) -> bool {
        // Most are further away, and whole numbers are faster.
        if self.spot.cell.x.abs_diff(player.cell.x) > 2 {
            return false;
        }
        let [x, y, z] = player.to(&self.spot);
        let is_beside = x.abs().max(z.abs()) < 1.3 + SIZE.half;
        is_beside && y > -0.5 - SIZE.height && y < 1.8 + 0.5
    }

    /// The way to the player who attracts it, and how much.
    fn pull(&self, people: &People) -> Option<[f32; 3]> {
        const FAR: f32 = 8.0;
        const FORCE: f32 = 0.1;
        /// Half as high as the eyes.
        const MIDDLE: f32 = 0.81;
        let ways = people.iter().flatten().map(|feet| self.spot.to(feet));
        let square = |way: &[f32; 3]| way.iter().map(|c| c * c).sum::<f32>();
        let nearest = ways.min_by(|a, b| square(a).total_cmp(&square(b)))?;
        if square(&nearest) >= FAR * FAR {
            return None;
        }
        let way = [nearest[0], nearest[1] + MIDDLE, nearest[2]];
        let long = root(square(&way)).max(0.01);
        let force = (1.0 - long / FAR).max(0.0);
        Some(way.map(|c| c / long * force * force * FORCE))
    }

    /// Lets one tick pass.
    fn go<F: Flash>(&mut self, world: &mut World<F>, people: &People) -> Fate {
        const GRAVITY: f32 = 0.03;
        const DRAG: f32 = 0.98;
        const FRICTION: f32 = 0.6 * DRAG;
        const BOUNCE: f32 = -0.4;
        const EYES: f32 = 0.425;
        const STILL: f32 = 0.001;
        /// As long as it moves, the clients get its place after this many ticks.
        const CORRECTED: u16 = 20;
        self.age += 1;
        if self.age >= LIFETIME || self.spot.cell.y < MIN_Y - 64 {
            return Fate::Breaks;
        }
        let pull = self.pull(people);
        if self.resting && pull.is_none() {
            return Fate::Rests;
        }
        self.resting = false;
        let mut motion = Motion::new(self.spot);
        motion.speed = self.speed;
        let fluid = motion.fluid(world);
        if motion.in_lava {
            return Fate::Burns;
        }
        if let Some(at) = motion.harmful_near(world, SIZE)
            && matches!(
                Block::of(world.block(at)).default,
                FIRE | SOUL_FIRE | CACTUS
            )
        {
            return Fate::Breaks;
        }
        if let Some(Current { pull, .. }) = &fluid {
            const FORCE: f32 = 0.014;
            for (speed, way) in motion.speed.iter_mut().zip(pull) {
                *speed += way * FORCE;
            }
        }
        if motion.depth > EYES {
            const SLOWER: f32 = 0.99;
            motion.speed[0] *= SLOWER;
            motion.speed[1] = (motion.speed[1] + 0.0005).min(0.06);
            motion.speed[2] *= SLOWER;
        } else {
            motion.speed[1] -= GRAVITY;
        }
        for (speed, pull) in motion.speed.iter_mut().zip(pull.unwrap_or_default()) {
            *speed += pull;
        }
        let falls = motion.speed[1];
        motion.travel(world, SIZE, false);
        let slower = if motion.on_ground { FRICTION } else { DRAG };
        self.speed = motion.speed.map(|speed| speed * slower);
        if motion.on_ground && falls < -GRAVITY {
            self.speed[1] = falls * BOUNCE;
        }
        self.spot = motion.spot;
        let is_still = self.speed.iter().all(|speed| speed.abs() < STILL);
        if motion.on_ground && is_still && fluid.is_none() && pull.is_none() {
            self.resting = true;
            self.speed = [0.0; 3];
        }
        if self.resting || self.age.is_multiple_of(CORRECTED) {
            self.revision = self.revision.wrapping_add(1);
        }
        Fate::Moves
    }
}

/// All the orbs that lie around.
pub struct Orbs([Option<Orb>; MAX_ORBS]);

impl Default for Orbs {
    fn default() -> Self {
        Self::new()
    }
}

impl Orbs {
    pub const fn new() -> Self {
        Self([None; _])
    }

    pub fn list(&self) -> &[Option<Orb>; MAX_ORBS] {
        &self.0
    }

    pub(crate) fn remove(&mut self, place: usize) {
        self.0[place] = None;
    }

    /// Lets orbs move again next to which blocks have changed.
    pub(crate) fn wake_around(&mut self, corner: Pos, size: [i32; 3]) {
        for orb in self.0.iter_mut().flatten() {
            if orb.resting && is_beside(orb.spot.cell, corner, size, 1) {
                orb.resting = false;
            }
        }
    }

    fn add(&mut self, orb: Orb) {
        if let Some(place) = self.0.iter_mut().find(|place| place.is_none()) {
            *place = Some(orb);
            return;
        }
        // Nothing gets lost. The nearest one is worth more now.
        let far = |other: &&mut Orb| other.spot.square_to(&orb.spot);
        let others = self.0.iter_mut().flatten();
        if let Some(other) = others.min_by(|a, b| far(a).total_cmp(&far(b))) {
            let all = u32::from(other.value) * u32::from(other.count) + u32::from(orb.value);
            other.value = all.min(u16::MAX.into()) as u16;
            (other.count, other.age) = (1, 0);
            other.revision = other.revision.wrapping_add(1);
        }
    }

    /// Joins an orb with others like it that are next to it.
    fn join(&mut self, place: usize) {
        const CLOSE: f32 = 1.0;
        let Some(mut orb) = self.0[place].take() else {
            return;
        };
        for place in &mut self.0 {
            if let Some(other) = place
                && other.is_like(orb.id.into(), orb.value)
                && orb.spot.to(&other.spot).iter().all(|c| c.abs() < CLOSE)
                && let Some(count) = orb.count.checked_add(other.count)
            {
                orb.count = count;
                orb.age = orb.age.min(other.age);
                *place = None;
            }
        }
        self.0[place] = Some(orb);
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets points lie around somewhere, as several orbs.
    pub fn award(&mut self, at: [f64; 3], points: u32) {
        self.award_away(at, [0.0; 3], points);
    }

    /// The same for orbs that all go to about the same side.
    #[inline(never)]
    pub(crate) fn award_away(&mut self, at: [f64; 3], away: [f32; 3], mut points: u32) {
        let spot = Spot::new(at);
        while points > 0 {
            let value = VALUES.into_iter().find(|&value| u32::from(value) <= points);
            let value = value.unwrap_or(1);
            points -= u32::from(value);
            let group = self.random.below(40);
            let mut others = self.orbs.0.iter_mut().flatten();
            let other = others.find(|orb| {
                let [x, y, z] = spot.to(&orb.spot);
                let is_near = x.abs().max(z.abs()) < 0.75 && y > -1.0 && y < 0.5;
                is_near && orb.is_like(group, value) && orb.count < u16::MAX
            });
            match other {
                Some(other) => (other.count, other.age) = (other.count + 1, 0),
                None => self.add_orb(spot, away, value),
            }
        }
    }

    /// Lets a single orb pop out of something.
    pub fn add_orb(&mut self, mut spot: Spot, away: [f32; 3], value: u16) {
        const OUT: f32 = 0.25;
        let mut part = || self.random.up_to(1.0);
        let mut speed = [part() * 0.4 - 0.2, part() * 0.4, part() * 0.4 - 0.2];
        let same = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let long = root(same(away, away));
        if long > 0.0 {
            if same(speed, away) < 0.0 {
                speed = speed.map(|c| -c);
            }
            for (part, way) in spot.part.iter_mut().zip(away) {
                *part += way / long * OUT;
            }
            spot.settle();
        }
        let id = self.new_id() as u16;
        self.orbs.add(Orb {
            _mark: Mark::Used,
            id,
            revision: 0,
            value,
            count: 1,
            spot,
            speed,
            age: 0,
            resting: false,
        });
    }

    /// Lets some hundredths of a point lie around: all whole ones, and with some luck one more.
    pub(crate) fn award_part(&mut self, at: [f64; 3], hundredths: u16) {
        let more = self.random.below(100) < u32::from(hundredths % 100);
        self.award(at, u32::from(hundredths / 100) + u32::from(more));
    }

    /// The same for a block that was broken in some way.
    pub(crate) fn award_block(&mut self, at: Pos, state: u16) {
        let points = points_in(state, &mut self.random);
        let middle = [at.x, at.y, at.z].map(|c| f64::from(c) + 0.5);
        self.award(middle, points);
    }

    /// Lets one tick pass for all orbs.
    #[inline(never)]
    pub(crate) fn move_orbs(&mut self) {
        const JOINED: u16 = 20;
        let mut people: People = [None; MAX_PLAYERS];
        for (person, player) in people.iter_mut().zip(self.players.iter().flatten()) {
            *person = player.death.is_none().then(|| Spot::new(player.at));
        }
        for i in 0..MAX_ORBS {
            let Some(orb) = &mut self.orbs.0[i] else {
                continue;
            };
            let fate = orb.go(&mut self.world, &people);
            let (at, joins) = (orb.spot, orb.age % JOINED == 1);
            match fate {
                Fate::Breaks | Fate::Burns => self.orbs.0[i] = None,
                Fate::Moves | Fate::Rests if joins => self.orbs.join(i),
                Fate::Moves | Fate::Rests => {}
            }
            if fate == Fate::Burns {
                self.sizzle(&at);
            }
        }
    }

    /// Lets a player take an orb, if they reach one.
    #[inline(never)]
    pub(crate) fn learn(&mut self, slot: usize) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        player.orb_pause = player.orb_pause.saturating_sub(1);
        if player.orb_pause > 0 {
            return;
        }
        let feet = Spot::new(player.at);
        let mut orbs = self.orbs.0.iter_mut();
        let is_near = |place: &&mut Option<Orb>| place.is_some_and(|orb| orb.is_near(&feet));
        let Some((place, mut orb)) = orbs.find(is_near).and_then(|place| {
            let orb = (*place)?;
            Some((place, orb))
        }) else {
            return;
        };
        orb.count -= 1;
        *place = (orb.count > 0).then_some(orb);
        player.orb_pause = PAUSE;
        let id = player.id;
        self.news.publish(None, |p| {
            p.varint(clientbound::TAKE_ITEM_ENTITY);
            p.varint(orb.id.into());
            p.varint(id);
            p.varint(1);
        });
        let left = self.mend(slot, orb.value);
        if left > 0 {
            self.teach(slot, left.into());
        }
    }

    /// Gives points to a player. Everyone around hears it when it was enough for some levels.
    pub fn teach(&mut self, slot: usize, points: u32) {
        /// Not more often, in ticks.
        const FANFARE: u32 = 100;
        const EACH: u16 = 5;
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let before = player.experience.level;
        player.experience.add(points);
        let level = player.experience.level;
        let is_quiet = self.ticks.wrapping_sub(player.fanfare) <= FANFARE;
        if level / EACH == before / EACH || is_quiet {
            return;
        }
        player.fanfare = self.ticks;
        let at = player.at;
        // The first one that is reached decides.
        let reached = (before / EACH + 1) * EACH;
        let volume = f32::from(reached.min(30)) / 30.0 * 0.75;
        self.play(SOUND_PLAYER_LEVELUP, PLAYERS, at, volume, 1.0);
    }

    /// Gives a player points or whole levels.
    pub(crate) fn grant(&mut self, slot: usize, amount: u16, are_levels: bool) {
        if !are_levels {
            return self.teach(slot, amount.into());
        }
        if let Some(player) = &mut self.players[slot] {
            let level = &mut player.experience.level;
            *level = level.saturating_add(amount).min(Experience::MOST_LEVELS);
        }
    }

    /// Takes everything from a player that they have learned, and leaves some of it behind.
    pub(crate) fn unlearn(&mut self, slot: usize) {
        if let Some(player) = &mut self.players[slot] {
            let (at, lost) = (player.at, core::mem::take(&mut player.experience));
            self.award(at, lost.left_behind());
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn levels_take_as_many_points_as_in_the_original() {
        let points_to = |level: u16| {
            let mut points = 0;
            let mut own = Experience::default();
            while own.level < level {
                own.add(1);
                points += 1;
            }
            assert_eq!(own.total, points);
            points
        };
        // From the wiki's table of levels.
        let known = [
            (1, 7),
            (5, 55),
            (15, 315),
            (16, 352),
            (30, 1395),
            (31, 1507),
        ];
        for (level, points) in known {
            // The original counts in parts of a level as well, which are rounded.
            let least = points_to(level);
            assert!(
                (points..=points + 1).contains(&least),
                "level {level}: {least}"
            );
        }
        let mut own = Experience::default();
        own.add(1507 + 60);
        assert_eq!((own.level, own.total), (31, 1567));
        assert!((own.progress - 60.0 / 121.0).abs() < 0.001);
        own.add(u32::MAX);
        assert!(own.progress < 1.0 || own.level == Experience::MOST_LEVELS);
        assert_eq!(own.total, Experience::MOST_POINTS);
    }

    #[test]
    fn the_dead_leave_little_behind() {
        let level = |level| Experience {
            level,
            ..Experience::default()
        };
        let left: Vec<_> = [0, 1, 14, 15, 300].map(|l| level(l).left_behind()).into();
        assert_eq!(left, [0, 7, 98, 100, 100]);
    }

    #[test]
    fn ores_have_points() {
        let mut random = Random::new(1);
        let mut range = |state| {
            let all = (0..1000).map(|_| points_in(state, &mut random));
            all.fold((u32::MAX, 0), |(a, b), c| (a.min(c), b.max(c)))
        };
        assert_eq!(range(block::STONE), (0, 0));
        assert_eq!(range(block::IRON_ORE), (0, 0));
        assert_eq!(range(block::COAL_ORE), (0, 2));
        assert_eq!(range(block::DEEPSLATE_DIAMOND_ORE), (3, 7));
        assert_eq!(range(block::REDSTONE_ORE), (1, 5));
        assert_eq!(range(block::SPAWNER), (15, 43));
    }
}

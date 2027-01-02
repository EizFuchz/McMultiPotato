//! Goats: how they jump far, ram others, and lose their horns.
//!
//! The rules are those of the original game. They jump to places that they can't walk to, and ram
//! whoever stands still for long enough.

use crate::{
    blocks::{Block, Blocks as _, Direction, Pos},
    body::Cause,
    edits::{Failed, Flash},
    fighting::{Foe, Target, Who},
    game::{Game, MAX_PLAYERS},
    generated::ids::{
        block::{
            ACACIA_LOG, BIRCH_LOG, CHERRY_LOG, COAL_ORE, COPPER_ORE, DARK_OAK_LOG, EMERALD_ORE,
            IRON_ORE, JUNGLE_LOG, MANGROVE_LOG, OAK_LOG, PACKED_ICE, PALE_OAK_LOG, POPLAR_LOG,
            SPRUCE_LOG, STONE,
        },
        effect::{SLOWNESS, SPEED},
        item::GOAT_HORN,
        registry::{
            SOUND_GOAT_AMBIENT, SOUND_GOAT_HORN_BREAK, SOUND_GOAT_HORN_SOUND_0,
            SOUND_GOAT_LONG_JUMP, SOUND_GOAT_PREPARE_RAM, SOUND_GOAT_RAM_IMPACT,
            SOUND_GOAT_SCREAMING_AMBIENT, SOUND_GOAT_STEP,
        },
    },
    herds::Species,
    inventory::Stack,
    loose::Loose,
    math::root,
    mining::Random,
    mobs::{MAX_MOBS, Mob, NEUTRAL, Nearby, People, Person, Task, holds_food, nearest},
    walking::{Footing, Motion, Spot},
};

/// Which ones are special. That is stored where others have the colour of their wool.
pub mod looks {
    /// It has another voice, and rams others much more often.
    pub const SCREAMS: u8 = 1;
    /// These horns are missing.
    pub const NO_LEFT_HORN: u8 = 2;
    pub const NO_RIGHT_HORN: u8 = 4;
}

/// How a new goat looks.
pub(crate) fn new_looks(random: &mut Random) -> u8 {
    let mut looks = if random.below(50) == 0 {
        looks::SCREAMS
    } else {
        0
    };
    if random.below(10) == 0 {
        looks |= match random.below(2) {
            0 => looks::NO_LEFT_HORN,
            _ => looks::NO_RIGHT_HORN,
        };
    }
    looks
}

/// What a goat does that other animals don't.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deed {
    #[default]
    Nothing,
    /// Looks for a place to jump to.
    Chooses,
    /// Checks whether it could walk there.
    Asks,
    /// Looks at the place.
    Aims,
    Flies,
    /// Goes to where it can take a run-up.
    Goes,
    /// Shows that it is about to ram someone.
    Lowers,
    Runs,
}

/// The details of that.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub deed: Deed,
    /// For how many ticks it has done that.
    time: u8,
    /// Whom it wants to ram, or which angle it jumps at.
    whom: u8,
    /// How many places it has thought about, or for how many ticks it has lowered its head.
    tries: u8,
    /// Where it jumps to, or where the other one stands.
    goal: Nearby,
    /// Where it begins to run.
    from: Nearby,
}

impl Plan {
    pub(crate) const NONE: Self = Self {
        deed: Deed::Nothing,
        time: 0,
        whom: 0,
        tries: 0,
        goal: Nearby::NONE,
        from: Nearby::NONE,
    };

    fn new(deed: Deed) -> Self {
        Self { deed, ..Self::NONE }
    }
}

/// Ticks between two attempts to ram someone, and for goats that scream.
const RAMS: (u16, u16) = (600, 6000);
const SCREAMER_RAMS: (u16, u16) = (100, 300);
/// How many ticks one step of the time until the next jump is, and that time in steps.
const JUMP_STEP: u32 = 10;
const JUMPS: (u16, u16) = (60, 120);

/// The sine and cosine of the angles that it can jump at: 65 to 80 degrees.
const ANGLES: [[f32; 2]; 4] = [
    [0.906_307_8, 0.422_618_27],
    [0.939_692_6, 0.342_020_15],
    [0.965_925_8, 0.258_819_04],
    [0.984_807_7, 0.173_648_18],
];
const GRAVITY: f32 = 0.08;
/// The same as in the original, where air doesn't slow it down during the jump, but where it still
/// doesn't fly as far as the formula says.
const LOSS: f32 = 0.95;

/// A jump to some place.
struct Jump {
    /// The direction, and how far it is.
    way: [f32; 2],
    far: f32,
    /// Along that direction, and upwards, in blocks per tick.
    ahead: f32,
    up: f32,
}

impl Jump {
    /// The jump that ends this far away. `None` if it would have to be too fast.
    fn new([x, y, z]: [f32; 3], angle: usize) -> Option<Self> {
        const FASTEST: f32 = 1.5;
        let whole = root(x * x + z * z);
        // It doesn't have to get to the middle.
        let far = whole - 0.5;
        if far <= 0.0 {
            return None;
        }
        let [sin, cos] = ANGLES[angle];
        let square = far * far * GRAVITY / (2.0 * cos * (far * sin - y * cos));
        if !(0.0..=FASTEST * FASTEST).contains(&square) {
            return None;
        }
        let speed = root(square);
        Some(Self {
            way: [x / whole, z / whole],
            far,
            ahead: speed * cos,
            up: speed * sin,
        })
    }

    /// Whether nothing is in its way.
    fn is_clear<F: Flash>(&self, game: &mut Game<F>, mob: &Mob) -> bool {
        let steps = 2 * (self.far / self.ahead) as u32 + 2;
        let mut size = mob.size();
        size = Plan::curl_up(size);
        (1..steps).all(|step| {
            let ahead = self.far * step as f32 / steps as f32;
            let ticks = ahead / self.ahead;
            let mut spot = mob.motion.spot;
            spot.shift(self.way.map(|part| part * ahead));
            spot.rise(self.up * ticks - 0.5 * GRAVITY * ticks * ticks);
            Motion::new(spot).has_space(&mut game.world, size)
        })
    }
}

impl Plan {
    /// Goats make themselves smaller when they jump.
    pub(crate) fn curl_up(mut size: crate::walking::Size) -> crate::walking::Size {
        const PART: f32 = 0.7;
        size.half *= PART;
        size.height *= PART;
        size
    }
}

impl Mob {
    pub fn screams(&self) -> bool {
        self.species == Species::Goat && self.coat.colour & looks::SCREAMS != 0
    }

    pub(crate) fn is_flying(&self) -> bool {
        self.plan.deed == Deed::Flies
    }

    /// The same sound, as that goat makes it.
    pub(crate) fn bleat(&self, sound: i32) -> i32 {
        const OTHERS: i32 = SOUND_GOAT_SCREAMING_AMBIENT - SOUND_GOAT_AMBIENT;
        if self.screams() {
            sound + OTHERS
        } else {
            sound
        }
    }

    /// How much faster than normal a goat goes because of its plans.
    pub(crate) fn haste(&self) -> Option<f32> {
        match self.plan.deed {
            Deed::Nothing => None,
            Deed::Goes => Some(1.25),
            Deed::Runs => Some(3.0),
            _ => Some(0.0),
        }
    }

    /// Call this for a new one.
    pub(crate) fn rest_from_all(&mut self, random: &mut Random) {
        self.pause = between(RAMS, random);
        self.swell = between(JUMPS, random) as u8;
    }
}

fn between((least, most): (u16, u16), random: &mut Random) -> u16 {
    least + random.below(u32::from(most - least) + 1) as u16
}

/// Whether the horns of a goat break when it runs against a block.
fn is_hard(state: u16) -> bool {
    [
        ACACIA_LOG,
        BIRCH_LOG,
        CHERRY_LOG,
        COAL_ORE,
        COPPER_ORE,
        DARK_OAK_LOG,
        EMERALD_ORE,
        IRON_ORE,
        JUNGLE_LOG,
        MANGROVE_LOG,
        OAK_LOG,
        PACKED_ICE,
        PALE_OAK_LOG,
        POPLAR_LOG,
        SPRUCE_LOG,
        STONE,
    ]
    .contains(&Block::of(state).default)
}

/// The other end of one step in a direction.
fn beside(at: Pos, [x, z]: [i32; 2], steps: i32) -> Pos {
    Pos {
        x: at.x + x * steps,
        y: at.y,
        z: at.z + z * steps,
    }
}

/// Whether two places are the same or beside each other. That is where the search for a way ends.
fn is_next_to(a: Pos, b: Pos) -> bool {
    a.y == b.y && (a.x - b.x).abs() + (a.z - b.z).abs() <= 1
}

/// Entity events of the original.
const LOWERS_HEAD: u8 = 58;
const RAISES_HEAD: u8 = 59;

impl<F: Flash> Game<'_, F> {
    /// The looks of a young goat: it may have the voice of one of its parents.
    pub(crate) fn looks_of_kid(&mut self, parents: [u8; 2]) -> u8 {
        let parent = parents[self.random.below(2) as usize];
        if self.random.below(50) == 0 {
            looks::SCREAMS
        } else {
            parent & looks::SCREAMS
        }
    }

    /// What goats do in each tick besides what all animals do.
    #[inline(never)]
    pub(crate) fn be_a_goat(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        mob.pause = mob.pause.saturating_sub(1);
        if (self.ticks.wrapping_add(mob.id.into())).is_multiple_of(JUMP_STEP) {
            mob.swell = mob.swell.saturating_sub(1);
        }
        if mob.is_flying() {
            self.land_goat(mob);
            return Ok(());
        }
        let is_busy = mob.plan.deed != Deed::Nothing;
        if !is_busy && mob.pause > 0 && mob.swell > 0 {
            return Ok(());
        }
        let is_free = mob.fright == 0 && mob.idle == 0 && !mob.is_in_love();
        let is_free = is_free && !matches!(mob.task, Task::Come { .. } | Task::Court { .. });
        const TEMPTING: f32 = 10.0;
        if !is_free || nearest(mob, people, TEMPTING, |p| holds_food(mob, p)).is_some() {
            if is_busy {
                self.drop_plan(mob);
            }
            return Ok(());
        }
        match mob.plan.deed {
            Deed::Nothing if mob.pause == 0 => {
                mob.give_up();
                match self.someone_to_ram(mob, people) {
                    Some(slot) => {
                        mob.plan = Plan::new(Deed::Goes);
                        mob.plan.whom = slot;
                    }
                    None => mob.pause = Self::rest_of(mob).0,
                }
            }
            Deed::Nothing => {
                let can = mob.motion.on_ground && mob.motion.depth <= 0.0 && !mob.is_going();
                if can {
                    mob.give_up();
                    mob.plan = Plan::new(Deed::Chooses);
                }
            }
            Deed::Chooses | Deed::Asks | Deed::Aims => self.prepare_jump(mob),
            Deed::Goes | Deed::Lowers => self.prepare_ram(mob, people),
            Deed::Runs => self.ram(mob, people)?,
            Deed::Flies => {}
        }
        Ok(())
    }

    /// How long it takes until a goat rams someone again.
    fn rest_of(mob: &Mob) -> (u16, u16) {
        if mob.screams() { SCREAMER_RAMS } else { RAMS }
    }

    /// Lets a goat forget what it was about to do.
    fn drop_plan(&mut self, mob: &mut Mob) {
        match mob.plan.deed {
            Deed::Chooses | Deed::Asks | Deed::Aims => {
                mob.swell = (between(JUMPS, &mut self.random) / 2) as u8;
            }
            _ => {
                self.tell(mob.id, RAISES_HEAD);
                mob.pause = Self::rest_of(mob).0;
            }
        }
        mob.plan = Plan::NONE;
        mob.give_up();
    }

    /// Whether a goat can walk or land there: on a whole block, with nothing in the way.
    fn is_firm(&mut self, at: Pos) -> bool {
        let below = at.next(Direction::Down);
        self.world.footing(below).height() >= Footing::FULL && self.can_stand(at)
    }

    /// Goes on with the preparations for a long jump.
    fn prepare_jump(&mut self, mob: &mut Mob) {
        /// How many places it thinks about at most, and for how many ticks.
        const PLACES: u8 = 12;
        const LONGEST: u8 = 100;
        const AIMS: u8 = 40;
        let gives_up = mob.plan.time >= LONGEST || mob.plan.tries > PLACES;
        if !mob.motion.on_ground || mob.motion.depth > 0.0 || gives_up {
            return self.drop_plan(mob);
        }
        mob.plan.time += 1;
        let goal = mob.plan.goal.to(&mob.motion.spot);
        match (mob.plan.deed, goal) {
            (Deed::Chooses, _) => {
                if let Some((goal, angle)) = self.place_to_jump_to(mob) {
                    mob.plan.deed = Deed::Asks;
                    (mob.plan.goal, mob.plan.whom) = (Nearby::new(Some(goal)), angle as u8);
                    mob.plan.tries += 1;
                    mob.head_for(goal);
                }
            }
            (Deed::Asks, Some(goal)) => {
                if mob.is_searching() {
                    return;
                }
                // It only jumps if it can't walk there.
                let end = mob.destination().unwrap_or(mob.motion.spot.cell);
                let can_walk = is_next_to(end, goal);
                mob.stop();
                mob.plan.deed = if can_walk { Deed::Chooses } else { Deed::Aims };
                if !can_walk {
                    mob.plan.time = 0;
                }
            }
            (Deed::Aims, Some(goal)) => {
                let [x, y, z] = middle_from(&mob.motion.spot, goal);
                self.face(mob, x, z);
                if mob.plan.time < AIMS {
                    return;
                }
                let Some(jump) = Jump::new([x, y, z], mob.plan.whom.into()) else {
                    return self.drop_plan(mob);
                };
                mob.motion.speed = [jump.way[0] * jump.ahead, jump.up, jump.way[1] * jump.ahead]
                    .map(|speed| speed * LOSS);
                mob.motion.on_ground = false;
                mob.plan = Plan::new(Deed::Flies);
                mob.change_looks();
                let sound = mob.bleat(SOUND_GOAT_LONG_JUMP);
                self.play(sound, NEUTRAL, mob.motion.spot.exact(), 1.0, 1.0);
            }
            _ => self.drop_plan(mob),
        }
    }

    /// Some place nearby that a goat could jump to, and the number of the angle for that. Those far
    /// away are more likely.
    fn place_to_jump_to(&mut self, mob: &Mob) -> Option<(Pos, usize)> {
        const REACH: i32 = 5;
        /// How many places it looks at in one tick.
        const LOOKS: u32 = 24;
        let here = mob.motion.spot.cell;
        for _ in 0..LOOKS {
            let mut some = || self.random.below(2 * REACH as u32 + 1) as i32 - REACH;
            let [x, y, z] = [some(), some(), some()];
            let square = (x * x + y * y + z * z) as u32;
            let at = Pos {
                x: here.x + x,
                y: here.y + y,
                z: here.z + z,
            };
            let is_likely = self.random.below(3 * (REACH * REACH) as u32) < square;
            if !is_likely || (x, z) == (0, 0) || !self.is_firm(at) {
                continue;
            }
            let way = middle_from(&mob.motion.spot, at);
            let first = self.random.below(4) as usize;
            let angle = (0..4)
                .map(|i| (first + i) % 4)
                .find(|&angle| Jump::new(way, angle).is_some_and(|jump| jump.is_clear(self, mob)));
            // Checking one of them took long enough.
            return angle.map(|angle| (at, angle));
        }
        None
    }

    /// Ends a jump if it is over.
    fn land_goat(&mut self, mob: &mut Mob) {
        const LONGEST: u8 = 100;
        mob.plan.time += 1;
        if !mob.motion.on_ground && mob.plan.time < LONGEST {
            return;
        }
        if mob.motion.on_ground {
            const KEEPS: f32 = 0.1;
            mob.motion.speed[0] *= KEEPS;
            mob.motion.speed[2] *= KEEPS;
            let at = mob.motion.spot.exact();
            self.play(SOUND_GOAT_STEP, NEUTRAL, at, 2.0, 1.0);
        }
        mob.plan = Plan::NONE;
        mob.swell = between(JUMPS, &mut self.random) as u8;
        mob.change_looks();
    }

    fn face(&mut self, mob: &mut Mob, x: f32, z: f32) {
        const FAST: f32 = 10.0;
        let way = crate::math::Turn::along(x, z);
        mob.turn_to(way, FAST);
        mob.head = mob.heading();
    }

    /// Someone whom a goat could ram.
    fn rammed(&self, people: &People, slot: u8) -> Option<Person> {
        let place = usize::from(slot).checked_sub(MAX_PLAYERS);
        let other = place.and_then(|i| self.mobs.list()[i].as_ref());
        if other.is_some_and(|other| other.species == Species::Goat) {
            return None;
        }
        if place.is_some() && !self.clock.mob_griefing {
            return None;
        }
        self.hunted(people, slot)
    }

    /// The nearest one whom a goat sees. Other goats don't count.
    fn someone_to_ram(&mut self, mob: &Mob, people: &People) -> Option<u8> {
        const SIGHT: f32 = 16.0;
        /// How many it looks at.
        const MOST: u32 = 3;
        let mut seen = 0.0;
        for _ in 0..MOST {
            let others = (0..(MAX_PLAYERS + MAX_MOBS) as u8).filter_map(|slot| {
                let person = self.rammed(people, slot)?;
                let away = mob.motion.spot.square_to(&person.spot);
                (away > seen && away < SIGHT * SIGHT).then_some((away, slot, person))
            });
            let (away, slot, person) = others.min_by(|a, b| a.0.total_cmp(&b.0))?;
            if self.sees(mob, &person) {
                return Some(slot);
            }
            seen = away;
        }
        None
    }

    /// Where a goat can take a run-up of four to seven blocks.
    fn run_up(&mut self, mob: &Mob, goal: Pos) -> Option<Pos> {
        const LEAST: i32 = 4;
        const MOST: i32 = 7;
        if !self.is_firm(goal) {
            return None;
        }
        let mut best: Option<(f32, Pos)> = None;
        for way in [[0, -1], [0, 1], [-1, 0], [1, 0]] {
            let is_free = |steps: &i32| self.is_firm(beside(goal, way, *steps));
            let steps = (1..=MOST).take_while(is_free).count() as i32;
            let from = beside(goal, way, steps);
            let away = mob.motion.spot.square_to(&Spot::on(from));
            if steps >= LEAST && best.is_none_or(|(least, _)| away < least) {
                best = Some((away, from));
            }
        }
        best.map(|(_, from)| from)
    }

    /// Goes on until a goat begins to run.
    fn prepare_ram(&mut self, mob: &mut Mob, people: &People) {
        const LONGEST: u8 = 160;
        const LOWERS: u8 = 20;
        mob.plan.time += 1;
        let Some(person) = self.rammed(people, mob.plan.whom) else {
            return self.drop_plan(mob);
        };
        let spot = mob.motion.spot;
        let there = person.spot.cell;
        if mob.plan.time >= LONGEST {
            return self.drop_plan(mob);
        }
        if mob.plan.goal.to(&spot) != Some(there) {
            if mob.plan.deed == Deed::Lowers {
                self.tell(mob.id, RAISES_HEAD);
            }
            let Some(from) = self.run_up(mob, there) else {
                return self.drop_plan(mob);
            };
            mob.plan.deed = Deed::Goes;
            mob.plan.goal = Nearby::new(Some(there));
            mob.plan.from = Nearby::new(Some(from));
            mob.stop();
            if from != spot.cell {
                mob.head_for(from);
            }
            return;
        }
        let [x, _, z] = spot.to(&person.spot);
        if mob.plan.deed == Deed::Goes {
            if mob.plan.from.to(&spot) == Some(spot.cell) {
                mob.stop();
                (mob.plan.deed, mob.plan.tries) = (Deed::Lowers, 0);
                self.tell(mob.id, LOWERS_HEAD);
            } else if let Some(from) = mob.plan.from.to(&spot)
                && !mob.is_going()
            {
                match is_next_to(spot.cell, from) {
                    true => mob.go_straight_to(from),
                    false => self.drop_plan(mob),
                }
            }
            return;
        }
        self.face(mob, x, z);
        mob.plan.tries += 1;
        if mob.plan.tries >= LOWERS {
            (mob.plan.deed, mob.plan.time) = (Deed::Runs, 0);
            let pitch = self.pitch() + if mob.is_young() { 0.5 } else { 0.0 };
            let sound = mob.bleat(SOUND_GOAT_PREPARE_RAM);
            self.play(sound, NEUTRAL, spot.exact(), 1.0, pitch);
        }
    }

    /// Goes on with a run.
    fn ram(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        const LONGEST: u8 = 100;
        mob.plan.time += 1;
        let spot = mob.motion.spot;
        let (goal, from) = (mob.plan.goal.to(&spot), mob.plan.from.to(&spot));
        let (Some(goal), Some(from)) = (goal, from) else {
            self.drop_plan(mob);
            return Ok(());
        };
        let way = [(goal.x - from.x).signum(), (goal.z - from.z).signum()];
        let along = way.map(|part| part as f32);
        if let Some(slot) = self.someone_in_reach(mob, people) {
            self.throw_back(mob, slot, along)?;
            let sound = mob.bleat(SOUND_GOAT_RAM_IMPACT);
            self.play(sound, NEUTRAL, spot.exact(), 1.0, 1.0);
            self.end_run(mob);
            return Ok(());
        }
        let mut ahead = spot;
        ahead.shift(along);
        let hits = [ahead.cell, ahead.cell.next(Direction::Up)];
        if hits.into_iter().any(|at| is_hard(self.world.block(at))) {
            let sound = mob.bleat(SOUND_GOAT_RAM_IMPACT);
            self.play(sound, NEUTRAL, spot.exact(), 1.0, 1.0);
            if self.lose_horn(mob) {
                self.play(SOUND_GOAT_HORN_BREAK, NEUTRAL, spot.exact(), 1.0, 1.0);
                self.adopt(mob)?;
                self.remember(mob)?;
            }
            self.end_run(mob);
            return Ok(());
        }
        // It runs to the other side of the block where it has seen someone.
        const CLOSE: f32 = 0.25;
        let [x, _, z] = spot.to(&Spot::on(goal));
        let left = x * along[0] + z * along[1] + 0.5;
        if left <= CLOSE || mob.plan.time > 1 && !mob.is_going() || mob.plan.time > LONGEST {
            self.end_run(mob);
        } else if mob.plan.time == 1 {
            mob.go_straight_to(beside(goal, way, 1));
        }
        Ok(())
    }

    fn end_run(&mut self, mob: &mut Mob) {
        self.tell(mob.id, RAISES_HEAD);
        mob.pause = between(Self::rest_of(mob), &mut self.random);
        mob.plan = Plan::NONE;
        mob.give_up();
    }

    /// Anyone whom a goat touches.
    fn someone_in_reach(&self, mob: &Mob, people: &People) -> Option<u8> {
        let size = mob.size();
        (0..(MAX_PLAYERS + MAX_MOBS) as u8).find(|&slot| {
            self.rammed(people, slot).is_some_and(|person| {
                let [x, y, z] = mob.motion.spot.to(&person.spot);
                let reach = size.half + person.size.half;
                x.abs().max(z.abs()) < reach && y < size.height && -y < person.size.height
            })
        })
    }

    /// Lets someone feel the horns of a goat.
    fn throw_back(&mut self, mob: &Mob, slot: u8, way: [f32; 2]) -> Result<(), Failed> {
        let (harm, strength) = if mob.is_young() {
            (1.0, 1.0)
        } else {
            (mob.species.traits().harm, 2.5)
        };
        // Nobody gets angry about it.
        const NOBODY: i32 = -1;
        let foe = Foe::new(NOBODY, Who::Monster(mob.species), mob.motion.spot);
        let slot = usize::from(slot);
        let target = match slot.checked_sub(MAX_PLAYERS) {
            Some(i) => Target::Mob(i),
            None => Target::Player(slot),
        };
        let felt = self.wound_target(target, harm, &foe, Cause::Monster)?;
        let level = |kind| f32::from(mob.effects.level(kind));
        let more = 0.25 * (level(SPEED) - level(SLOWNESS));
        let speed = mob.species.traits().pace * mob.haste().unwrap_or(1.0);
        let force = (speed * 1.65).clamp(0.2, 3.0) + more;
        // A shield stops half of it.
        let part = if felt { 1.0 } else { 0.5 };
        self.push(target, part * force * strength, way);
        Ok(())
    }

    /// Lets one of its horns fall off, if it still has one. Returns whether it did.
    fn lose_horn(&mut self, mob: &mut Mob) -> bool {
        use looks::{NO_LEFT_HORN, NO_RIGHT_HORN};
        let lost = mob.coat.colour & (NO_LEFT_HORN | NO_RIGHT_HORN);
        if mob.is_young() || lost == NO_LEFT_HORN | NO_RIGHT_HORN {
            return false;
        }
        mob.coat.colour |= match lost {
            NO_LEFT_HORN => NO_RIGHT_HORN,
            NO_RIGHT_HORN => NO_LEFT_HORN,
            _ if self.random.below(2) == 0 => NO_LEFT_HORN,
            _ => NO_RIGHT_HORN,
        };
        mob.change_looks();
        // Both horns of a goat sound the same.
        let number = usize::from(mob.id) % 4;
        let horn = Stack {
            damage: if mob.screams() {
                SCREAMING_HORNS[number]
            } else {
                HORNS[number]
            },
            ..Stack::one(GOAT_HORN)
        };
        let mut speed = |least: f32, most: f32| least + self.random.up_to(most - least);
        let speed = [speed(-0.2, 0.2), speed(0.3, 0.7), speed(-0.2, 0.2)];
        let id = self.new_id();
        let horn = Loose::new(id, horn, mob.motion.spot.exact(), speed, 0);
        self.pile.add(horn);
        true
    }
}

/// The way from a goat to the middle of a block.
fn middle_from(spot: &Spot, goal: Pos) -> [f32; 3] {
    let [x, y, z] = spot.to(&Spot::on(goal));
    [x, y + 0.5, z]
}

/// How many kinds of horns there are. The number of each, which begins with 1, is where other
/// items have their damage. 0 stands for the one that every horn is without that.
pub const KINDS: u16 = 8;
/// The ones of normal goats: ponder, sing, seek and feel.
const HORNS: [u16; 4] = [0, 7, 6, 4];
/// The ones of goats that scream: admire, call, yearn and dream.
const SCREAMING_HORNS: [u16; 4] = [1, 2, 8, 3];

/// For how many ticks a horn is heard, and can't be used again.
pub const TOOTS: u16 = 140;

/// The sound of a horn.
pub(crate) fn sound_of(horn: Stack) -> i32 {
    const SOUNDS: [i32; 1 + KINDS as usize] = [0, 4, 5, 7, 3, 0, 2, 1, 6];
    SOUND_GOAT_HORN_SOUND_0 + SOUNDS[usize::from(horn.damage.min(KINDS))]
}

impl<F: Flash> Game<'_, F> {
    /// Lets a player blow a horn. Returns whether they can.
    pub(crate) fn toot(&mut self, slot: usize, horn: Stack) -> bool {
        const RECORDS: i32 = 2;
        /// That many times 16 blocks.
        const FAR: f32 = 16.0;
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return false;
        };
        let is_ready = |since: u32| ticks.wrapping_sub(since) >= TOOTS.into();
        if !player.stance.tooted.is_none_or(is_ready) {
            return false;
        }
        (player.stance.tooted, player.stance.has_tooted) = (Some(ticks), true);
        let at = player.at;
        // The client of the player already plays it.
        self.news.publish(Some(slot), |p| {
            crate::game::write_sound(p, sound_of(horn), RECORDS, at, FAR, 1.0)
        });
        true
    }
}

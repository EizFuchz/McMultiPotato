//! Foxes: how they sleep, hunt, carry things in their mouth, and whom they trust.
//!
//! The rules are those of the original game. What is different: a fox only picks up things that
//! have a number in [`MOUTHFULS`], because that is all there is space for where it is stored.

use crate::{
    blocks::{Block, Blocks as _, FALSE, Pos, Property},
    bytes::Put,
    edits::{Failed, Flash},
    game::Game,
    generated::ids::{
        block::{SNOW, SWEET_BERRY_BUSH},
        item::*,
        packet::play::clientbound,
        registry::*,
    },
    herds::{NEW_BORN, Record, Species},
    inventory::Stack,
    items::Item,
    math::{Turn, root},
    mining::Random,
    mobs::{Mob, NEUTRAL, People, Person, Task, holds_food},
    monsters::Hunt,
    rabbits::tempts,
    terrain::Kind as Land,
    walking::{Motion, Spot},
};

/// What a fox does, in the bits of the protocol.
pub mod pose {
    pub const SITS: u8 = 1;
    pub const CROUCHES: u8 = 4;
    /// It tilts its head.
    pub const CURIOUS: u8 = 8;
    pub const POUNCES: u8 = 16;
    pub const SLEEPS: u8 = 32;
    /// Its head is stuck in the snow.
    pub const STUCK: u8 = 64;
}

/// What can be in its mouth. The number, from 1, is stored as its colour.
const MOUTHFULS: [u16; 15] = [
    EMERALD,
    EGG,
    RABBIT_FOOT,
    RABBIT_HIDE,
    WHEAT,
    LEATHER,
    FEATHER,
    SWEET_BERRIES,
    GLOW_BERRIES,
    CHICKEN,
    RABBIT,
    COOKED_CHICKEN,
    COOKED_RABBIT,
    COD,
    SALMON,
];

/// Ticks from picking something up until it is eaten, and until the fox begins with that.
const EATEN: u16 = 600;
const CHEWS: u16 = 560;

fn is_food(item: u16) -> bool {
    Item::of(item).food.is_some()
}

/// The number of something that fits into the mouth, or 0.
fn number(item: u16) -> u8 {
    let place = MOUTHFULS.iter().position(|&other| other == item);
    place.map_or(0, |place| 1 + place as u8)
}

/// What a new fox has in its mouth, and how it looks: red or white.
pub(crate) fn new_looks(land: Land, random: &mut Random) -> [u8; 2] {
    const SNOWY: u8 = 1;
    let item = match random.below(500) {
        0..5 => EMERALD,
        5..20 => EGG,
        20..30 => RABBIT_FOOT,
        30..40 => RABBIT_HIDE,
        40..60 => WHEAT,
        60..80 => LEATHER,
        80..100 => FEATHER,
        _ => 0,
    };
    let is_snowy = matches!(land, Land::SnowyPlains | Land::Taiga | Land::Peaks);
    [number(item), if is_snowy { SNOWY } else { 0 }]
}

/// The first two of a group are grown up, and the others are their young ones.
pub(crate) fn take_place(fox: &mut Record, place: usize) {
    if fox.species == Species::Fox {
        fox.age = if place < 2 { 0 } else { NEW_BORN };
    }
}

impl Mob {
    /// Whether a fox does one of these things.
    pub fn poses(&self, pose: u8) -> bool {
        self.species == Species::Fox && self.soaked & pose != 0
    }

    pub(crate) fn show_pose(&mut self, pose: u8) {
        if self.soaked != pose {
            self.soaked = pose;
            self.change_looks();
        }
    }

    /// Whether it runs away from a player. Foxes don't notice those who sneak, and trust the one
    /// who bred them.
    pub(crate) fn fears(&self, person: &Person) -> bool {
        let is_fine = match self.species {
            Species::Fox => person.sneaks || person.mark == self.bond.owner,
            _ => holds_food(self, person),
        };
        person.is_prey && !is_fine
    }

    /// The item in the mouth of a fox, or 0.
    pub fn mouthful(&self) -> u16 {
        match self.species {
            Species::Fox if self.coat.colour > 0 => MOUTHFULS[usize::from(self.coat.colour) - 1],
            _ => 0,
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// What a fox does in every tick, whatever else it is up to.
    #[inline(never)]
    pub(crate) fn be_a_fox(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const EATS: u8 = 45;
        const PICKS: u32 = 4;
        let hunts = matches!(mob.task, Task::Hunt(_));
        if !hunts && mob.poses(pose::CROUCHES | pose::CURIOUS | pose::POUNCES) {
            mob.show_pose(0);
        }
        mob.pause = mob.pause.saturating_add(1);
        let can_eat = !hunts && mob.motion.on_ground && !mob.poses(pose::SLEEPS);
        if can_eat && mob.pause > CHEWS && is_food(mob.mouthful()) {
            if mob.pause > EATEN {
                (mob.coat.colour, mob.pause) = (0, 0);
                mob.change_looks();
            } else if mob.idle == 0 && self.random.below(10) == 0 {
                let (at, pitch) = (mob.motion.spot.exact(), self.pitch());
                self.play(SOUND_FOX_EAT, NEUTRAL, at, 1.0, pitch);
                self.tell(mob.id, EATS);
            }
        }
        let is_due = self.ticks.wrapping_add(mob.id.into()).is_multiple_of(PICKS);
        if is_due && mob.idle == 0 && self.clock.mob_griefing {
            self.pick_up(mob)?;
        }
        Ok(())
    }

    /// Lets a fox take something from the ground into its mouth. Food is better than other things.
    fn pick_up(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        let old = mob.mouthful();
        if old != 0 && (is_food(old) || mob.pause == 0) {
            return Ok(());
        }
        let (mut new, id) = (0, mob.id);
        let news = &mut self.news;
        self.pile.collect(&mob.motion.spot, |loose| {
            let mut left = loose.stack;
            let number = number(left.item);
            let is_better = old == 0 || is_food(left.item);
            if new == 0
                && number != 0
                && is_better
                && left == Stack::new(left.item.into(), left.count.into())
            {
                new = number;
                left.count -= 1;
                news.publish(None, |p| {
                    p.varint(clientbound::TAKE_ITEM_ENTITY);
                    p.varint(loose.id);
                    p.varint(id.into());
                    p.varint(1);
                });
            }
            left
        });
        if new != 0 {
            if old != 0 {
                self.toss(&mob.motion.spot, Stack::one(old));
            }
            (mob.coat.colour, mob.pause) = (new, 0);
            mob.change_looks();
            self.adopt(mob)?;
        }
        Ok(())
    }

    /// Whether something near a fox keeps it awake.
    fn is_alarmed(&self, mob: &Mob, people: &People) -> bool {
        const FAR: f32 = 12.0;
        const HIGH: f32 = 6.0;
        let is_near = |spot| {
            let [x, y, z] = mob.motion.spot.to(spot);
            x.abs().max(z.abs()) < FAR && y.abs() < HIGH
        };
        let alarms = |other: &Mob| match other.species {
            Species::Chicken | Species::Rabbit => true,
            Species::Wolf | Species::Cat => other.bond.owner == 0,
            species => species.is_monster(),
        };
        let others = self.mobs.list().iter().flatten();
        let mut others = others.filter(|other| other.dying == 0 && alarms(other));
        let mut people = people.iter().flatten();
        others.any(|other| is_near(&other.motion.spot))
            || people.any(|person| mob.fears(person) && is_near(&person.spot))
    }

    /// Lets a fox sleep during the day, sit, or go to something that lies around. Returns whether
    /// it is busy with that.
    #[inline(never)]
    pub(crate) fn mind(&mut self, mob: &mut Mob, people: &People) -> Result<bool, Failed> {
        /// Half the ticks that it waits before it falls asleep.
        const AWAKE: u32 = 70;
        /// The same for how long it looks into one direction when it sits.
        const LOOKS: u32 = 45;
        /// How often it makes sure that there is still something above it.
        const CHECKS: u32 = 32;
        mob.swell = mob.swell.saturating_sub(1);
        if mob.poses(pose::STUCK) {
            if mob.swell > 0 && mob.fright == 0 {
                return Ok(true);
            }
            mob.show_pose(0);
        }
        let is_calm = mob.fright == 0 && !mob.is_in_love() && !mob.is_going();
        let is_calm = is_calm && mob.motion.on_ground && mob.motion.depth <= 0.0;
        let is_calm = is_calm && !self.is_alarmed(mob, people);
        let (sleeps, sits) = (mob.poses(pose::SLEEPS), mob.poses(pose::SITS));
        let is_day = self.clock.sky_for_monsters() > 11;
        let mut can = is_calm && is_day && !sits && (sleeps || mob.swell == 0);
        let is_due = self.ticks.wrapping_add(mob.id.into()) % CHECKS < 2;
        if can && (is_due || !sleeps) {
            let mut top = mob.motion.spot;
            top.rise(mob.size().height);
            can = !self.world.sees_sky(top.cell)?;
        }
        if can != sleeps {
            mob.give_up();
            mob.show_pose(if can { pose::SLEEPS } else { 0 });
        }
        if can {
            return Ok(true);
        }
        if sleeps || mob.swell == 0 && !sits {
            mob.swell = 1 + self.random.below(AWAKE) as u8;
        }
        if sits && is_calm && mob.swell > 0 {
            if u32::from(mob.swell).is_multiple_of(LOOKS) {
                let way = Turn(self.random.below(1 << 16) as u16);
                mob.task = Task::LookAround { way, time: 0 };
            }
            return Ok(true);
        }
        if sits {
            mob.show_pose(0);
        }
        if !is_calm {
            return Ok(mob.fright == 0 && self.scare(mob, people).is_none() && self.scents(mob));
        }
        if self.scents(mob) {
            return Ok(true);
        }
        if mob.mouthful() == 0 && mob.idle == 0 && self.random.below(10) == 0 {
            self.look_for_things(mob);
        } else if self.random.below(50) == 0 {
            mob.give_up();
            mob.show_pose(pose::SITS);
            mob.swell = ((2 + self.random.below(3)) * LOOKS) as u8 + 1;
            return Ok(true);
        }
        Ok(false)
    }

    /// Sends a fox to something that it can take into its mouth.
    fn look_for_things(&self, mob: &mut Mob) {
        const REACH: f32 = 8.0;
        let all = self.pile.items().iter().flatten();
        let near = all.filter(|loose| {
            let [x, y, z] = mob.motion.spot.to(&loose.spot);
            number(loose.stack.item) != 0 && x.abs().max(y.abs()).max(z.abs()) < REACH
        });
        let away = near.map(|loose| (mob.motion.spot.square_to(&loose.spot), loose.spot));
        if let Some((_, spot)) = away.min_by(|a, b| a.0.total_cmp(&b.0)) {
            mob.stop();
            mob.task = Task::Stroll;
            mob.head_for(spot.cell);
        }
    }

    /// Lets a fox pick berries as soon as it has reached those that it was looking for.
    #[inline(never)]
    pub(crate) fn pick_berries(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const CLOSE: f32 = 2.0;
        const SNIFFS: u32 = 20;
        let here = mob.motion.spot.cell;
        for i in 0..27 {
            let at = Pos {
                x: here.x + i % 3 - 1,
                y: here.y + i / 9 - 1,
                z: here.z + i / 3 % 3 - 1,
            };
            let is_close = mob.motion.spot.square_to(&Spot::on(at)) < CLOSE * CLOSE;
            let state = self.world.block(at);
            if !is_close || !tempts(mob.species, state) {
                continue;
            }
            mob.hunger = 0;
            mob.stop();
            let block = Block::of(state);
            if block.default != SWEET_BERRY_BUSH {
                let left = block.with(state, Property::Berries, FALSE);
                let sound = SOUND_CAVE_VINES_PICK_BERRIES;
                return self.pick(at, Stack::one(GLOW_BERRIES), left, sound);
            }
            let is_ripe = block.get(state, Property::Age) == Some(3);
            let mut count = 1 + self.random.below(2) as i32 + i32::from(is_ripe);
            if mob.mouthful() == 0 {
                (mob.coat.colour, mob.pause) = (number(SWEET_BERRIES), 0);
                mob.change_looks();
                self.adopt(mob)?;
                count -= 1;
            }
            let left = block.with(state, Property::Age, 1);
            let berries = Stack::new(SWEET_BERRIES.into(), count);
            return self.pick(at, berries, left, SOUND_SWEET_BERRY_BUSH_PICK_BERRIES);
        }
        if mob.idle == 0 && self.random.below(SNIFFS) == 0 {
            let at = mob.motion.spot.exact();
            self.play(SOUND_FOX_SNIFF, NEUTRAL, at, 1.0, 1.0);
        }
        Ok(())
    }

    /// How a fox hunts: it sneaks up, crouches, and jumps at its prey. If that is close already, it
    /// just bites. Returns whether it goes on.
    #[inline(never)]
    pub(crate) fn sneak_up(
        &mut self,
        mob: &mut Mob,
        hunt: &mut Hunt,
        person: &Person,
        people: &People,
    ) -> Result<bool, Failed> {
        const FAR: f32 = 6.0 * 6.0;
        const BITES: f32 = 2.0 * 2.0;
        const REACH: f32 = 0.828;
        const PAUSE: u8 = 20;
        const CROUCHED: u8 = 15;
        let harm = mob.species.traits().harm;
        let way = mob.motion.spot.to(&person.spot);
        let [x, y, z] = way;
        let away = x * x + y * y + z * z;
        if mob.poses(pose::POUNCES) {
            if away <= BITES && hunt.pause == 0 {
                hunt.pause = PAUSE;
                self.bite(mob, person, harm)?;
            }
            let [dx, dy, dz] = mob.motion.speed;
            mob.pitch = Turn::along(dy, root(dx * dx + dz * dz).max(0.01));
            if !mob.motion.on_ground {
                return Ok(true);
            }
            let state = self.world.block(mob.motion.spot.cell);
            let is_stuck = Block::of(state).default == SNOW;
            mob.show_pose(if is_stuck { pose::STUCK } else { 0 });
            if is_stuck {
                mob.give_up();
                (mob.swell, mob.pitch) = (20, Turn::degrees(60.0));
            }
            return Ok(!is_stuck);
        }
        if mob.fright > 0 || self.scare(mob, people).is_some() {
            mob.give_up();
            return Ok(false);
        }
        if mob.poses(pose::CROUCHES) {
            mob.stop();
            hunt.draws += 1;
            if hunt.draws < CROUCHED {
                return Ok(true);
            }
            (hunt.draws, hunt.watched) = (0, 0);
            if !self.is_way_free(&mob.motion, way) {
                mob.show_pose(0);
                return Ok(true);
            }
            const FORWARD: f32 = 0.8;
            const UP: f32 = 0.9;
            let long = root(away).max(0.01);
            let speed = &mut mob.motion.speed;
            speed[0] += x / long * FORWARD;
            speed[2] += z / long * FORWARD;
            speed[1] += UP;
            mob.motion.on_ground = false;
            mob.show_pose(pose::POUNCES);
            return Ok(true);
        }
        if away > FAR {
            hunt.watched = 1;
        } else if hunt.watched > 0 {
            mob.show_pose(pose::CROUCHES | pose::CURIOUS);
            return Ok(true);
        }
        let size = mob.size();
        let reach = size.half + REACH + person.size.half;
        let touches = x.abs().max(z.abs()) < reach && y < size.height && -y < person.size.height;
        if touches && hunt.sees && hunt.pause == 0 {
            hunt.pause = PAUSE;
            self.bite(mob, person, harm)?;
            let at = mob.motion.spot.exact();
            self.play(SOUND_FOX_BITE, NEUTRAL, at, 1.0, 1.0);
        }
        self.chase(mob, hunt, person);
        Ok(true)
    }

    /// Whether nothing is in the way of a jump.
    fn is_way_free(&mut self, from: &Motion, [x, _, z]: [f32; 3]) -> bool {
        const STEPS: usize = 6;
        (0..STEPS).all(|step| {
            let part = step as f32 / STEPS as f32;
            (1..4).all(|up| {
                let mut spot = from.spot;
                spot.shift([x * part, z * part]);
                spot.rise(up as f32);
                self.world.footing(spot.cell).height() == 0
            })
        })
    }
}

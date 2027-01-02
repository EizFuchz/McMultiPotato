//! Monsters: how they appear in the dark, hunt players, and burn in the sun.
//!
//! The rules and numbers are those of the original game. There are far fewer of them than there, so
//! they stay closer to the players. Nothing about them is stored: they are gone when nobody is near.

use crate::{
    blasts::CREEPER,
    blocks::{Block, Blocks, Direction, Pos, flags},
    bytes::Put,
    difficulty::Difficulty,
    edits::{Chunk, Failed, Flash},
    effects::FOREVER,
    fighting::{Foe, Target, Who},
    game::{Game, MAX_PLAYERS, Player},
    gear::{Gear, Tool},
    generated::ids::{
        block::AIR,
        effect::{HUNGER, INVISIBILITY, REGENERATION, SLOWNESS, SPEED, STRENGTH, WEAKNESS},
        item::{CREEPER_HEAD, SKELETON_SKULL, ZOMBIE_HEAD},
        packet::play::clientbound::SET_EQUIPMENT,
        registry::*,
    },
    herds::{Climate, Coat, NEW_BORN, Record, Species},
    horses::Build,
    inventory::Stack,
    leads::Tag,
    math::{Turn, root},
    mining::Breaker,
    mobs::{DEATH, MAX_ANIMALS, MAX_MOBS, Mob, People, Person, Task, nearest, owner},
    pets::{Bond, mark},
    shots::{Kind, Shot, Tip},
    sight,
    spears::{self, Spear},
    terrain as land,
    walking::{Footing, Matter, Motion, Spot},
    world::pos_of,
};

/// How many there can be at the same time. Players share them.
pub const MAX_MONSTERS: usize = 16;
/// Marks a creeper that a player has lit. Nothing stops it from exploding then.
pub(crate) const LIT: u8 = 0x80;
/// One player never gets more than this.
const MOST_EACH: usize = 12;
/// They appear further away than this from every player, in blocks, ...
const NEAREST: f32 = 24.0;
/// ... but not further than this along X and Z ...
const REACH: i32 = 56;
/// ... and are gone as soon as all players are this far away.
const GONE: f32 = 88.0;
/// The group of sounds that they make.
pub(crate) const HOSTILE: i32 = 5;

/// What a monster or a horse shows in the way it stands, one bit each.
pub mod mood {
    /// It uses the item in its hand.
    pub const DRAWS: u8 = 1;
    /// It is about to explode.
    pub const SWELLS: u8 = 2;
    /// It raises its arms, or aims.
    pub const ATTACKS: u8 = 4;
    /// Someone has looked into its eyes.
    pub const STARED: u8 = 8;
    /// It swims. That goes on until [`Mob::swims`](crate::mobs::Mob) says something else.
    pub const SWIMS: u8 = 16;
    /// It eats grass. This one and the next ones are only for horses.
    pub const GRAZES: u8 = 32;
    /// It stands on its hind legs. Bears do that too.
    pub const REARS: u8 = 64;
    /// It chews something that a player gave it.
    pub const CHEWS: u8 = 128;
}

/// What a monster knows about the player it hunts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hunt {
    pub slot: u8,
    /// Whether it saw the player when it looked last.
    pub(crate) sees: bool,
    /// How often in a row it didn't, and how often it takes until it forgets them.
    missed: u8,
    patience: u8,
    /// Ticks until the next blow or shot.
    pub(crate) pause: u8,
    /// Ticks until it may look for the way again.
    rest: u8,
    /// Ticks since it began to draw its bow or to hold its spear out, or 0.
    pub(crate) draws: u8,
    /// For how many ticks it has seen the player, or not seen them if it is below zero. For a fox,
    /// whether it is still sneaking up.
    pub(crate) watched: i8,
    /// Ticks since it chose a side to step to, or since it lowered its spear. Below zero, it
    /// didn't.
    swayed: i8,
    /// To the left, and backwards.
    sides: [bool; 2],
}

impl Hunt {
    /// How often it looks for the player, in ticks.
    const LOOKS: u32 = 4;
    /// For how many ticks it hunts someone it doesn't see any more.
    pub(crate) const MEMORY: u32 = 60;
    /// The same after that player has hurt it.
    pub(crate) const ANGER: u32 = 300;
    /// The longest that fits.
    pub(crate) const MOST: u32 = u8::MAX as u32 * Self::LOOKS;

    /// Whether it hunts a golem just because that is near. Players are more interesting.
    fn is_idle(&self) -> bool {
        usize::from(self.slot) >= MAX_PLAYERS
            && u32::from(self.patience) * Self::LOOKS <= Self::MEMORY
    }

    fn new(slot: usize, memory: u32) -> Self {
        Self {
            slot: slot as u8,
            sees: true,
            missed: 0,
            patience: (memory / Self::LOOKS) as u8,
            pause: 0,
            rest: 0,
            draws: 0,
            watched: 0,
            swayed: -1,
            sides: [false; 2],
        }
    }
}

/// Monsters of one kind that are about to appear close to each other.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pack {
    species: Species,
    at: Pos,
    left: u8,
}

impl Pack {
    pub const fn none() -> Self {
        Self {
            // The first one, so that all of it is 0.
            species: Species::Chicken,
            at: Pos { x: 0, y: 0, z: 0 },
            left: 0,
        }
    }
}

impl Mob {
    pub(crate) fn set_mood(&mut self, mood: u8) {
        let mood = mood | self.mood & mood::SWIMS;
        if self.mood != mood {
            self.mood = mood;
            self.change_looks();
        }
    }

    /// Begins to swim, or ends it.
    pub(crate) fn swims(&mut self, does: bool) {
        if self.is_in(mood::SWIMS) != does {
            self.mood ^= mood::SWIMS;
            self.change_looks();
        }
    }

    /// Whether it does something that belongs to an attack, or swims.
    pub fn is_in(&self, mood: u8) -> bool {
        self.mood & mood != 0
    }

    pub fn is_hunting(&self) -> bool {
        matches!(self.task, Task::Hunt(_))
    }

    pub fn give_up(&mut self) {
        self.task = Task::Nothing;
        self.stop();
        self.set_mood(0);
    }

    /// Gets angry at the player with this place, or at an animal or monster. See
    /// [`Game::hunted`].
    pub(crate) fn start_hunting(&mut self, slot: usize, memory: u32) {
        match &mut self.task {
            Task::Hunt(hunt) if usize::from(hunt.slot) == slot => {
                hunt.patience = hunt.patience.max((memory / Hunt::LOOKS) as u8);
            }
            _ => {
                self.stop();
                self.task = Task::Hunt(Hunt::new(slot, memory));
            }
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Everything a monster does now and then besides hunting. Returns whether it stays.
    #[inline(never)]
    pub(crate) fn look_out(&mut self, mob: &mut Mob, people: &People) -> Result<bool, Failed> {
        const FAR: f32 = 32.0;
        const LONG: u16 = 600;
        // Dead players count too, so that nothing vanishes before they are back.
        let players = self.players.iter().flatten();
        let away = players.map(|player| mob.motion.spot.square_to(&Spot::new(player.at)));
        let nearest_one = away.fold(f32::MAX, f32::min);
        let is_bored = mob.idle > LONG && nearest_one > FAR * FAR && mob.carries == AIR;
        let leaves = self.clock.difficulty.is_peaceful() || nearest_one > GONE * GONE;
        if leaves || is_bored && self.random.below(80) == 0 {
            return Ok(false);
        }
        let mut eyes = mob.motion.spot;
        eyes.rise(mob.eyes());
        let cares = mob.species.fears_sun() || mob.species == Species::Spider;
        let in_sun = cares && self.clock.is_sunny() && self.world.sees_sky(eyes.cell)?;
        let hunts = matches!(mob.task, Task::Hunt(hunt) if !hunt.is_idle());
        if in_sun && mob.species == Species::Spider {
            // Spiders are peaceful in the light, but take a while to remember that.
            if hunts && self.random.below(10) == 0 {
                mob.give_up();
            }
            return Ok(true);
        }
        let is_hot = in_sun && mob.motion.depth <= 0.0 && self.random.below(3) == 0;
        if is_hot && !self.rains_on(eyes.cell)? {
            let before = mob.gear;
            if !mob.gear.shades(&mut mob.pause, &mut self.random) {
                mob.set_fire(160);
            } else if mob.gear != before {
                self.lose_helmet(mob.id);
            }
        }
        // One that is about to explode isn't afraid any more.
        if let Some(from) = self.scare(mob, people)
            && mob.swell == 0
        {
            if !matches!(mob.task, Task::Avoid { .. }) {
                mob.give_up();
                mob.task = Task::Avoid { hurries: true };
                self.back_off(mob, &from, 4.0, 4.0);
            }
            return Ok(true);
        }
        if hunts || mob.is_enderman() {
            return Ok(true);
        }
        let sight = mob.species.traits().sight;
        let prey = nearest(mob, people, sight, |person| {
            // Right beside them, they notice everyone.
            const ALWAYS: f32 = 2.0;
            const DISGUISED: f32 = 0.5;
            let is_disguised = match person.head {
                0 => false,
                CREEPER_HEAD => mob.species == Species::Creeper,
                SKELETON_SKULL => mob.species == Species::Skeleton,
                ZOMBIE_HEAD => mob.species == Species::Zombie,
                _ => false,
            };
            let share = if is_disguised { DISGUISED } else { 1.0 };
            let sight = (sight * person.seen * share).max(ALWAYS);
            person.is_prey && mob.motion.spot.square_to(&person.spot) < sight * sight
        });
        if let Some(person) = prey.copied()
            && self.is_fair_game(mob, &person)
            && self.sees(mob, &person)
        {
            mob.start_hunting(person.slot, Hunt::MEMORY);
        } else if let Some(golem) = self.golem_for(mob) {
            mob.start_hunting(golem, Hunt::MEMORY);
        } else if in_sun && mob.burns() && mob.species.is_archer() && !mob.is_going() {
            self.seek_shade(mob)?;
        }
        Ok(true)
    }

    /// Lets everyone know that the sun has worn out a monster's helmet.
    fn lose_helmet(&mut self, id: u16) {
        const HELMET_BREAKS: u8 = 49;
        const HEAD: u8 = 5;
        self.tell(id, HELMET_BREAKS);
        self.news.publish(None, |p| {
            p.varint(SET_EQUIPMENT);
            p.varint(id.into());
            p.u8(HEAD);
            Stack::default().write(p);
        });
    }

    /// Lets a monster go to some place nearby that the sun doesn't reach.
    fn seek_shade(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const TRIES: usize = 3;
        let from = mob.motion.spot.cell;
        for _ in 0..TRIES {
            let mut some = |most: i32| self.random.below(2 * most as u32) as i32 - most;
            let at = Pos {
                x: from.x + some(10),
                y: from.y + some(3),
                z: from.z + some(10),
            };
            if self.can_stand(at) && !self.world.sees_sky(at)? {
                mob.head_for(at);
                return Ok(());
            }
        }
        Ok(())
    }

    /// Whether there is ground below a place and nothing in it.
    pub(crate) fn can_stand(&mut self, at: Pos) -> bool {
        let here = self.world.footing(at);
        let is_free = here.height() == 0 && matches!(here.matter(), Matter::Plain | Matter::Tuft);
        is_free && self.world.footing(at.next(Direction::Down)).height() > 0
    }

    pub(crate) fn sees(&mut self, mob: &Mob, person: &Person) -> bool {
        let (mut eyes, mut other) = (mob.motion.spot, person.spot);
        eyes.rise(mob.eyes());
        other.rise(person.size.height * 0.9);
        let way = eyes.to(&other);
        sight::first_block(&mut self.world, &eyes, way).is_none()
    }

    pub(crate) fn foe(mob: &Mob) -> Foe {
        Foe::new(mob.id.into(), Who::of(mob), mob.motion.spot)
    }

    /// Lets a monster or a wolf get angry at someone who hurt it, together with other zombies or
    /// wolves around.
    pub(crate) fn provoke(&mut self, mob: &mut Mob, by: i32) {
        const HEIGHT: f32 = 10.0;
        let ticks = self.ticks;
        let is_prey = |slot: &usize| {
            let player = self.players[*slot].as_ref();
            player.is_some_and(|player| player.id == by && player.is_prey(ticks))
        };
        let is_wolf = mob.species == Species::Wolf;
        let slot = match (0..MAX_PLAYERS).find(is_prey) {
            Some(slot) => {
                let player = self.players[slot].as_ref();
                let is_own = |player: &Player| mark(&player.name) == mob.bond.owner;
                let is_friend = is_wolf && player.is_some_and(is_own)
                    || mob.species == Species::IronGolem && mob.is_built();
                (!is_friend).then_some(slot)
            }
            None => self.mobs.index(by as u16).map(|place| MAX_PLAYERS + place),
        };
        let Some(slot) = slot else {
            return;
        };
        if mob.species == Species::PolarBear && mob.is_young() {
            return self.call_bears(mob, slot);
        }
        mob.start_hunting(slot, Hunt::ANGER);
        if !mob.species.is_zombie() && !is_wolf {
            return;
        }
        let sight = mob.species.traits().sight;
        for other in self.mobs.all_mut() {
            let [x, y, z] = mob.motion.spot.to(&other.motion.spot);
            let is_near = x.abs() < sight && y.abs() < HEIGHT && z.abs() < sight;
            let is_free = other.dying == 0 && !matches!(other.task, Task::Hunt(_));
            let is_free = is_free && !other.bond.waits && other.bond.owner == mob.bond.owner;
            // Zombies also call husks, but not the other way around.
            let hears = other.species == mob.species
                || mob.species == Species::Zombie && other.species.is_zombie();
            if hears && is_near && is_free {
                other.start_hunting(slot, Hunt::ANGER);
            }
        }
    }

    /// Lets another zombie appear somewhere near one that was hurt, if it is lucky.
    #[inline(never)]
    pub(crate) fn call_friend(&mut self, mob: &mut Mob, by: Option<&Foe>) -> Result<(), Failed> {
        const TRIES: usize = 50;
        const NEAR: u32 = 7;
        const FAR: u32 = 40;
        const NEAREST: f32 = 7.0;
        /// Neither of them gets help so easily any more.
        const LESS: u8 = 10;
        if self.random.below(200) >= mob.friends.into() {
            return Ok(());
        }
        let people = self.people();
        let prey = |person: &&Person| match mob.task {
            Task::Hunt(hunt) => usize::from(hunt.slot) == person.slot,
            _ => by.is_some_and(|foe| self.id_of(Target::Player(person.slot)) == Some(foe.id)),
        };
        let mut all = people.iter().flatten();
        let (Some(&prey), Some(place)) = (all.find(prey), self.mobs.free_for_monster()) else {
            return Ok(());
        };
        let from = mob.motion.spot.cell;
        for _ in 0..TRIES {
            let mut away = || {
                let far = NEAR + self.random.below(FAR - NEAR + 1);
                far as i32 * (self.random.below(3) as i32 - 1)
            };
            let at = Pos {
                x: from.x + away(),
                y: from.y + away(),
                z: from.z + away(),
            };
            if !self.can_stand(at) || !self.is_haunted(at, mob.species, &people, NEAREST)? {
                continue;
            }
            self.add_monster(place, mob.species, at);
            if let Some(friend) = self.mobs.get_mut(place) {
                friend.start_hunting(prey.slot, Hunt::MEMORY);
                friend.friends = friend.friends.saturating_sub(LESS);
            }
            mob.friends = mob.friends.saturating_sub(LESS);
            break;
        }
        Ok(())
    }

    /// Lets a zombie hit a closed door that is in its way until it breaks.
    #[inline(never)]
    pub(crate) fn break_door(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const TAKES: u8 = 240;
        const NEAR: f32 = 1.5;
        /// Once it has begun, it goes on up to here, even if it doesn't want to go there any more.
        const BESIDE: f32 = 2.0;
        const HITS: i32 = 1019;
        const BREAKS: i32 = 1021;
        const STAGES: u32 = 10;
        /// Clients then forget about the cracks.
        const OVER: u8 = u8::MAX;
        let door = self.door_before(mob).filter(|at| {
            let [x, _, z] = mob.motion.spot.to(&Spot::on(*at));
            let near = if mob.swell > 0 { BESIDE } else { NEAR };
            let can = self.clock.difficulty == Difficulty::Hard && self.clock.mob_griefing;
            can && x * x + z * z < near * near
        });
        let Some(at) = door else {
            if mob.swell > 0 {
                mob.swell = 0;
                self.show_cracks(None, mob.id.into(), mob.motion.spot.cell, OVER);
            }
            return Ok(());
        };
        let stage = |ticks: u8| (u32::from(ticks) * STAGES / u32::from(TAKES)) as u8;
        // It stays where it is until the door breaks.
        mob.tried = 0;
        mob.swell += 1;
        if self.random.below(20) == 0 {
            self.event(None, HITS, at, 0);
            self.swing(mob.id.into(), None);
        }
        if mob.swell < TAKES {
            if stage(mob.swell) != stage(mob.swell - 1) || mob.swell == 1 {
                self.show_cracks(None, mob.id.into(), at, stage(mob.swell));
            }
            return Ok(());
        }
        mob.swell = 0;
        self.show_cracks(None, mob.id.into(), at, OVER);
        self.event(None, BREAKS, at, 0);
        let changes = self.plan(|draft| draft.remove(at));
        self.drop_all(&changes, None, Breaker::NOBODY);
        self.apply(&changes)
    }

    /// The upper half of a closed door where a monster is, or where it goes next.
    fn door_before(&mut self, mob: &Mob) -> Option<Pos> {
        let own = mob.motion.spot.cell;
        let next = mob.next.to(&mob.motion.spot);
        let [x, z] = mob.facing();
        let ahead = match x.abs() > z.abs() {
            true => [x.signum() as i32, 0],
            false => [0, z.signum() as i32],
        };
        let ahead = Pos {
            x: own.x + ahead[0],
            z: own.z + ahead[1],
            ..own
        };
        let sides = Direction::ALL
            .into_iter()
            .filter(|side| side.is_horizontal());
        let sides = sides.filter(|_| mob.swell > 0).map(|side| own.next(side));
        let places = [Some(own), next, next.map(|_| ahead)];
        let places = places.into_iter().flatten().chain(sides);
        let mut uppers = places.map(|at| at.next(Direction::Up));
        uppers.find(|&at| self.world.footing(at).matter() == Matter::Door)
    }

    /// Goes on with a hunt for one tick. Returns where the monster steps aside to.
    #[inline(never)]
    pub(crate) fn hunt(
        &mut self,
        mob: &mut Mob,
        people: &People,
    ) -> Result<Option<[f32; 2]>, Failed> {
        if mob.species == Species::Creeper && mob.swell & LIT != 0 {
            mob.stop();
            return self.burn_fuse(mob).map(|()| None);
        }
        let Task::Hunt(mut hunt) = mob.task else {
            if mob.species == Species::Creeper {
                mob.swell = mob.swell.saturating_sub(1);
            }
            if !mob.is_enderman() {
                mob.set_mood(0);
            }
            return Ok(None);
        };
        let sight = mob.species.traits().sight;
        let person = self.hunted(people, hunt.slot);
        let person =
            person.filter(|person| mob.motion.spot.square_to(&person.spot) < sight * sight);
        let person = person.filter(|person| self.is_fair_game(mob, person));
        let Some(person) = person else {
            mob.give_up();
            return Ok(None);
        };
        let ticks = self.ticks.wrapping_add(mob.id.into());
        if ticks.is_multiple_of(Hunt::LOOKS) {
            // Looking far takes long, and doesn't matter as much.
            const CLOSE: f32 = 8.0 * 8.0;
            let is_close = mob.motion.spot.square_to(&person.spot) < CLOSE;
            if is_close || ticks.is_multiple_of(3 * Hunt::LOOKS) {
                hunt.sees = self.sees(mob, &person);
            }
            hunt.missed = if hunt.sees { 0 } else { hunt.missed + 1 };
            if hunt.missed > hunt.patience {
                mob.give_up();
                return Ok(None);
            }
        }
        hunt.pause = hunt.pause.saturating_sub(1);
        hunt.rest = hunt.rest.saturating_sub(1);
        let mut aside = None;
        let waits = mob.is_enderman() && !self.stalk(mob, &person);
        match mob.species {
            _ if waits => {}
            Species::Fox => {
                if !self.sneak_up(mob, &mut hunt, &person, people)? {
                    return Ok(None);
                }
            }
            Species::PolarBear => self.maul(mob, &mut hunt, &person)?,
            Species::Creeper => self.swell(mob, &mut hunt, &person)?,
            Species::Skeleton | Species::Stray | Species::Parched => {
                aside = self.aim(mob, &mut hunt, &person)
            }
            Species::Witch | Species::SnowGolem => self.pelt(mob, &mut hunt, &person),
            _ if mob.gear.tool == Tool::Spear => self.joust(mob, &mut hunt, &person)?,
            _ if mob.gear.tool == Tool::Trident => self.lob(mob, &mut hunt, &person),
            _ => self.pounce(mob, &mut hunt, &person)?,
        }
        mob.task = Task::Hunt(hunt);
        Ok(aside)
    }

    /// Goes to a player.
    pub(crate) fn chase(&mut self, mob: &mut Mob, hunt: &mut Hunt, person: &Person) {
        /// The way is only looked for again when there is something to gain, ...
        const PAUSE: u8 = 10;
        /// ... and not so often if the last one didn't lead there.
        const LONG_PAUSE: u8 = 30;
        let goal = person.spot.cell;
        if mob.is_in(mood::SWIMS) {
            mob.go_straight_to(goal);
            return;
        }
        let [x, y, z] = mob.motion.spot.to(&person.spot);
        let is_beside = x.abs().max(z.abs()) < 1.6 && y.abs() < 1.0;
        let climbs = mob.species == Species::Spider;
        if !mob.is_going() && (is_beside || climbs) {
            mob.go_straight_to(goal);
        }
        let missed_by = |end: Pos| {
            let far = (end.x - goal.x).abs().max((end.z - goal.z).abs());
            far.max((end.y - goal.y).abs())
        };
        if hunt.rest == 0 && !is_beside {
            let missed_by = mob.destination().map_or(2, missed_by);
            if missed_by > 1 {
                mob.head_for(goal);
            }
            hunt.rest = if missed_by > 4 { LONG_PAUSE } else { PAUSE };
        }
    }

    /// How zombies, spiders, wolves, cats and iron golems attack.
    fn pounce(&mut self, mob: &mut Mob, hunt: &mut Hunt, person: &Person) -> Result<(), Failed> {
        const REACH: f32 = 0.828;
        const PAUSE: u8 = 20;
        let [x, y, z] = mob.motion.spot.to(&person.spot);
        let away = x * x + y * y + z * z;
        let size = mob.size();
        let reach = size.half + REACH + person.size.half;
        let touches = x.abs().max(z.abs()) < reach && y < size.height && -y < person.size.height;
        if touches && hunt.sees && hunt.pause == 0 && mob.species == Species::IronGolem {
            hunt.pause = PAUSE;
            self.smite(mob, person)?;
        } else if touches && hunt.sees && hunt.pause == 0 {
            hunt.pause = PAUSE;
            self.swing(mob.id.into(), None);
            let harm = (mob.species.traits().harm + mob.gear.harm() + mob.force()).max(0.0);
            let felt = self.bite(mob, person, harm)?;
            // The rest only comes from a bare hand.
            let felt = felt && mob.gear.tool == Tool::Nothing && person.slot < MAX_PLAYERS;
            let threat = self.clock.threat();
            let whole = threat as u16;
            if felt
                && mob.burns()
                && self.random.up_to(1.0) < threat * 0.3
                && let Some(player) = &mut self.players[person.slot]
            {
                const BURNS: u16 = 40;
                player.body.ignite(BURNS * whole);
            }
            if felt && mob.species == Species::Husk && whole > 0 {
                const HUNGRY: u16 = 140;
                self.give_effect(person.slot, HUNGER, 1, HUNGRY * whole);
            }
        }
        let is_cat = mob.species == Species::Cat;
        if is_cat {
            hunt.watched = i8::from(away < 16.0);
        }
        let leaps = matches!(mob.species, Species::Spider | Species::Wolf | Species::Cat)
            && mob.motion.on_ground
            && (4.0..16.0).contains(&away)
            && self.random.below(6) == 0;
        if leaps {
            const FAR: f32 = 0.4;
            const HIGH: f32 = 0.4;
            let long = root(x * x + z * z).max(0.01);
            let speed = &mut mob.motion.speed;
            speed[0] = speed[0] * 0.2 + x / long * FAR;
            speed[2] = speed[2] * 0.2 + z / long * FAR;
            speed[1] = if is_cat { 0.3 } else { HIGH };
            mob.motion.on_ground = false;
        }
        let is_raised = mob.species.is_zombie() && hunt.pause < PAUSE / 2;
        let is_raised = is_raised || mob.species == Species::Wolf;
        if !mob.is_enderman() {
            mob.set_mood(if is_raised { mood::ATTACKS } else { 0 });
        }
        self.chase(mob, hunt, person);
        Ok(())
    }

    /// How zombies with a spear attack: they hold it out, run at the player, go back, and do so
    /// again until they get tired.
    #[inline(never)]
    fn joust(&mut self, mob: &mut Mob, hunt: &mut Hunt, person: &Person) -> Result<(), Failed> {
        const FAR: f32 = 10.0;
        const CLOSE: f32 = 2.0;
        const REST: i8 = 100;
        let Some(spear) = Spear::of(mob.gear.tool.item()) else {
            return Ok(());
        };
        let away = root(mob.motion.spot.square_to(&person.spot));
        let rests = hunt.swayed >= 0;
        if hunt.draws == 0 && !rests {
            mob.set_mood(mood::ATTACKS);
            if away > FAR {
                self.chase(mob, hunt, person);
                return Ok(());
            }
            hunt.draws = 1;
            hunt.sides[1] = false;
        }
        if hunt.draws > 0 {
            let time = u32::from(hunt.draws - 1).checked_sub(spear.delay.into());
            if let Some(time) = time
                && hunt.pause == 0
                && self.charge_with(mob, spear, time, Self::foe(mob))?
            {
                hunt.pause = spears::PAUSE;
            }
            hunt.draws = hunt.draws.saturating_add(1);
            if u16::from(hunt.draws) > spear.delay + spear.harms {
                (hunt.draws, hunt.swayed) = (0, 0);
                hunt.sides[1] = self.back_off(mob, &person.spot, (9.0 - away).max(0.0), 2.0);
            }
        } else {
            hunt.swayed += 1;
            if hunt.swayed > REST || !mob.is_going() {
                hunt.swayed = -1;
            }
        }
        let holds = if hunt.draws > 0 { mood::DRAWS } else { 0 };
        mob.set_mood(mood::ATTACKS | holds);
        if hunt.sides[1] {
            if !mob.is_going() {
                hunt.sides[1] = false;
                hunt.rest = 0;
            }
        } else if hunt.draws > 0 {
            self.chase(mob, hunt, person);
            if away < CLOSE || !mob.is_going() {
                hunt.sides[1] = self.back_off(mob, &person.spot, 6.0 - away, 1.0);
            }
        }
        Ok(())
    }

    /// Sends someone to a place that is this much further away from another one, or up to `more`.
    /// Returns whether there is one.
    pub(crate) fn back_off(&mut self, mob: &mut Mob, from: &Spot, far: f32, more: f32) -> bool {
        const TRIES: u32 = 10;
        const STEPS: [i32; 7] = [0, 1, -1, 2, -2, 3, -3];
        let [x, _, z] = from.to(&mob.motion.spot);
        let away = Turn::along(x, z).in_degrees();
        for _ in 0..TRIES {
            let way = Turn::degrees(away + self.random.up_to(180.0) - 90.0).way();
            let far = far + self.random.up_to(more);
            let mut spot = mob.motion.spot;
            spot.shift(way.map(|c| c * far));
            let Pos { x, y, z } = spot.cell;
            let places = STEPS.map(|up| Pos { x, y: y + up, z });
            if let Some(at) = places.into_iter().find(|&at| self.can_stand(at)) {
                mob.stop();
                mob.head_for(at);
                return true;
            }
        }
        false
    }

    /// How creepers attack.
    fn swell(&mut self, mob: &mut Mob, hunt: &mut Hunt, person: &Person) -> Result<(), Failed> {
        const STARTS: f32 = 3.0 * 3.0;
        const STOPS: f32 = 7.0 * 7.0;
        let away = mob.motion.spot.square_to(&person.spot);
        let swells = mob.is_in(mood::SWELLS);
        if !hunt.sees || away >= if swells { STOPS } else { STARTS } {
            mob.swell = mob.swell.saturating_sub(1);
            mob.set_mood(0);
            self.chase(mob, hunt, person);
            return Ok(());
        }
        if !swells {
            mob.stop();
        }
        self.burn_fuse(mob)
    }

    /// Brings a creeper one tick closer to exploding.
    fn burn_fuse(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const FUSE: u8 = 30;
        mob.set_mood(mood::SWELLS);
        let (lit, burnt) = (mob.swell & LIT, mob.swell & !LIT);
        if burnt == 0 {
            let at = mob.motion.spot.exact();
            self.play(SOUND_CREEPER_PRIMED, HOSTILE, at, 1.0, 0.5);
        }
        let burnt = (burnt + 1).min(FUSE);
        mob.swell = lit | burnt;
        if burnt == FUSE && self.blast.is_over() {
            mob.dying = DEATH + 1; // nothing is left of it
            if self.clock.creeper_confetti {
                let [x, y, z] = mob.motion.spot.exact();
                self.throw_confetti([x, y + 1.0, z], mob.is_charged);
                return Ok(());
            }
            let strength = if mob.is_charged { 2.0 } else { 1.0 } * CREEPER;
            return self.explode(strength, &Self::foe(mob));
        }
        Ok(())
    }

    /// How skeletons attack. Returns where to step to.
    fn aim(&mut self, mob: &mut Mob, hunt: &mut Hunt, person: &Person) -> Option<[f32; 2]> {
        const FAR: f32 = 15.0 * 15.0;
        const ENOUGH: i8 = 20;
        const LOST: i8 = -60;
        const DRAWN: u8 = 20;
        const TURNS: f32 = 30.0;
        let [x, y, z] = mob.motion.spot.to(&person.spot);
        let away = x * x + y * y + z * z;
        if hunt.sees != (hunt.watched > 0) {
            hunt.watched = 0;
        }
        hunt.watched = match hunt.sees {
            true => hunt.watched.saturating_add(1),
            false => hunt.watched.saturating_sub(1),
        };
        if away > FAR || hunt.watched < ENOUGH {
            hunt.swayed = -1;
            self.chase(mob, hunt, person);
        } else {
            hunt.swayed += 1;
            mob.stop();
        }
        if hunt.swayed >= ENOUGH {
            for side in &mut hunt.sides {
                *side ^= self.random.below(10) < 3;
            }
            hunt.swayed = 0;
        }

        if hunt.draws > 0 {
            hunt.draws = hunt.draws.saturating_add(1);
            if !hunt.sees && hunt.watched < LOST {
                hunt.draws = 0;
            } else if hunt.sees && hunt.draws > DRAWN {
                let is_slow = mob.species == Species::Parched;
                let is_hard = self.clock.difficulty == Difficulty::Hard;
                let pause = if is_slow { 70 } else { 40 } - if is_hard { 20 } else { 0 };
                (hunt.draws, hunt.pause) = (0, pause);
                self.shoot_at(mob, person);
            }
        } else if hunt.pause == 0 && hunt.watched >= LOST {
            hunt.draws = 1;
        }
        let draws = if hunt.draws > 0 { mood::DRAWS } else { 0 };
        mob.set_mood(mood::ATTACKS | draws);

        if hunt.swayed < 0 {
            return None;
        }
        if away > FAR * 0.75 {
            hunt.sides[1] = false;
        } else if away < FAR * 0.25 {
            hunt.sides[1] = true;
        }
        mob.turn_to(Turn::along(x, z), TURNS);
        let ahead = mob.facing();
        let [left, back] = hunt.sides.map(|side| if side { -1.0 } else { 1.0 });
        // Both parts are equally fast.
        const HALF: f32 = 0.707;
        let way = [
            (ahead[0] * back - ahead[1] * left) * HALF,
            (ahead[1] * back + ahead[0] * left) * HALF,
        ];
        let mut next = mob.motion.spot;
        next.shift(way);
        Some(if self.can_stand(next.cell) {
            way
        } else {
            ahead
        })
    }

    /// Something that a monster shoots or throws at someone.
    pub(crate) fn aim_at(&mut self, mob: &Mob, person: &Person, kind: Kind, speed: f32) -> Shot {
        let difficulty = f32::from(self.clock.difficulty.number());
        let spread = 0.0172 * (14.0 - 4.0 * difficulty);
        /// Where it aims at, from the feet.
        const CHEST: f32 = 0.6;
        let [x, y, z] = mob.motion.spot.to(&person.spot);
        let far = root(x * x + z * z);
        // Arrows fall on the way.
        let way = [x, y - mob.eyes() + 0.1 + CHEST + far * 0.2, z];
        self.hurl(mob, kind, way, speed, spread)
    }

    fn shoot_at(&mut self, mob: &Mob, person: &Person) {
        const SPEED: f32 = 1.6;
        let difficulty = f32::from(self.clock.difficulty.number());
        let mut shot = self.aim_at(mob, person, Kind::Arrow, SPEED);
        shot.harm = 2.0 + 0.11 * difficulty + self.random.around(0.574);
        shot.tip = match mob.species {
            Species::Stray => Tip::Effect(SLOWNESS),
            Species::Parched => Tip::Effect(WEAKNESS),
            _ => Tip::Plain,
        };
        self.shoot(shot);
        let pitch = 1.0 / (0.8 + self.random.up_to(0.4));
        let at = mob.motion.spot.exact();
        self.play(SOUND_SKELETON_SHOOT, HOSTILE, at, 1.0, pitch);
    }

    /// Lets monsters appear in the dark.
    #[inline(never)]
    pub(crate) fn bring_monsters(&mut self, people: &People) -> Result<(), Failed> {
        const EVERY: u32 = 4;
        const PACK: u8 = 4;
        if self.clock.difficulty.is_peaceful() || !self.ticks.is_multiple_of(EVERY) {
            return Ok(());
        }
        let Some(place) = self.mobs.free_for_monster() else {
            return Ok(());
        };
        if self.mobs.pack.left == 0 {
            let online = people.iter().flatten().count();
            let lucky = self.random.below(online as u32) as usize;
            let Some(&person) = people.iter().flatten().nth(lucky) else {
                return Ok(());
            };
            let share = (self.mobs.monster_limit / online).min(MOST_EACH);
            if self.monsters_of(people, person.slot) >= share {
                return Ok(());
            }
            let Some(at) = self.dark_place(&person)? else {
                return Ok(());
            };
            if self.world.footing(at).is_wet() {
                // They always come alone.
                if is_far_enough(at, people, NEAREST) && self.is_murky(at)? {
                    self.add_monster(place, Species::Drowned, at);
                }
                return Ok(());
            }
            let land = self.world.terrain.column(at.x, at.z).kind;
            let species = self.kind_of_monster(land);
            self.mobs.pack = Pack {
                species,
                at,
                left: PACK,
            };
        }
        self.mobs.pack.left -= 1;
        let Pack { species, at, left } = self.mobs.pack;
        let mut at = at;
        if left + 1 < PACK {
            // The others are around the first one.
            let Some(beside) = self.random_place(at, 5, 1) else {
                return Ok(());
            };
            at = beside;
        }
        if self.is_haunted(at, species, people, NEAREST)? {
            self.add_monster(place, species, at);
        } else if left + 1 == PACK {
            self.mobs.pack.left = 0;
        }
        Ok(())
    }

    /// Picks what appears in some landscape.
    fn kind_of_monster(&mut self, land: land::Kind) -> Species {
        type Likely = [(Species, u32); 8];
        const EVERYWHERE: Likely = [
            (Species::Spider, 100),
            (Species::Creeper, 100),
            (Species::Skeleton, 100),
            (Species::Zombie, 90),
            (Species::Husk, 0),
            (Species::Parched, 0),
            (Species::Enderman, 10),
            (Species::Witch, 5),
        ];
        const DESERT: Likely = [
            (Species::Spider, 100),
            (Species::Creeper, 100),
            (Species::Skeleton, 50),
            (Species::Zombie, 19),
            (Species::Husk, 80),
            (Species::Parched, 50),
            (Species::Enderman, 10),
            (Species::Witch, 5),
        ];
        const SNOW: Likely = [
            (Species::Spider, 100),
            (Species::Creeper, 100),
            (Species::Skeleton, 20),
            (Species::Zombie, 90),
            (Species::Stray, 80),
            (Species::Parched, 0),
            (Species::Enderman, 10),
            (Species::Witch, 5),
        ];
        let likely = match land {
            land::Kind::Desert => &DESERT,
            land::Kind::SnowyPlains => &SNOW,
            _ => &EVERYWHERE,
        };
        let sum = likely.iter().map(|(_, share)| share).sum();
        let mut left = self.random.below(sum);
        for &(species, share) in likely {
            if left < share {
                return species;
            }
            left -= share;
        }
        Species::Zombie
    }

    fn monsters_of(&self, people: &People, slot: usize) -> usize {
        let monsters = self.mobs.monsters();
        monsters
            .filter(|mob| owner(people, &mob.motion.spot) == Some(slot))
            .count()
    }

    pub(crate) fn add_monster(&mut self, place: usize, species: Species, at: Pos) {
        let is_young = species.is_zombie() && self.random.below(20) == 0;
        // Where it is very dangerous, some zombies lead others.
        let leads = species.is_zombie() && self.random.up_to(1.0) < 0.05 * self.clock.special();
        let (more_health, more_friends) = match leads {
            true => (2.0 + self.random.up_to(3.0), 100 + self.random.below(50)),
            false => (1.0, 0),
        };
        let record = Record {
            species,
            coat: Coat {
                climate: Climate::Temperate,
                colour: 0,
                sheared: false,
            },
            bond: Bond::default(),
            build: Build::default(),
            spot: Spot::on(at),
            yaw: Turn(self.random.below(1 << 16) as u16),
            health: species.traits().health * more_health,
            age: if is_young { NEW_BORN } else { 0 },
            tag: Tag::default(),
        };
        self.add(place, &record, crate::herds::Home::New);
        let (difficulty, special) = (self.clock.difficulty, self.clock.special());
        let mut gear = Gear::pick(species, difficulty, special, &mut self.random);
        gear.breaks_doors |= leads;
        let friends = match species.is_zombie() && species != Species::Drowned {
            true => self.random.below(20) + more_friends,
            false => 0,
        };
        if let Some(mob) = self.mobs.get_mut(place) {
            (mob.gear, mob.friends) = (gear, friends as u8);
            let is_lucky = self.random.up_to(1.0) < 0.1 * special;
            if species == Species::Spider && difficulty == Difficulty::Hard && is_lucky {
                let kind = match self.random.below(5) {
                    0 | 1 => SPEED,
                    2 => STRENGTH,
                    3 => REGENERATION,
                    _ => INVISIBILITY,
                };
                mob.feel(kind, 1, FOREVER);
            }
        }
    }

    /// Picks a place around a player where monsters might appear.
    fn dark_place(&mut self, person: &Person) -> Result<Option<Pos>, Failed> {
        /// Brighter than this, nothing appears under the open sky.
        const TOO_BRIGHT: u8 = 8;
        let mut side = || self.random.below(2 * REACH as u32 + 1) as i32 - REACH;
        let Pos { x, z, .. } = person.spot.cell;
        let (x, z) = (x + side(), z + side());
        if self.ticks & 4 == 0 {
            return self.built_place((x >> 4, z >> 4));
        }
        let column = self.world.terrain.column(x, z);
        let ground = i32::from(column.ground);
        let is_sea = matches!(column.kind, land::Kind::Ocean | land::Kind::DeepOcean);
        if is_sea && ground < land::WATER_Y {
            return Ok(self.deep_place(x, z, ground));
        }
        if self.clock.sky_for_monsters() >= TOO_BRIGHT {
            return Ok(None);
        }
        let y = ground + 1;
        Ok(self.random_place(Pos { x, y, z }, 5, 2))
    }

    /// Picks a place in a chunk where someone has built or dug. In the generated world, there is
    /// nothing dark besides these.
    fn built_place(&mut self, chunk: Chunk) -> Result<Option<Pos>, Failed> {
        /// The fewer there are, the more often it finds nothing.
        const MANY: u32 = 100;
        const DEEPEST: i32 = 3;
        let (mut found, mut count) = (None, 0);
        let random = &mut self.random;
        self.world.edits.for_each(chunk, |position, state| {
            count += 1;
            if random.below(count) == 0 {
                found = Some((position, state));
            }
        })?;
        let Some((position, state)) = found.filter(|_| self.random.below(MANY) < count) else {
            return Ok(None);
        };
        let mut at = pos_of(chunk, position);
        if state != AIR {
            at = at.next(Direction::Up);
        }
        for _ in 0..DEEPEST {
            if self.can_stand(at) {
                return Ok(Some(at));
            }
            at = at.next(Direction::Down);
        }
        Ok(None)
    }

    /// Whether a monster can appear somewhere, if no player is closer than `nearest`.
    fn is_haunted(
        &mut self,
        at: Pos,
        species: Species,
        people: &People,
        nearest: f32,
    ) -> Result<bool, Failed> {
        let spot = Spot::on(at);
        if !is_far_enough(at, people, nearest) || !self.can_stand(at) {
            return Ok(false);
        }
        if species.needs_sky() && !self.world.sees_sky(at)? {
            return Ok(false);
        }
        let below = Block::of(self.world.block(at.next(Direction::Down)));
        let is_firm = below.has(flags::FULL) && below.has(flags::OPAQUE);
        let size = species.traits().size;
        if !is_firm || !Motion::new(spot).has_space(&mut self.world, size) {
            return Ok(false);
        }
        self.is_dark(at)
    }

    /// Whether it is dark enough for monsters. Light from blocks also goes through walls here, and
    /// so does daylight for a few blocks, because it would take too long to follow it.
    fn is_dark(&mut self, at: Pos) -> Result<bool, Failed> {
        const ANY: u8 = 1;
        let sky = self.clock.sky_for_monsters();
        let most = self.random.below(8) as u8;
        if self.world.sees_sky(at)? {
            if sky > most || self.random.below(32) < 15 {
                return Ok(false);
            }
        } else if sky > most + 4 && self.is_near_daylight(at)? {
            return Ok(false);
        }
        Ok(!self.world.is_near_light(at, ANY)?)
    }

    fn is_near_daylight(&mut self, at: Pos) -> Result<bool, Failed> {
        const AROUND: [[i32; 2]; 16] = [
            [2, 0],
            [0, 2],
            [-2, 0],
            [0, -2],
            [5, 0],
            [0, 5],
            [-5, 0],
            [0, -5],
            [3, 3],
            [-3, 3],
            [3, -3],
            [-3, -3],
            [8, 0],
            [0, 8],
            [-8, 0],
            [0, -8],
        ];
        for [x, z] in AROUND {
            let beside = Pos {
                x: at.x + x,
                z: at.z + z,
                ..at
            };
            if self.world.sees_sky(beside)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Whether no player is closer to a place than `nearest`, and somebody is near enough.
fn is_far_enough(at: Pos, people: &People, nearest: f32) -> bool {
    let spot = Spot::on(at);
    let away = |person: &Person| person.spot.square_to(&spot);
    let closest = people.iter().flatten().map(away).fold(f32::MAX, f32::min);
    (nearest * nearest..GONE * GONE).contains(&closest)
}

const _: () = assert!(MAX_ANIMALS + MAX_MONSTERS == MAX_MOBS);
const _: () = assert!(Hunt::ANGER / Hunt::LOOKS <= u8::MAX as u32);
const _: () = assert!(Footing::FULL == 16);

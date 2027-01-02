//! Fighting: blows, armour, shields, and dying.
//!
//! The rules and numbers are those of the original game.

use crate::{
    blocks::{Blocks, is_climbable, is_wet},
    body::{Body, Cause},
    bytes::{Put, Word, Writer},
    edits::{Edits, Failed, Flash},
    effects::Effects,
    enchantments::{
        Enchantments,
        kind::{BREACH, KNOCKBACK, SWEEPING_EDGE, VANISHING_CURSE},
    },
    extras::Extra,
    game::{Game, MAX_PLAYERS, Mode, Name, Player},
    generated::feats::STORY_DEFLECT_ARROW,
    generated::ids::{
        effect::{FIRE_RESISTANCE, INVISIBILITY},
        item::NAME_TAG,
        packet::play::clientbound,
        registry::*,
    },
    herds::Species,
    inventory::{ARMOUR, HELMET, Stack},
    items::{
        Item,
        special::{BLOCKS, DISARMS, FIREPROOF, SWEEPS},
    },
    loose::Loose,
    maces,
    math::{Turn, root},
    mobs::{MAX_MOBS, Mob},
    ornaments::Whack,
    spears::Spear,
    walking::{Size, Spot, knock},
};

/// After being hurt, only something worse can hurt someone again for half of this time.
pub(crate) const GUARD: u8 = 20;
/// How far a blow throws someone.
pub(crate) const KNOCK: f32 = 0.4;
/// For how many ticks a shield can't be used after an axe hit it.
pub const DISARMED: u16 = 100;
/// The group of sounds that players make.
pub(crate) const PLAYERS: i32 = 7;
/// After this time, in ticks, clients show the world even if they don't have all of it.
pub(crate) const LONGEST_LOADING: u32 = 30 * 20;

/// Someone who can hurt others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Player(Name),
    /// With the number of what is special about its name tag, or 0.
    Monster(Species, u16),
    /// An arrow from someone who isn't there any more.
    Arrow,
    /// The same for TNT, or if nobody lit it.
    Tnt,
}

impl Who {
    pub(crate) fn of(mob: &Mob) -> Self {
        Self::Monster(mob.species, mob.tag.name)
    }

    /// `own` is the name that a monster has from a name tag.
    fn word<'a>(&'a self, own: &'a Extra) -> Word<'a> {
        match self {
            Self::Player(name) => Word::Name(name.as_str()),
            Self::Monster(_, 1..) => Word::Name(own.name()),
            Self::Monster(species, 0) => Word::Entity(species.name()),
            Self::Arrow => Word::Entity("arrow"),
            Self::Tnt => Word::Entity("tnt"),
        }
    }
}

/// Who hurts someone.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Foe {
    pub id: i32,
    pub who: Who,
    pub at: Spot,
    /// Whether the weapon knocks shields down.
    pub disarms: bool,
    /// Whether shields are no help against it.
    pub pierces: bool,
    /// The level of the enchantment that makes armour weaker.
    pub breach: u8,
}

impl Foe {
    /// Someone with a usual weapon.
    pub(crate) fn new(id: i32, who: Who, at: Spot) -> Self {
        Self {
            id,
            who,
            at,
            disarms: false,
            pierces: false,
            breach: 0,
        }
    }
}

/// Someone who can be hurt: the place of a player or an animal in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Player(usize),
    Mob(usize),
}

impl Target {
    pub fn all() -> impl Iterator<Item = Self> {
        let mobs = (0..MAX_MOBS).map(Self::Mob);
        (0..MAX_PLAYERS).map(Self::Player).chain(mobs)
    }
}

/// How a player died.
#[derive(Clone, Copy)]
pub struct Death {
    pub cause: Cause,
    /// Who had to do with it.
    pub by: Option<Who>,
    /// The tick in which it happened.
    pub since: u32,
    /// All the points that the player had.
    pub score: u32,
    /// Whether it was at the end of a fall of more than 5 blocks.
    is_deep: bool,
    /// The number of what is special about the weapon of whoever did it, if it has a name.
    weapon: u16,
}

/// The names that someone gave to those who had to do with a death.
pub struct Names {
    by: Extra,
    weapon: Extra,
}

impl Death {
    pub fn names<F: Flash>(&self, edits: &mut Edits<F>) -> Names {
        let mut of = |name: u16| {
            edits.extra(Stack {
                extra: name,
                ..Stack::one(NAME_TAG)
            })
        };
        Names {
            by: match self.by {
                Some(Who::Monster(_, name)) => of(name),
                _ => Extra::default(),
            },
            weapon: of(self.weapon),
        }
    }

    /// Writes the story in the client's own words and language.
    pub fn tell(&self, name: Word, names: &Names, p: &mut Writer) {
        let is_direct = matches!(
            self.cause,
            Cause::Player
                | Cause::Monster
                | Cause::Arrow
                | Cause::Mace
                | Cause::Spear
                | Cause::Spell
                | Cause::Thorns
                | Cause::Trident
        );
        let (group, story) = match self.by {
            None if self.is_deep => ("fell.", "accident.generic"),
            Some(_) if self.is_deep => ("fell.", "assist"),
            _ => ("attack.", self.cause.story()),
        };
        let ending = match self.by {
            Some(who) if !is_direct && !self.is_deep && who != Who::Tnt => ".player",
            _ => "",
        };
        let has_weapon =
            self.weapon != 0 && (is_direct || self.is_deep || self.cause == Cause::Explosion);
        let weapon = if has_weapon { ".item" } else { "" };
        let key = ["death.", group, story, ending, weapon];
        let Some(by) = &self.by else {
            return p.translated(&key, &[name]);
        };
        let by = by.word(&names.by);
        if has_weapon {
            let is_charmed = !names.weapon.enchantments.is_empty();
            let weapon = Word::Thing(names.weapon.name(), is_charmed);
            return p.translated(&key, &[name, by, weapon]);
        }
        p.translated(&key, &[name, by])
    }
}

/// A blow that the client of the one who was hit has to know of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impact {
    /// Where it throws the player.
    pub speed: [f32; 3],
    /// The direction it came from, for tilting the view, if it hurt.
    pub tilt: Option<f32>,
}

/// What a sword does to those beside its target.
struct Sweep {
    harm: f32,
    /// From 0 to 1.
    strength: f32,
    magic: Enchantments,
}

/// What matters about a player only in a fight.
#[derive(Default)]
pub struct Stance {
    pub impact: Option<Impact>,
    /// Who hurt the player last, and when.
    foe: Option<(Who, u32)>,
    /// When the player's shield was knocked down.
    disarmed: Option<u32>,
    /// Whether the client doesn't know that yet.
    pub is_disarmed: bool,
    /// Whether the client has to be told that the player doesn't run any more.
    pub has_stopped: bool,
    /// When the player threw the last ender pearl.
    pub(crate) threw_pearl: Option<u32>,
    /// Whether the client doesn't know that yet.
    pub has_thrown_pearl: bool,
    /// When the player blew a horn for the last time, and whether the client doesn't know yet that
    /// it has to wait for the next time.
    pub(crate) tooted: Option<u32>,
    pub has_tooted: bool,
    /// Whether the player's arrow has hit another player, which only they hear.
    pub has_hit: bool,
    /// The last movement, and when it was.
    pub(crate) moved: Option<([f32; 3], u32)>,
    /// When the player jumped, if they are still in the air.
    pub(crate) jumped: Option<u32>,
    /// What the player wore in the last tick, if that is known.
    worn: Option<[u16; 4]>,
    /// Who gets hurt by the player's armour, and how much.
    pub(crate) sting: Option<(i32, f32)>,
}

impl Player {
    /// Whether the client still has to load the world, so that nobody can fight.
    pub(crate) fn is_loading(&self, ticks: u32) -> bool {
        const MOST: u32 = 60;
        self.loading
            .is_some_and(|since| ticks.wrapping_sub(since) < MOST)
    }

    /// Notes that the client has loaded the world.
    pub(crate) fn has_loaded(&mut self, ticks: u32) {
        /// So much time has someone who has just joined to look around.
        const SAFE: u32 = 5 * 20;
        self.loading = None;
        let until = ticks.wrapping_add(SAFE);
        self.safe_until = self.safe_until.map(|latest| latest.min(until));
    }

    /// Whether anything can hurt the player, such as monsters.
    pub(crate) fn is_prey(&self, ticks: u32) -> bool {
        let is_safe = self.safe_until.is_some_and(|until| ticks < until);
        let is_ready = !is_safe && !self.is_loading(ticks);
        self.death.is_none() && self.mode == Mode::Survival && is_ready
    }

    /// From how far away monsters notice this player, as a share of the usual distance. Someone
    /// invisible is known by their armour.
    pub(crate) fn is_seen(&self) -> f32 {
        const SNEAKS: f32 = 0.8;
        const INVISIBLE: f32 = 0.7;
        const LEAST: f32 = 0.1;
        let mut share = if self.sneaking { SNEAKS } else { 1.0 };
        if self.effects.has(INVISIBILITY) {
            let pieces = ARMOUR.filter(|&slot| !self.inventory.get(slot).is_empty());
            share *= INVISIBLE * (pieces.count() as f32 / ARMOUR.len() as f32).max(LEAST);
        }
        share
    }

    pub(crate) fn can_block(&self, ticks: u32) -> bool {
        let since = self.stance.disarmed;
        since.is_none_or(|since| ticks.wrapping_sub(since) >= DISARMED.into())
    }

    /// The hand with the shield that the player holds against something.
    fn shield_against(&self, from: &Spot, ticks: u32) -> Option<usize> {
        const DELAY: u32 = 5;
        let using = self.using.as_ref()?;
        let item = Item::of(self.inventory.get(using.hand).item);
        let [x, _, z] = Spot::new(self.at).to(from);
        let [ahead_x, ahead_z] = Turn::degrees(self.yaw).way();
        let is_ahead = x * ahead_x + z * ahead_z >= 0.0;
        let is_up = ticks.wrapping_sub(using.since) >= DELAY;
        (is_ahead && is_up && item.has(BLOCKS)).then_some(using.hand)
    }

    /// How fast the player moves, as far as the original server knows that.
    fn drift(&self, ticks: u32) -> Impact {
        // It knows how fast a player jumps, but not how they fall.
        const JUMP: f32 = 0.42;
        let rises = |since| JUMP * (1.0 - 0.02 * ticks.wrapping_sub(since).min(50) as f32);
        let speed = [0.0, self.stance.jumped.map_or(0.0, rises), 0.0];
        Impact { speed, tilt: None }
    }

    /// What the player's client hears of how fast they are, if nothing else has changed that.
    pub(crate) fn impact_from(&mut self, speed: [f32; 3]) -> &mut Impact {
        let impact = Impact { speed, tilt: None };
        self.stance.impact.get_or_insert(impact)
    }

    /// The same for someone who just stood or jumped there.
    pub(crate) fn drift_or_impact(&mut self, ticks: u32) -> &mut Impact {
        let drift = self.drift(ticks);
        self.stance.impact.get_or_insert(drift)
    }

    /// Where a blow from another place throws the player.
    fn thrown_from(&self, from: &Spot, cause: Cause, ticks: u32) -> Impact {
        let to = Spot::new(self.at);
        let Impact { mut speed, .. } = self.drift(ticks);
        let away = away_from(from, &to).unwrap_or(Turn::degrees(self.yaw).way());
        // Spears throw others back on their own.
        if cause != Cause::Spear {
            knock(&mut speed, self.body.on_ground, self.shaken(KNOCK), away);
        }
        let came_from = Turn::along(-away[0], -away[1]);
        let tilt = Some(came_from.in_degrees() + 90.0 - self.yaw);
        Impact { speed, tilt }
    }

    /// How far a blow of some strength throws the player with this armour.
    pub(crate) fn shaken(&self, strength: f32) -> f32 {
        strength * (1.0 - f32::from(self.inventory.armour().steadiness) / 10.0)
    }
}

/// The direction from one place to another. `None` if they are the same.
pub(crate) fn away_from(from: &Spot, to: &Spot) -> Option<[f32; 2]> {
    let [x, _, z] = from.to(to);
    let away = root(x * x + z * z);
    (away > 0.003).then_some([x / away, z / away])
}

/// How much of a blow gets through armour. Each level of the enchantment Breach lets more through.
pub(crate) fn soften(amount: f32, armour: f32, toughness: f32, breach: u8) -> f32 {
    let held = armour - amount / (2.0 + toughness / 4.0);
    // Not `clamp`: if it could panic, the program would need 20 KB more to print these numbers.
    let held = held.max(armour * 0.2).min(20.0);
    amount * (1.0 - (held / 25.0 - 0.15 * f32::from(breach)).max(0.0))
}

impl<F: Flash> Game<'_, F> {
    /// Lets everyone hear it when a player puts on armour.
    pub(crate) fn hear_armour(&mut self, slot: usize) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let worn = [0, 1, 2, 3].map(|i| player.inventory.get(ARMOUR.start + i).item);
        let old = player.stance.worn.replace(worn).unwrap_or(worn);
        let at = player.at;
        for (item, old) in worn.into_iter().zip(old) {
            if item != 0 && item != old {
                let sound = Item::of(item).sound;
                self.play(sound.into(), PLAYERS, at, 1.0, 1.0);
            }
        }
    }

    /// Hurts a player, unless something protects them. Returns whether they felt it.
    #[inline(never)]
    pub(crate) fn hurt(
        &mut self,
        slot: usize,
        cause: Cause,
        mut amount: f32,
        by: Option<&Foe>,
    ) -> bool {
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return false;
        };
        if !player.is_prey(ticks) {
            return false;
        }
        // Like in the original, an arrow is as harmful as ever when the monster is gone.
        let is_shot = matches!(cause, Cause::Arrow | Cause::Trident);
        let is_by_monster = by.is_some_and(|foe| {
            let is_there = || self.mobs.index(foe.id as u16).is_some();
            matches!(foe.who, Who::Monster(..)) && (!is_shot || is_there())
        });
        if is_by_monster || cause == Cause::Explosion {
            amount = self.clock.difficulty.scale(amount);
            if amount <= 0.0 {
                return false;
            }
        }
        if cause.is_fire() && player.effects.has(FIRE_RESISTANCE) {
            return false;
        }
        if matches!(cause, Cause::HotFloor | Cause::Campfire) && player.charms.has_cool_feet() {
            return false;
        }
        if let Some(sleep) = &mut player.sleeping {
            sleep.is_disturbed = true;
        }
        let has_helmet = !player.inventory.get(HELMET).is_empty();
        let is_blocked =
            !cause.ignores_armour() && by.is_some_and(|foe| self.block(slot, amount, foe));
        if is_blocked {
            amount = 0.0;
            if is_shot {
                self.achieve(slot, STORY_DEFLECT_ARROW);
            }
        }
        if cause == Cause::Anvil && has_helmet {
            self.wear(slot, HELMET, wear_of(amount));
            amount *= 0.75;
        }
        let Some(player) = &mut self.players[slot] else {
            return false;
        };
        let body = &mut player.body;
        let is_fresh = body.guard <= GUARD / 2;
        let mut more = amount;
        if is_fresh {
            body.guard = GUARD;
        } else {
            more -= body.last_harm;
            if more <= 0.0 {
                return false;
            }
        }
        body.last_harm = amount;
        if let Some(foe) = by {
            player.stance.foe = Some((foe.who, ticks));
            self.defend(slot, foe);
        }
        let Some(player) = &mut self.players[slot] else {
            return false;
        };
        if is_fresh && is_blocked {
            let (at, pitch) = (player.at, self.shield_pitch());
            self.play(SOUND_SHIELD_BLOCK, PLAYERS, at, 1.0, pitch);
        } else if is_fresh {
            player.stance.impact = by.map(|foe| player.thrown_from(&foe.at, cause, ticks));
            let id = player.id;
            self.tell_harm(id, cause.number(), by);
        }
        if !cause.ignores_armour() {
            more = self.absorb(slot, more, cause, by.map_or(0, |foe| foe.breach));
        }
        if let Some(player) = &mut self.players[slot]
            && more > 0.0
        {
            let more = player.shield_off(more, cause);
            if !cause.ignores_armour() && more > 0.0 {
                player.body.exhaust(0.1);
            }
            player.body.health = (player.body.health - more).max(0.0);
            if player.body.is_dead() && !self.cheat_death(slot, cause) {
                self.die(slot, cause);
            }
        }
        let is_touched = matches!(
            cause,
            Cause::Arrow
                | Cause::Mace
                | Cause::Monster
                | Cause::Player
                | Cause::Spear
                | Cause::Trident
        );
        if let (Some(foe), true, false) = (by, is_touched, is_blocked) {
            self.prick(slot, foe);
        }
        !is_blocked
    }

    /// Shows everyone that someone was hurt.
    pub(crate) fn tell_harm(&mut self, id: i32, kind: i32, by: Option<&Foe>) {
        self.news.publish(None, |p| {
            p.varint(clientbound::DAMAGE_EVENT);
            p.varint(id);
            p.varint(kind);
            let by = by.map_or(0, |foe| foe.id + 1);
            p.varint(by); // who wanted it, and who did it
            p.varint(by);
            p.bool(false); // from nowhere
        });
    }

    fn shield_pitch(&mut self) -> f32 {
        0.8 + self.random.up_to(0.4)
    }

    /// Catches a blow with a shield, if the player holds one against it.
    fn block(&mut self, slot: usize, amount: f32, foe: &Foe) -> bool {
        const HARMLESS: f32 = 3.0;
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return false;
        };
        let hand = player.shield_against(&foe.at, ticks);
        let Some(hand) = hand.filter(|_| !foe.pierces) else {
            return false;
        };
        let at = player.at;
        if foe.disarms {
            player.using = None;
            player.stance.disarmed = Some(ticks);
            player.stance.is_disarmed = true;
            let pitch = self.shield_pitch();
            self.play(SOUND_SHIELD_BREAK, PLAYERS, at, 0.8, pitch);
        }
        if amount >= HARMLESS {
            self.wear(slot, hand, (1.0 + amount) as u8);
        }
        true
    }

    /// Lets a player's armour soften a blow, which wears it out. Returns what is left.
    fn absorb(&mut self, slot: usize, amount: f32, cause: Cause, breach: u8) -> f32 {
        let Some(player) = &self.players[slot] else {
            return amount;
        };
        let armour = player.inventory.armour();
        if amount <= 0.0 || armour.points == 0 {
            return amount;
        }
        for place in ARMOUR {
            let Some(player) = &self.players[slot] else {
                continue;
            };
            let item = Item::of(player.inventory.get(place).item);
            if item.armour > 0 && !(cause.is_fire() && item.has(FIREPROOF)) {
                self.wear(slot, place, wear_of(amount));
            }
        }
        let (points, toughness) = (armour.points.into(), armour.toughness.into());
        soften(amount, points, toughness, breach)
    }

    #[inline(never)]
    fn die(&mut self, slot: usize, cause: Cause) {
        self.stop_digging(slot);
        self.shut(slot);
        self.fall_dead(slot, cause);
    }

    /// What there is to tell about a death. `harm` is the blow that it ended with.
    pub(crate) fn death_by(&mut self, cause: Cause, by: Option<Who>, harm: f32) -> Death {
        // Only the part of a fall beyond 3 blocks hurts.
        const DEEP: f32 = 2.0;
        let mut weapon = 0;
        if let Some(Who::Player(name)) = by {
            let mut players = self.players.iter().flatten();
            let player = players.find(|player| player.name == name);
            let held = player.map_or(Stack::default(), |player| player.inventory.held());
            if !self.world.edits.extra(held).name().is_empty() {
                weapon = held.extra;
            }
        }
        Death {
            cause,
            by,
            since: self.ticks,
            score: 0,
            is_deep: cause == Cause::Fall && harm > DEEP,
            weapon,
        }
    }

    /// On its own, because closing a chest before this needs a lot of the stack already.
    #[inline(never)]
    fn fall_dead(&mut self, slot: usize, cause: Cause) {
        const MEMORY: u32 = 100;
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let foe = player.stance.foe;
        let foe = foe.filter(|(_, since)| self.ticks.wrapping_sub(*since) < MEMORY);
        let (score, harm) = (player.experience.total, player.body.last_harm);
        let death = Death {
            score,
            ..self.death_by(cause, foe.map(|(who, _)| who), harm)
        };
        let names = death.names(&mut self.world.edits);
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        player.death = Some(death);
        if let Some(sleep) = &mut player.sleeping {
            sleep.is_disturbed = true;
        }
        player.effects = Effects::default();
        player.body.gold = 0.0;
        (player.using, player.spin) = (None, 0);
        let (id, name, at) = (player.id, player.name, player.at);
        if !self.clock.keep_inventory {
            let mut inventory = core::mem::take(&mut player.inventory);
            inventory.empty(&mut |stack| {
                const DELAY: u8 = 40;
                if self.world.edits.level_of(stack, VANISHING_CURSE) > 0 {
                    return;
                }
                let mut side = || (self.random.below(200) as f32 - 100.0) / 500.0;
                let speed = [side(), 0.2, side()];
                let id = self.new_id();
                let at = [at[0], at[1] + 0.5, at[2]];
                self.pile.add(Loose::new(id, stack, at, speed, DELAY));
            });
            self.unlearn(slot);
        }
        self.news.publish(Some(slot), |p| {
            const DEATH: u8 = 3;
            p.varint(clientbound::ENTITY_EVENT);
            p.i32(id);
            p.u8(DEATH);
        });
        self.news.publish(None, |p| {
            p.varint(clientbound::SYSTEM_CHAT);
            death.tell(Word::Name(name.as_str()), &names, p);
            p.bool(false); // in the chat
        });
        self.note_death(slot, death.by);
    }

    /// Kills a player on their own wish.
    pub fn give_up(&mut self, slot: usize) {
        if let Some(player) = &mut self.players[slot]
            && player.death.is_none()
        {
            player.body.health = 0.0;
            self.die(slot, Cause::Own);
        }
    }

    /// Brings a dead player back at their bed or the spawn point. Returns whether the player was
    /// dead.
    pub fn respawn(&mut self, slot: usize) -> bool {
        let player = self.players[slot].as_ref();
        let Some(player) = player.filter(|player| player.death.is_some()) else {
            return false;
        };
        let home = player.home;
        let place = home.and_then(|home| self.at_home(home));
        let at = place.map(|place| place.0).unwrap_or_else(|| {
            let (x, y, z) = self.free_spawn();
            [f64::from(x) + 0.5, y.into(), f64::from(z) + 0.5]
        });
        if let Some(player) = &mut self.players[slot] {
            match place {
                Some((_, yaw)) => (player.yaw, player.pitch) = (yaw, 0.0),
                None => player.has_lost_home = player.home.take().is_some(),
            }
            player.at = at;
            player.body = Body::new(at[1]);
            player.death = None;
            player.sleeping = None;
            player.seat = None;
            player.gone = false;
            player.life = player.life.wrapping_add(1);
            player.stance = Stance::default();
            player.loading = Some(self.ticks);
        }
        true
    }

    /// Where someone is and how much space they take, unless they are dead.
    pub(crate) fn place_of(&self, target: Target) -> Option<(Spot, Size)> {
        match target {
            Target::Player(slot) => {
                let player = self.players[slot].as_ref()?;
                let (half, height) = match () {
                    _ if player.sleeping.is_some() => (0.1, 0.2),
                    _ if player.sneaking => (0.3, 1.5),
                    _ => (0.3, 1.8),
                };
                let size = Size { half, height };
                (player.death.is_none()).then(|| (Spot::new(player.at), size))
            }
            Target::Mob(i) => {
                let mob = self.mobs.list()[i].as_ref()?;
                (mob.dying == 0).then(|| (mob.motion.spot, mob.size()))
            }
        }
    }

    /// The number of the entity.
    pub(crate) fn id_of(&self, target: Target) -> Option<i32> {
        match target {
            Target::Player(slot) => self.players[slot].as_ref().map(|player| player.id),
            Target::Mob(i) => self.mobs.list()[i].as_ref().map(|mob| mob.id.into()),
        }
    }

    fn health_of(&self, target: Target) -> f32 {
        let health = match target {
            Target::Player(slot) => self.players[slot].as_ref().map(|p| p.body.health),
            Target::Mob(i) => self.mobs.list()[i].as_ref().map(|mob| mob.health),
        };
        health.unwrap_or(0.0).max(0.0)
    }

    /// Finds someone by the number of the entity, if a player is close enough.
    pub(crate) fn within_reach(&self, slot: usize, id: i32) -> Option<Target> {
        let is_it = |other: &Option<Player>| other.as_ref().is_some_and(|other| other.id == id);
        let target = match self.players.iter().position(is_it) {
            Some(other) if other == slot => return None,
            Some(other) => Target::Player(other),
            None => Target::Mob(self.mobs.index(u16::try_from(id).ok()?)?),
        };
        let (spot, size) = self.place_of(target)?;
        self.is_within_reach(slot, spot, size).then_some(target)
    }

    /// Whether a player is close enough to something to touch it.
    pub(crate) fn is_within_reach(&self, slot: usize, mut spot: Spot, size: Size) -> bool {
        const REACH: f32 = 6.0;
        const EYES: f32 = 1.62;
        self.players[slot].as_ref().is_some_and(|player| {
            let mut eyes = Spot::new(player.at);
            eyes.rise(EYES);
            spot.rise(size.height / 2.0);
            player.death.is_none() && eyes.square_to(&spot) < REACH * REACH
        })
    }

    /// Shows how someone swings their arm, to everyone except for the player it is `from`.
    pub(crate) fn swing(&mut self, id: i32, from: Option<usize>) {
        self.news.publish(from, |p| {
            const MAIN_HAND: i32 = 0;
            const WHACK: i32 = 1;
            const TICKS: i32 = 6;
            p.varint(clientbound::SWING_ANIMATION);
            p.varint(id);
            p.varint(MAIN_HAND);
            p.varint(WHACK);
            p.varint(TICKS);
        });
    }

    /// Hurts someone. Returns whether they felt it.
    pub(crate) fn wound_target(
        &mut self,
        target: Target,
        amount: f32,
        foe: &Foe,
        cause: Cause,
    ) -> Result<bool, Failed> {
        match target {
            Target::Player(slot) => Ok(self.hurt(slot, cause, amount, Some(foe))),
            Target::Mob(i) => {
                let act = |game: &mut Self, mob: &mut Mob| {
                    game.wound(mob, amount, cause.number(), Some(foe))
                };
                self.with_mob(i, act).unwrap_or(Ok(false))
            }
        }
    }

    /// Throws someone back.
    pub(crate) fn push(&mut self, target: Target, strength: f32, way: [f32; 2]) {
        let ticks = self.ticks;
        match target {
            Target::Player(slot) => {
                let Some(player) = &mut self.players[slot] else {
                    return;
                };
                let (strength, drift) = (player.shaken(strength), player.drift(ticks));
                let impact = player.stance.impact.get_or_insert(drift);
                knock(&mut impact.speed, player.body.on_ground, strength, way);
            }
            Target::Mob(i) => {
                self.with_mob(i, |_, mob| mob.knock(strength, way));
            }
        }
    }

    /// Lets a player hit someone.
    pub fn attack(&mut self, slot: usize, id: i32) -> Result<(), Failed> {
        const STRONG: f32 = 0.9;
        const RUNNING_KNOCK: f32 = 0.5;
        let ticks = self.ticks;
        let target = self.within_reach(slot, id);
        let boat = self.boat_within_reach(slot, id);
        let ornament = self.ornament_within_reach(slot, id);
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let strength = player.strength(ticks);
        player.has_swung(ticks);
        if let Some(place) = ornament {
            let is_creative = player.mode == Mode::Creative;
            return self.whack(place, Whack::Hand { is_creative });
        }
        if player.is_loading(ticks) || target.is_none() && boat.is_none() {
            return Ok(());
        }
        let item = player.inventory.held().item;
        if Spear::of(item).is_some() {
            return Ok(()); // it only stabs
        }
        player.safe_until = None; // whoever fights doesn't need it
        let weapon = Item::of(item);
        let mut foe = Foe {
            disarms: weapon.has(DISARMS),
            ..Foe::new(player.id, Who::Player(player.name), Spot::new(player.at))
        };
        let smashes = player.smashes();
        let is_strong = strength > STRONG;
        let runs = is_strong && player.sprinting;
        let feet = self.world.block(foe.at.cell);
        let falls = player.is_falling() && !is_wet(feet) && !is_climbable(feet);
        let is_critical = is_strong && !player.sprinting && falls;
        let stands = is_strong && !player.sprinting && player.body.on_ground;
        let sweeps = stands && weapon.has(SWEEPS);
        let base = 1.0 + f32::from(weapon.damage) / 10.0;
        let mut amount = (base + player.force()).max(0.0);
        amount *= 0.2 + 0.8 * strength * strength;
        let (at, way) = (player.at, Turn::degrees(player.yaw).way());
        let survival = player.mode == Mode::Survival;
        let hand = player.inventory.hand(false);
        let magic = self.charms_in(slot, hand);
        foe.breach = magic.level(BREACH);
        amount += maces::weight(smashes, &magic);
        if is_critical {
            amount *= 1.5;
        }
        let Some(target) = target else {
            if let Some(boat) = boat {
                self.hit_boat(boat, amount, !survival);
            }
            return Ok(());
        };
        if runs {
            self.play(SOUND_PLAYER_ATTACK_KNOCKBACK, PLAYERS, at, 1.0, 1.0);
        }
        let Some(place) = self.place_of(target) else {
            return Ok(());
        };
        let health = self.health_of(target);
        let more = strength * self.sharpness(&magic, target);
        let cause = match smashes {
            Some(_) => Cause::Mace,
            None => Cause::Player,
        };
        if !self.wound_target(target, amount + more, &foe, cause)? {
            self.play(SOUND_PLAYER_ATTACK_NODAMAGE, PLAYERS, at, 1.0, 1.0);
            return Ok(());
        }
        let knock = 0.5 * f32::from(magic.level(KNOCKBACK));
        let knock = if runs { knock + RUNNING_KNOCK } else { knock };
        if knock > 0.0 {
            self.push(target, knock, way);
            if let Some(player) = &mut self.players[slot] {
                player.stance.has_stopped |= player.sprinting;
                player.sprinting = false;
            }
        }
        let sound = match (is_critical, is_strong) {
            (true, _) => SOUND_PLAYER_ATTACK_CRIT,
            _ if sweeps => SOUND_PLAYER_ATTACK_SWEEP,
            (_, true) => SOUND_PLAYER_ATTACK_STRONG,
            _ => SOUND_PLAYER_ATTACK_WEAK,
        };
        self.play(sound, PLAYERS, at, 1.0, 1.0);
        if sweeps {
            let share = match magic.level(SWEEPING_EDGE) {
                0 => 0.0,
                level => f32::from(level) / f32::from(level + 1),
            };
            let blow = Sweep {
                harm: 1.0 + share * amount,
                strength,
                magic,
            };
            self.sweep(slot, target, place, &blow, &foe, way)?;
        }
        if is_critical {
            self.news.publish(None, |p| {
                const CRITICAL: u8 = 1;
                p.varint(clientbound::ANIMATE);
                p.varint(id);
                p.u8(CRITICAL);
            });
        }
        if more > 0.0 {
            self.show_magic(id);
        }
        if let Some(fall) = smashes {
            self.has_smashed(slot, target, &place.0, fall, &magic);
        }
        self.curse(&magic, target);
        let lost = health - self.health_of(target);
        if lost > 2.0 {
            let mut middle = place.0;
            middle.rise(place.1.height / 2.0);
            let hearts = (lost / 2.0) as i32;
            self.show_particles(PARTICLE_DAMAGE, &middle, [0.1, 0.0, 0.1], 0.2, hearts);
        }
        if survival {
            if let Some(player) = &mut self.players[slot] {
                player.body.exhaust(0.1);
            }
            self.wear(slot, hand, weapon.hit_wear);
        }
        Ok(())
    }

    /// Hits everyone beside the target of a sword, but not as hard.
    #[inline(never)]
    fn sweep(
        &mut self,
        slot: usize,
        target: Target,
        (middle, size): (Spot, Size),
        blow: &Sweep,
        foe: &Foe,
        way: [f32; 2],
    ) -> Result<(), Failed> {
        const REACH: f32 = 3.0;
        let mut result = Ok(());
        for other in Target::all() {
            if other == target || other == Target::Player(slot) {
                continue;
            }
            let Some((spot, other_size)) = self.place_of(other) else {
                continue;
            };
            let [x, y, z] = middle.to(&spot);
            let beside = size.half + other_size.half + 1.0;
            let is_beside = x.abs() < beside
                && z.abs() < beside
                && y < size.height + 0.25
                && -y < other_size.height + 0.25;
            if !is_beside || foe.at.square_to(&spot) >= REACH * REACH {
                continue;
            }
            let harm = blow.strength * (blow.harm + self.sharpness(&blow.magic, other));
            match self.wound_target(other, harm, foe, Cause::Player) {
                Ok(true) => {
                    self.push(other, KNOCK, way);
                    self.curse(&blow.magic, other);
                }
                Ok(false) => {}
                Err(failed) => result = Err(failed),
            }
        }
        let mut arc = foe.at;
        arc.rise(0.9);
        arc.shift(way);
        self.show_particles(PARTICLE_SWEEP, &arc, [way[0], 0.0, way[1]], 0.0, 0);
        result
    }

    pub(crate) fn show_particles(
        &mut self,
        kind: i32,
        at: &Spot,
        spread: [f32; 3],
        speed: f32,
        count: i32,
    ) {
        self.news.publish(None, |p| {
            p.varint(clientbound::LEVEL_PARTICLES);
            p.varint(kind);
            p.bool(false); // not if the client shows only a few
            p.bool(false);
            at.exact().iter().for_each(|&c| p.f64(c));
            spread.iter().for_each(|&c| p.f32(c));
            (0..3).for_each(|_| p.f32(speed));
            p.varint(count);
            p.varint(0); // spread out as usual
        });
    }
}

/// How much a blow wears out each piece of armour.
fn wear_of(amount: f32) -> u8 {
    (amount / 4.0).max(1.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers are from the formula in the Minecraft Wiki, for full sets of armour.
    #[test]
    fn armour_softens_blows() {
        let cases = [
            (7.0, 0.0, 0.0, 7.0),    // none
            (7.0, 15.0, 0.0, 3.78),  // iron
            (7.0, 20.0, 8.0, 1.89),  // diamond
            (10.0, 20.0, 12.0, 2.8), // netherite
            (40.0, 7.0, 0.0, 37.76), // leather, which always holds a fifth
        ];
        for (amount, armour, toughness, expected) in cases {
            let left = soften(amount, armour, toughness, 0);
            assert!((left - expected).abs() < 0.001, "{amount}: {left}");
        }
    }
}

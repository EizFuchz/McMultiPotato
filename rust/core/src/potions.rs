//! Potions: what they do, how they are brewed, and what happens when they are thrown.
//!
//! What is in a bottle is stored as the number that tells for tools how much they have been used,
//! because bottles don't wear out: 0 for nothing, or else the number of the potion plus one.

use crate::{
    blocks::{Block, Blocks, Direction, Pos, Property, TRUE, flags, is_fire, is_source},
    bytes::{Put, Reader, Writer},
    containers::{ADDED, BOTTLES, POWDER},
    edits::{Failed, Flash},
    effects::at_once,
    fighting::{Foe, Target},
    fire::EXTINGUISHED,
    game::Game,
    generated::paintings::PAINTINGS,
    generated::{
        ids::{
            block::{AIR, CAULDRON, COARSE_DIRT, DIRT, MUD, ROOTED_DIRT, WATER, WATER_CAULDRON},
            effect::{INSTANT_DAMAGE, INSTANT_HEALTH, LUCK},
            item::{
                BLAZE_POWDER, DRAGON_BREATH, GLASS_BOTTLE, GOAT_HORN, GUNPOWDER, LINGERING_POTION,
                PAINTING, POTION, SPLASH_POTION, TIPPED_ARROW,
            },
            registry::{
                COMPONENT_POTION_CONTENTS, DAMAGE_INDIRECT_MAGIC, PARTICLE_SPLASH,
                SOUND_BOTTLE_EMPTY, SOUND_BOTTLE_FILL,
            },
        },
        potions::{BREWS, POTIONS},
    },
    goats,
    inventory::Stack,
    items::{Given, Item},
    mobs::{Mob, NEUTRAL},
    shots::{Kind, Shot},
    walking::{Size, Spot},
};

pub struct Potion {
    /// Of the bottle and its splashes.
    pub colour: i32,
    pub effects: &'static [Given],
}

/// The number of water.
const PLAIN_WATER: u16 = 1;
pub(crate) const FIRE_RESISTANCE: u16 = 12;
pub(crate) const SWIFTNESS: u16 = 14;
pub(crate) const SLOWNESS: u16 = 17;
pub(crate) const WATER_BREATHING: u16 = 23;
pub(crate) const HEALING: u16 = 25;
pub(crate) const HARMING: u16 = 27;
pub(crate) const POISON: u16 = 29;
pub(crate) const WEAKNESS: u16 = 38;

/// Whether an effect does everything at once.
pub(crate) fn is_quick(given: &Given) -> bool {
    matches!(given.kind, INSTANT_HEALTH | INSTANT_DAMAGE)
}

/// How long an effect lasts if only a share of it arrives.
fn ticks_of(given: &Given, share: f32) -> u16 {
    /// It isn't worth it for less than that.
    const LEAST: u16 = 20;
    let ticks = (f32::from(given.ticks) * share + 0.5) as u16;
    if ticks > LEAST { ticks } else { 0 }
}

/// Whether something can hold a potion.
pub fn holds_potion(item: u16) -> bool {
    matches!(
        item,
        POTION | SPLASH_POTION | LINGERING_POTION | TIPPED_ARROW
    )
}

/// The highest number that [`Stack::damage`] can have for an item.
pub fn most_damage(item: u16) -> u16 {
    match item {
        GOAT_HORN => goats::KINDS,
        PAINTING => PAINTINGS.len() as u16,
        _ if holds_potion(item) => POTIONS.len() as u16,
        _ => Item::of(item).durability.saturating_sub(1),
    }
}

impl Stack {
    pub fn water_bottle() -> Self {
        Self {
            damage: PLAIN_WATER,
            ..Self::one(POTION)
        }
    }

    fn is_water_bottle(self) -> bool {
        (self.item, self.damage) == (POTION, PLAIN_WATER)
    }

    /// What is in a bottle, if anything is.
    pub fn potion(self) -> Option<&'static Potion> {
        let number = self.damage.checked_sub(1)?;
        holds_potion(self.item).then(|| POTIONS.get(usize::from(number)))?
    }
}

/// Tells clients which potion something holds.
pub(crate) fn write_potion(number: u16, p: &mut Writer) {
    p.varint(COMPONENT_POTION_CONTENTS);
    p.bool(true);
    p.varint(i32::from(number) - 1);
    p.put(&[0; 3]); // no colour, effects or name of its own
}

/// Finds out which potion a client in creative mode wants.
pub(crate) fn read_potion(value: &mut Reader) -> Option<u16> {
    let is_known = value.u8()? != 0;
    let number = is_known.then(|| value.varint())??;
    let number = usize::try_from(number).ok()?;
    (number < POTIONS.len()).then_some(number as u16 + 1)
}

/// What a bottle becomes when something is added in a brewing stand.
pub fn brew(bottle: Stack, added: u16) -> Option<Stack> {
    bottle.potion()?;
    let is_luck = |given: &Given| given.kind == LUCK;
    let item = match (bottle.item, added) {
        // Nothing can be done with luck.
        (_, GUNPOWDER | DRAGON_BREATH) if bottle.potion()?.effects.iter().any(is_luck) => {
            return None;
        }
        (POTION, GUNPOWDER) => SPLASH_POTION,
        (SPLASH_POTION, DRAGON_BREATH) => LINGERING_POTION,
        (TIPPED_ARROW, _) => return None,
        _ => {
            let key = (added, bottle.damage as u8 - 1);
            let row = BREWS
                .binary_search_by_key(&key, |row| (row.0, row.1))
                .ok()?;
            let damage = u16::from(BREWS[row].2) + 1;
            return Some(Stack { damage, ..bottle });
        }
    };
    Some(Stack { item, ..bottle })
}

/// Whether something can be added in a brewing stand.
pub fn is_added(item: u16) -> bool {
    let is_it = |row: &(u16, u8, u8)| row.0 == item;
    matches!(item, GUNPOWDER | DRAGON_BREATH) || BREWS.iter().any(is_it)
}

pub fn is_bottle(item: u16) -> bool {
    item == GLASS_BOTTLE || item != TIPPED_ARROW && holds_potion(item)
}

/// Whether something may be put into a slot of a brewing stand.
pub fn fits_stand(slot: usize, item: u16) -> bool {
    match slot {
        ..BOTTLES => is_bottle(item),
        ADDED => is_added(item),
        POWDER => item == BLAZE_POWDER,
        _ => false,
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets a player feel what was in a bottle, which someone else may have thrown.
    pub(crate) fn feel_potion(
        &mut self,
        slot: usize,
        potion: &Potion,
        share: f32,
        by: Option<&Foe>,
    ) {
        for given in potion.effects {
            self.feel_share(slot, given, share, by);
        }
    }

    /// Lets a player feel a weaker form of a potion. What lasts for some time is as strong as
    /// ever, but only lasts for a part of it.
    pub(crate) fn feel_part(
        &mut self,
        slot: usize,
        potion: &Potion,
        share: f32,
        part: u16,
        by: Option<&Foe>,
    ) {
        for given in potion.effects {
            match is_quick(given) {
                true => self.give_part(slot, given.kind, given.level, share, by),
                false => {
                    let ticks = (given.ticks / part).max(1);
                    self.give_effect(slot, given.kind, given.level, ticks);
                }
            }
        }
    }

    /// Gives a player a part of an effect: a part of the time, or if it only does something at
    /// once, a part of that.
    fn feel_share(&mut self, slot: usize, given: &Given, share: f32, by: Option<&Foe>) {
        let ticks = ticks_of(given, share);
        match given.kind {
            INSTANT_HEALTH | INSTANT_DAMAGE => {
                self.give_part(slot, given.kind, given.level, share, by);
            }
            _ if ticks > 0 => self.give_effect(slot, given.kind, given.level, ticks),
            _ => {}
        }
    }

    /// Lets an animal or a monster feel an effect for some ticks, or if it does everything at once,
    /// a share of it. For the undead, healing and hurting are the other way round.
    pub(crate) fn mob_feels(
        &mut self,
        mob: &mut Mob,
        shot: &Shot,
        given: &Given,
        share: f32,
        ticks: u16,
    ) {
        let heals = match given.kind {
            INSTANT_HEALTH => !mob.species.is_undead(),
            INSTANT_DAMAGE => mob.species.is_undead(),
            kind => return mob.feel(kind, given.level, ticks),
        };
        let amount = at_once(heals, given.level, share);
        if heals {
            mob.heal(amount);
            return;
        }
        let foe = self.foe_behind(shot);
        // If that can't be stored, the next change is.
        let _ = self.wound(mob, amount, DAMAGE_INDIRECT_MAGIC, Some(&foe));
    }

    /// Lets a thrown potion burst at the end of its way. `beside` is the place where it is then, if
    /// it hit a block, and that block. Everyone near it feels it, but less if they are further away.
    #[inline(never)]
    pub(crate) fn burst(
        &mut self,
        shot: &Shot,
        end: &Spot,
        number: u8,
        beside: Option<(Pos, Pos)>,
    ) -> Result<(), Failed> {
        const SPLASH: i32 = 2002;
        const SPLASH_AT_ONCE: i32 = 2007;
        const REACH: f32 = 4.0;
        // A bottle without anything in it looks like water.
        let potion = &POTIONS[usize::from(number.saturating_sub(1))];
        let (event, sound) = match potion.effects.iter().any(is_quick) {
            true => (SPLASH_AT_ONCE, 1054),
            false => (SPLASH, 1053),
        };
        self.event(None, event, shot.spot.cell, potion.colour);
        self.event(None, sound, shot.spot.cell, 0);
        if matches!(shot.kind, Kind::Lingering(_)) && !potion.effects.is_empty() {
            self.leave_cloud(shot.by, *end, number);
            return Ok(());
        }
        let is_water = u16::from(number) == PLAIN_WATER;
        let foe = self.foe_behind(shot);
        let margin = ((f32::from(shot.age) - 2.0) / 20.0).clamp(0.0, 0.3);
        for target in Target::all() {
            let Some((spot, size)) = self.place_of(target) else {
                continue;
            };
            let Some(away) = gap(end, &spot, size, margin).filter(|&away| away < REACH) else {
                continue;
            };
            let share = 1.0 - away / REACH;
            match target {
                Target::Player(slot) if is_water => {
                    if let Some(player) = &mut self.players[slot] {
                        player.body.fire = 0;
                    }
                }
                Target::Player(slot) => self.feel_potion(slot, potion, share, Some(&foe)),
                Target::Mob(i) => {
                    self.with_mob(i, |game, mob| {
                        if is_water {
                            mob.fire = 0;
                        }
                        for given in potion.effects {
                            game.mob_feels(mob, shot, given, share, ticks_of(given, share));
                        }
                    });
                }
            }
        }
        if let Some((at, hit)) = beside.filter(|_| is_water) {
            let sides = Direction::ALL.into_iter().filter(|s| s.is_horizontal());
            for place in [at, hit].into_iter().chain(sides.map(|side| at.next(side))) {
                self.douse(place)?;
            }
        }
        Ok(())
    }

    /// Puts out whatever burns in a place.
    fn douse(&mut self, at: Pos) -> Result<(), Failed> {
        let state = self.world.block(at);
        if is_fire(state) {
            self.event(None, EXTINGUISHED, at, 0);
            return self.change(at, AIR);
        }
        match Block::of(state).get(state, Property::Lit) {
            Some(TRUE) => self.put_out(at, state),
            _ => Ok(()),
        }
    }

    /// Fills an empty bottle with the water that a player looks at.
    pub(crate) fn fill_bottle(&mut self, slot: usize, hand: usize) -> Result<(), Failed> {
        let stops = |state| is_source(state) || Block::of(state).has(flags::SOLID);
        let Some(at) = self.look_for(slot, stops) else {
            return Ok(());
        };
        let state = self.world.block(at);
        if state == WATER || Block::of(state).get(state, Property::Waterlogged) == Some(TRUE) {
            self.take_water(slot, hand);
        }
        Ok(())
    }

    fn take_water(&mut self, slot: usize, hand: usize) {
        if let Some(player) = &self.players[slot] {
            self.play(SOUND_BOTTLE_FILL, NEUTRAL, player.at, 1.0, 1.0);
        }
        self.swap_one(slot, hand, Stack::water_bottle());
    }

    /// Fills a bottle from a cauldron, or empties it into one. Returns whether that is possible.
    pub(crate) fn use_bottle(&mut self, slot: usize, hand: usize, at: Pos) -> Result<bool, Failed> {
        const FULL: u8 = 2;
        let held = self.players[slot].as_ref().map(|p| p.inventory.get(hand));
        let held = held.unwrap_or_default();
        let state = self.world.block(at);
        let block = Block::of(state);
        let level = block.get(state, Property::Level);
        let with = |level| Block::of(WATER_CAULDRON).with(WATER_CAULDRON, Property::Level, level);
        match (held.item, block.default, level) {
            (GLASS_BOTTLE, WATER_CAULDRON, Some(level)) => {
                let left = level.checked_sub(1).map_or(CAULDRON, with);
                self.change(at, left)?;
                self.take_water(slot, hand);
            }
            (_, WATER_CAULDRON, Some(FULL)) => return Ok(false),
            (_, CAULDRON | WATER_CAULDRON, level) if held.is_water_bottle() => {
                self.change(at, with(level.map_or(0, |level| level + 1)))?;
                self.sound(None, SOUND_BOTTLE_EMPTY, at, 1.0, 1.0);
                self.swap_one(slot, hand, Stack::one(GLASS_BOTTLE));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Turns dirt into mud with a bottle of water.
    pub(crate) fn soak(
        &mut self,
        slot: usize,
        hand: usize,
        at: Pos,
        face: Direction,
    ) -> Result<(), Failed> {
        let held = self.players[slot].as_ref().map(|p| p.inventory.get(hand));
        let is_dirt = matches!(self.world.block(at), DIRT | COARSE_DIRT | ROOTED_DIRT);
        if face == Direction::Down || !is_dirt || !held.is_some_and(Stack::is_water_bottle) {
            return Ok(());
        }
        let above = Spot::on(at.next(Direction::Up));
        self.show_particles(PARTICLE_SPLASH, &above, [0.3, 0.0, 0.3], 1.0, 5);
        self.sound(None, SOUND_BOTTLE_EMPTY, at, 1.0, 1.0);
        self.swap_one(slot, hand, Stack::one(GLASS_BOTTLE));
        self.change(at, MUD)
    }
}

/// How far a bottle is away from someone, or nothing if they are too far above or below.
fn gap(bottle: &Spot, spot: &Spot, size: Size, margin: f32) -> Option<f32> {
    const HALF: f32 = 0.125;
    const HEIGHT: f32 = 0.25;
    const HIGHEST: f32 = 2.0;
    let [x, y, z] = bottle.to(spot);
    let side = |way: f32| (way.abs() - size.half - HALF - margin).max(0.0);
    let height = (y - HEIGHT).max(-y - size.height).max(0.0);
    let (x, z, y) = (side(x), side(z), (height - margin).max(0.0));
    (height <= HIGHEST).then(|| crate::math::root(x * x + y * y + z * z))
}

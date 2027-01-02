//! Effects that last for a while: poison, regeneration, slowness and others.
//!
//! The rules and numbers are those of the original game. Clients show most effects on their own as
//! soon as they know them, so only those are here that change something on the server. When a weaker
//! effect meets a stronger one of its kind, the original remembers it for later, which this doesn't.

use crate::{
    blocks::{Block, Blocks, Pos, flags, is_wet},
    body::{Cause, MAX_HEALTH, pos},
    edits::{Failed, Flash},
    fighting::{Foe, PLAYERS},
    game::{Game, Player},
    generated::{
        ids::{effect::*, registry::*},
        potions::POTIONS,
    },
    herds::Species,
    items::{ALL_EFFECTS, AWAY, Food},
    mobs::Mob,
    potions::Potion,
    terrain::MIN_Y,
};

/// How many effects someone can have at once. If there are more, the one that would end first goes.
pub const MOST: usize = 6;
/// The same for an animal or a monster.
pub const MOST_OF_MOB: usize = 2;
/// The time that an effect lasts which never ends. Only monsters can have one.
pub(crate) const FOREVER: u16 = u16::MAX;
/// More golden hearts than this can't be stored.
const MOST_GOLD: f32 = 400.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effect {
    pub kind: u8,
    /// Starts at 1.
    pub level: u8,
    /// In ticks. 0 if there is none.
    pub left: u16,
}

impl Effect {
    const NONE: Self = Self {
        kind: 0,
        level: 0,
        left: 0,
    };

    /// Whether something that happens every so many ticks is due. Each level doubles how often.
    fn is_due(&self, pause: u16) -> bool {
        let pause = pause.checked_shr(u32::from(self.level) - 1).unwrap_or(0);
        pause == 0 || self.left.is_multiple_of(pause)
    }

    /// As two numbers to store, which are below 2^15.
    pub(crate) fn numbers(&self) -> [u16; 2] {
        [
            u16::from(self.kind) << 8 | u16::from(self.level),
            self.left / 2,
        ]
    }

    pub(crate) fn from_numbers([what, left]: [u16; 2]) -> Self {
        let [kind, level] = what.to_be_bytes();
        match usize::from(kind) < NAMES.len() && level > 0 {
            true => Self {
                kind,
                level,
                left: left.saturating_mul(2),
            },
            false => Self::NONE,
        }
    }
}

/// All effects of someone. Each one keeps its place until it is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effects<const N: usize = MOST>(pub [Effect; N]);

impl<const N: usize> Default for Effects<N> {
    fn default() -> Self {
        Self([Effect::NONE; N])
    }
}

impl<const N: usize> Effects<N> {
    /// The kinds that there are.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = u8> {
        let all = self.0.iter().filter(|effect| effect.left > 0);
        all.map(|effect| effect.kind)
    }

    /// The bits for clients that stand for being invisible and for glowing.
    pub(crate) fn flags(&self) -> u8 {
        let looks = [INVISIBILITY, GLOWING].map(|kind| u8::from(self.has(kind)));
        looks[0] << 5 | looks[1] << 6
    }

    /// How strong an effect is, or 0 if there is none.
    pub fn level(&self, kind: u8) -> u8 {
        let mut found = self.0.iter().filter(|effect| effect.left > 0);
        found
            .find(|effect| effect.kind == kind)
            .map_or(0, |effect| effect.level)
    }

    pub fn has(&self, kind: u8) -> bool {
        self.level(kind) > 0
    }

    /// Adds an effect, unless there is a stronger or longer one of its kind.
    pub fn give(&mut self, new: Effect) {
        let is_same = |old: &&mut Effect| old.left > 0 && old.kind == new.kind;
        if let Some(old) = self.0.iter_mut().find(is_same) {
            if (new.level, new.left) > (old.level, old.left) {
                *old = new;
            }
            return;
        }
        if let Some(first) = self.0.iter_mut().min_by_key(|effect| effect.left) {
            *first = new;
        }
    }

    pub fn end(&mut self, kind: u8) {
        for effect in &mut self.0 {
            if effect.kind == kind || kind == ALL_EFFECTS {
                *effect = Effect::NONE;
            }
        }
    }
}

impl Mob {
    /// How much faster or slower effects make it.
    pub(crate) fn pace(&self) -> f32 {
        let level = |kind| f32::from(self.effects.level(kind));
        (1.0 + 0.2 * level(SPEED)) * (1.0 - 0.15 * level(SLOWNESS)).max(0.0)
    }

    /// How much more its blows hurt, or less.
    pub(crate) fn force(&self) -> f32 {
        let level = |kind| f32::from(self.effects.level(kind));
        3.0 * level(STRENGTH) - 4.0 * level(WEAKNESS)
    }

    /// Gives it an effect for some ticks, unless its species doesn't feel that.
    pub(crate) fn feel(&mut self, kind: u8, level: u8, ticks: u16) {
        let is_immune = match kind {
            POISON => self.species.is_undead() || self.species == Species::Spider,
            REGENERATION => self.species.is_undead(),
            _ => false,
        };
        if !is_immune && ticks > 0 {
            self.effects.give(Effect {
                kind,
                level,
                left: ticks,
            });
            self.change_looks();
        }
    }
}

impl Player {
    /// How many times the usual number of hits is possible.
    pub(crate) fn haste(&self) -> f32 {
        let change = |kind| f32::from(self.effects.level(kind)) * 0.1;
        ((1.0 + change(HASTE)) * (1.0 - change(MINING_FATIGUE))).max(0.0)
    }

    /// How many times as fast as usual the player breaks blocks.
    pub(crate) fn dig_speed(&self) -> f32 {
        let tired = (0..self.effects.level(MINING_FATIGUE)).fold(1.0, |speed, _| speed * 0.3);
        (1.0 + 0.2 * f32::from(self.effects.level(HASTE))) * tired
    }

    /// How much more a blow hurts, before anything else counts.
    pub(crate) fn force(&self) -> f32 {
        let level = |kind| f32::from(self.effects.level(kind));
        3.0 * level(STRENGTH) - 4.0 * level(WEAKNESS)
    }

    /// Takes the share of a blow away that effects and enchantments protect from. Returns what is left of it.
    pub(crate) fn shield_off(&mut self, amount: f32, cause: Cause) -> f32 {
        let held = match cause {
            Cause::Hunger | Cause::Own | Cause::Void => 0,
            _ => self.effects.level(RESISTANCE).min(5),
        };
        let amount = amount * (1.0 - 0.2 * f32::from(held));
        let amount = amount * self.charms.lets_through(cause);
        let by_gold = amount.min(self.body.gold);
        self.body.gold -= by_gold;
        amount - by_gold
    }
}

impl<F: Flash> Game<'_, F> {
    /// Gives a player an effect for some ticks, starting at level 1. Some of them only do something
    /// once, at this moment.
    pub(crate) fn give_effect(&mut self, slot: usize, kind: u8, level: u8, ticks: u16) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        if player.death.is_some() {
            return;
        }
        let body = &mut player.body;
        match kind {
            INSTANT_HEALTH | INSTANT_DAMAGE => self.give_part(slot, kind, level, 1.0, None),
            SATURATION => body.fill_up(level, 2.0 * f32::from(level)),
            _ => {
                let effect = Effect {
                    kind,
                    level,
                    left: ticks,
                };
                player.effects.give(effect);
                if kind == ABSORPTION {
                    body.gold = body.gold.max(4.0 * f32::from(level)).min(MOST_GOLD);
                }
            }
        }
    }

    /// Heals or hurts a player at once, with a part of the strength that it has at most. `by` is
    /// whoever did it, if it was somebody else.
    pub(crate) fn give_part(
        &mut self,
        slot: usize,
        kind: u8,
        level: u8,
        share: f32,
        by: Option<&Foe>,
    ) {
        let heals = kind == INSTANT_HEALTH;
        let amount = at_once(heals, level, share);
        if !heals {
            let cause = if by.is_some() {
                Cause::Spell
            } else {
                Cause::Magic
            };
            self.hurt(slot, cause, amount, by);
        } else if let Some(player) = &mut self.players[slot]
            && player.death.is_none()
        {
            player.body.health = (player.body.health + amount).min(MAX_HEALTH);
        }
    }

    pub(crate) fn end_effect(&mut self, slot: usize, kind: u8) {
        if let Some(player) = &mut self.players[slot] {
            player.effects.end(kind);
            if !player.effects.has(ABSORPTION) {
                player.body.gold = 0.0;
            }
        }
    }

    /// Everything that food does besides feeding a player.
    pub(crate) fn feel_food(&mut self, slot: usize, food: &Food) {
        for given in food.effects {
            if self.random.below(100) >= given.percent.into() {
                continue;
            }
            match (given.kind, given.ticks) {
                (AWAY, _) => self.whisk_away(slot),
                (kind, 0) => self.end_effect(slot, kind),
                (kind, ticks) => self.give_effect(slot, kind, given.level, ticks),
            }
        }
    }

    /// Lets one tick of all effects pass. Returns what hurts, and how much.
    pub(crate) fn feel_effects(player: &mut Player) -> Option<(Cause, f32)> {
        let Player { effects, body, .. } = player;
        let mut harm = None;
        for effect in &mut effects.0 {
            if effect.left == 0 {
                continue;
            }
            match effect.kind {
                REGENERATION if effect.is_due(50) => {
                    body.health = (body.health + 1.0).min(MAX_HEALTH);
                }
                POISON if effect.is_due(25) && body.health > 1.0 => {
                    harm = Some((Cause::Magic, 1.0));
                }
                WITHER if effect.is_due(40) => harm = Some((Cause::Wither, 1.0)),
                HUNGER => body.exhaust(0.005 * f32::from(effect.level)),
                ABSORPTION if body.gold <= 0.0 => effect.left = 1,
                _ => {}
            }
            effect.left -= 1;
            if effect.left == 0 {
                if effect.kind == ABSORPTION {
                    body.gold = 0.0;
                }
                *effect = Effect::NONE;
            }
        }
        body.breathes = effects.has(WATER_BREATHING);
        harm
    }

    /// Lets one tick of the effects of an animal or a monster pass.
    pub(crate) fn mob_feels_on(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        let mut harm = None;
        let mut heals = false;
        for i in 0..MOST_OF_MOB {
            let effect = &mut mob.effects.0[i];
            if effect.left == 0 {
                continue;
            }
            // What never ends needs another clock.
            let lasts = effect.left == FOREVER;
            let now = match lasts {
                true => Effect {
                    left: self.ticks as u16,
                    ..*effect
                },
                false => *effect,
            };
            match effect.kind {
                REGENERATION => heals |= now.is_due(50),
                POISON if now.is_due(25) && mob.health > 1.0 => harm = Some(DAMAGE_MAGIC),
                WITHER if now.is_due(40) => harm = Some(DAMAGE_WITHER),
                _ => {}
            }
            if !lasts {
                effect.left -= 1;
                if effect.left == 0 {
                    *effect = Effect::NONE;
                    mob.change_looks();
                }
            }
        }
        if heals {
            mob.heal(1.0);
        }
        match harm {
            Some(kind) => self.harm(mob, 1.0, kind),
            None => Ok(()),
        }
    }

    /// Moves a player to a random place nearby, if there is a good one.
    #[inline(never)]
    fn whisk_away(&mut self, slot: usize) {
        const TRIES: usize = 16;
        const AROUND: u32 = 16;
        const PARTS: u32 = 1000;
        let Some(from) = self.players[slot].as_ref().map(|player| player.at) else {
            return;
        };
        for _ in 0..TRIES {
            let to = from.map(|c| {
                let side = f64::from(self.random.below(AROUND * PARTS)) / f64::from(PARTS);
                c + side - f64::from(AROUND) / 2.0
            });
            let mut at = pos(to);
            at.y = at.y.clamp(MIN_Y, MIN_Y + 383);
            let blocks = |state| Block::of(state).has(flags::SOLID) || is_wet(state);
            let is_ground = |state: u16| Block::of(state).has(flags::SOLID);
            while at.y > MIN_Y && !is_ground(self.world.block(below(at))) {
                at.y -= 1;
            }
            let above = Pos { y: at.y + 1, ..at };
            let is_free = [at, above].iter().all(|&at| !blocks(self.world.block(at)));
            if at.y == MIN_Y || !is_free {
                continue;
            }
            let Some(player) = &mut self.players[slot] else {
                return;
            };
            let to = [to[0], f64::from(at.y), to[2]];
            player.put_at(to);
            self.play(SOUND_CHORUS_FRUIT_TELEPORT, PLAYERS, from, 1.0, 1.0);
            self.play(SOUND_CHORUS_FRUIT_TELEPORT, PLAYERS, to, 1.0, 1.0);
            return;
        }
    }
}

/// The colour of the swirls around someone with an effect.
pub(crate) fn colour(kind: u8) -> i32 {
    const OPAQUE: i32 = 0xFF << 24;
    let is_it = |potion: &&Potion| matches!(potion.effects, [given] if given.kind == kind);
    match kind {
        GLOWING => OPAQUE | 0x94_A0_61,
        HUNGER => OPAQUE | 0x58_76_53,
        WITHER => OPAQUE | 0x73_61_56,
        HASTE => OPAQUE | 0xD9_C0_43,
        MINING_FATIGUE => OPAQUE | 0x4A_42_17,
        RESISTANCE => OPAQUE | 0x91_46_F0,
        _ => POTIONS.iter().find(is_it).map_or(OPAQUE, |p| p.colour),
    }
}

/// How much an effect heals or hurts that only does something at once.
pub(crate) fn at_once(heals: bool, level: u8, share: f32) -> f32 {
    let most = if heals { 4 } else { 6 } << (level.clamp(1, 16) - 1);
    (most as f32 * share + 0.5) as i32 as f32
}

fn below(at: Pos) -> Pos {
    Pos { y: at.y - 1, ..at }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn effect(kind: u8, level: u8, left: u16) -> Effect {
        Effect { kind, level, left }
    }

    #[test]
    fn the_better_effect_counts() {
        let mut effects: Effects = Effects::default();
        assert!(!effects.has(SPEED), "the first kind has the number 0");
        effects.give(effect(SPEED, 1, 100));
        effects.give(effect(POISON, 2, 50));
        assert_eq!(
            [SPEED, POISON, HUNGER].map(|kind| effects.level(kind)),
            [1, 2, 0]
        );
        effects.give(effect(POISON, 1, 500)); // weaker
        effects.give(effect(SPEED, 1, 50)); // shorter
        assert_eq!(
            effects.0[..2],
            [effect(SPEED, 1, 100), effect(POISON, 2, 50)]
        );
        effects.give(effect(POISON, 3, 10));
        effects.give(effect(SPEED, 1, 200));
        assert_eq!(
            effects.0[..2],
            [effect(SPEED, 1, 200), effect(POISON, 3, 10)]
        );
        for (i, kind) in [HUNGER, HASTE, LUCK, WITHER, GLOWING]
            .into_iter()
            .enumerate()
        {
            effects.give(effect(kind, 1, 1000 + i as u16));
        }
        assert!(!effects.has(POISON), "it would have ended first");
        effects.end(SPEED);
        assert!(!effects.has(SPEED) && effects.has(GLOWING));
        effects.end(ALL_EFFECTS);
        assert_eq!(effects, Effects::default());
    }

    #[test]
    fn effects_can_be_stored() {
        for old in [
            effect(SPEED, 1, 2),
            effect(POISON, 255, 64_000),
            Effect::NONE,
        ] {
            let numbers = old.numbers();
            assert!(numbers.iter().all(|&number| number < 1 << 15));
            assert_eq!(Effect::from_numbers(numbers), old);
        }
        assert_eq!(Effect::from_numbers([0x7FFF; 2]), Effect::NONE);
    }

    #[test]
    fn stronger_effects_come_more_often() {
        let count = |level| {
            let all = 1..=200;
            all.filter(|&left| effect(REGENERATION, level, left).is_due(50))
                .count()
        };
        assert_eq!([1, 2, 3, 6, 7, 40].map(count), [4, 8, 16, 200, 200, 200]);
    }
}

//! Maces, which hurt more the further their owner has fallen, and totems, which save a life.
//!
//! The rules and numbers are those of the original game.

use crate::{
    body::Cause,
    edits::Flash,
    effects::Effects,
    enchantments::{
        Enchantments,
        kind::{DENSITY, WIND_BURST},
    },
    fighting::{PLAYERS, Target},
    game::{Game, Player},
    generated::{
        feats::ADVENTURE_TOTEM_OF_UNDYING,
        ids::{
            effect::{ABSORPTION, FIRE_RESISTANCE, REGENERATION},
            item::{MACE, TOTEM_OF_UNDYING},
            registry::*,
        },
    },
    inventory::OTHER_HAND,
    math::root,
    pets::mark,
    walking::Spot,
};

/// From here on, a fall makes a blow with a mace harder.
const LEAST_FALL: f32 = 1.5;
/// From here on, everyone around is thrown twice as far.
const HARD: f32 = 5.0;

/// How much more a mace hurts after a fall.
fn smash(fall: f32, density: u8) -> f32 {
    let more = if fall <= 3.0 {
        4.0 * fall
    } else if fall <= 8.0 {
        12.0 + 2.0 * (fall - 3.0)
    } else {
        22.0 + fall - 8.0
    };
    more + 0.5 * f32::from(density) * fall
}

impl Player {
    /// How far the player has fallen, if that is enough to smash someone with what they hold.
    pub(crate) fn smashes(&self) -> Option<f32> {
        let fall = (self.body.peak - self.at[1]) as f32;
        let falls = self.is_falling() && fall > LEAST_FALL;
        (falls && self.inventory.held().item == MACE).then_some(fall)
    }
}

/// How much more someone is hurt by a blow with a mace at the end of a fall.
pub(crate) fn weight(fall: Option<f32>, magic: &Enchantments) -> f32 {
    fall.map_or(0.0, |fall| smash(fall, magic.level(DENSITY)))
}

impl<F: Flash> Game<'_, F> {
    /// Everything else that happens after a fall of some height has ended on someone with a mace:
    /// it doesn't hurt whoever fell, and throws back everyone around.
    #[inline(never)]
    pub(crate) fn has_smashed(
        &mut self,
        slot: usize,
        target: Target,
        spot: &Spot,
        fall: f32,
        magic: &Enchantments,
    ) {
        const DUST: i32 = 2013;
        const MUCH: i32 = 750;
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        player.drift_or_impact(ticks).speed[1] = 0.01;
        player.body.land_softly(player.at[1]);
        let at = player.at;
        let sound = match self.stands(target) {
            true if fall > HARD => SOUND_MACE_SMASH_GROUND_HEAVY,
            true => SOUND_MACE_SMASH_GROUND,
            false => SOUND_MACE_SMASH_AIR,
        };
        self.play(sound, PLAYERS, at, 1.0, 1.0);
        let mut below = *spot;
        below.rise(-0.2);
        self.event(None, DUST, below.cell, MUCH);
        self.scatter(slot, target, spot, fall);
        let burst = magic.level(WIND_BURST);
        if burst > 0 {
            self.gust(slot, burst);
        }
    }

    fn stands(&self, target: Target) -> bool {
        match target {
            Target::Player(slot) => self.players[slot]
                .as_ref()
                .is_some_and(|p| p.body.on_ground),
            Target::Mob(i) => {
                let mob = self.mobs.list()[i].as_ref();
                mob.is_some_and(|mob| mob.motion.on_ground)
            }
        }
    }

    /// Throws back everyone around the target of a mace.
    fn scatter(&mut self, slot: usize, target: Target, spot: &Spot, fall: f32) {
        const REACH: f32 = 3.5;
        const FORCE: f32 = 0.7;
        const UP: f32 = 0.7;
        for other in Target::all() {
            if other == target || other == Target::Player(slot) || self.is_exempt(slot, other) {
                continue;
            }
            let Some((place, _)) = self.place_of(other) else {
                continue;
            };
            let way = spot.to(&place);
            let far = root(way.iter().map(|c| c * c).sum());
            if far > REACH || far < 0.001 {
                continue;
            }
            let twice = if fall > HARD { 2.0 } else { 1.0 };
            let force = (REACH - far) * FORCE * twice / far;
            self.shove(other, [way[0] * force, UP, way[2] * force]);
        }
    }

    /// Whether a blow on the ground doesn't throw someone: those who fly, and the player's pets.
    fn is_exempt(&self, slot: usize, other: Target) -> bool {
        match other {
            Target::Player(other) => self.players[other].as_ref().is_some_and(|p| p.flying),
            Target::Mob(i) => {
                let (mob, player) = (self.mobs.list()[i].as_ref(), self.players[slot].as_ref());
                mob.zip(player)
                    .is_some_and(|(mob, player)| mob.bond.owner == mark(&player.name))
            }
        }
    }

    /// Lets a gust of wind throw everyone up and away, also the player themselves.
    #[inline(never)]
    fn gust(&mut self, slot: usize, level: u8) {
        const STRENGTH: f32 = 3.5;
        let Some(player) = &self.players[slot] else {
            return;
        };
        let more = match level {
            1 => 1.2,
            2 => 1.75,
            _ => 2.2,
        };
        let (at, middle) = (player.at, Spot::new(player.at));
        self.show_particles(PARTICLE_GUST, &middle, [0.0; 3], 0.0, 1);
        self.play(SOUND_WIND_CHARGE_WIND_BURST, PLAYERS, at, 4.0, 1.0);
        for target in Target::all() {
            let Some((spot, size)) = self.place_of(target) else {
                continue;
            };
            let force = self.force(&middle, &spot, size, STRENGTH) * more;
            let is_flying = self.is_exempt(slot, target) && matches!(target, Target::Player(_));
            if force <= 0.0 || is_flying {
                continue;
            }
            let mut head = spot;
            head.rise(size.height * 0.9);
            let way = middle.to(&head);
            let long = root(way.iter().map(|c| c * c).sum()).max(0.01);
            self.shove(target, way.map(|c| c / long * force));
        }
    }

    /// Lets a totem save a player who would have died. Returns whether there is one.
    #[inline(never)]
    pub(crate) fn cheat_death(&mut self, slot: usize, cause: Cause) -> bool {
        const SAVES: u8 = 35;
        let Some(player) = &mut self.players[slot] else {
            return false;
        };
        let hands = [player.inventory.hand(false), OTHER_HAND];
        let is_totem = |hand: &usize| player.inventory.get(*hand).item == TOTEM_OF_UNDYING;
        let Some(hand) = hands.into_iter().find(is_totem) else {
            return false;
        };
        if matches!(cause, Cause::Own | Cause::Void) {
            return false;
        }
        player.body.health = 1.0;
        player.effects = Effects::default();
        player.body.gold = 0.0;
        player.achieve(ADVENTURE_TOTEM_OF_UNDYING);
        let id = player.id as u16;
        self.consume(slot, hand, 0);
        for (kind, level, ticks) in [
            (REGENERATION, 2, 900),
            (ABSORPTION, 2, 100),
            (FIRE_RESISTANCE, 1, 800),
        ] {
            self.give_effect(slot, kind, level, ticks);
        }
        self.tell(id, SAVES);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers are from the Minecraft Wiki: 4 for each of the first 3 blocks, 2 for each of the
    /// next 5, and 1 for all others.
    #[test]
    fn a_longer_fall_hurts_more() {
        let cases = [
            (2.0, 0, 8.0),
            (3.0, 0, 12.0),
            (8.0, 0, 22.0),
            (20.0, 0, 34.0),
            (20.0, 5, 84.0),
        ];
        for (fall, density, expected) in cases {
            assert_eq!(smash(fall, density), expected, "{fall} {density}");
        }
    }
}

//! Shooting with bows, and throwing things.

use crate::{
    edits::Flash,
    enchantments::kind::{FLAME, INFINITY, POWER, PUNCH},
    fighting::PLAYERS,
    game::{Game, Mode, Player},
    generated::ids::{
        item::{
            BLUE_EGG, BROWN_EGG, EGG, ENDER_PEARL, EXPERIENCE_BOTTLE, LINGERING_POTION, SNOWBALL,
            SPLASH_POTION,
        },
        registry::{
            SOUND_ARROW_SHOOT, SOUND_EGG_THROW, SOUND_ENDER_PEARL_THROW,
            SOUND_EXPERIENCE_BOTTLE_THROW, SOUND_LINGERING_POTION_THROW, SOUND_SNOWBALL_THROW,
            SOUND_SPLASH_POTION_THROW,
        },
    },
    herds::Climate,
    inventory::{Inventory, OTHER_HAND},
    math::root,
    mobs::NEUTRAL,
    shots::{Keep, Kind, Shot, Tip, is_arrow},
    view,
    walking::Spot,
};

/// For how many ticks a player can't throw another ender pearl.
pub const PEARL_PAUSE: u16 = 20;

/// Where the player carries the next arrow for a bow.
pub fn next_arrow(inventory: &Inventory) -> Option<usize> {
    const HOTBAR: core::ops::Range<usize> = 36..45;
    const REST: core::ops::Range<usize> = 9..36;
    let hands = [OTHER_HAND, inventory.hand(false)].into_iter();
    let mut places = hands.chain(HOTBAR).chain(REST);
    places.find(|&place| is_arrow(inventory.get(place).item))
}

/// How far a bow is drawn after some ticks, from 0 to 1.
fn strain(ticks: u32) -> f32 {
    const LONGEST: u32 = 20;
    let time = ticks.min(LONGEST) as f32 / LONGEST as f32;
    (time * time + time * 2.0) / 3.0
}

impl Player {
    /// How far the player has just moved, in blocks per tick.
    pub(crate) fn pace(&self, ticks: u32) -> [f32; 3] {
        const FASTEST: f32 = 2.0;
        match self.stance.moved {
            Some((way, when)) if ticks.wrapping_sub(when) <= 1 => {
                way.map(|c| c.clamp(-FASTEST, FASTEST))
            }
            _ => [0.0; 3],
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets go of a bow that was drawn since some tick.
    pub(crate) fn release(&mut self, slot: usize, hand: usize, since: u32) {
        const LEAST: f32 = 0.1;
        const SPEED: f32 = 3.0;
        let strain = strain(self.ticks.wrapping_sub(since));
        let magic = self.charms_in(slot, hand);
        let Some(player) = self.players[slot].as_ref().filter(|_| strain >= LEAST) else {
            return;
        };
        let creative = player.mode == Mode::Creative;
        let place = next_arrow(&player.inventory);
        if place.is_none() && !creative {
            return;
        }
        let tip = place.map_or(Tip::Plain, |place| Tip::of(player.inventory.get(place)));
        let at = player.at;
        let Some(mut shot) = self.thrown(slot, Kind::Arrow, strain * SPEED) else {
            return;
        };
        shot.critical = strain >= 1.0;
        shot.tip = tip;
        if magic.level(POWER) > 0 {
            shot.harm += 0.5 + 0.5 * f32::from(magic.level(POWER));
        }
        shot.punch = magic.level(PUNCH);
        if magic.level(FLAME) > 0 {
            shot.fire = u8::MAX;
        }
        let is_endless = magic.level(INFINITY) > 0 && tip == Tip::Plain;
        shot.keep = if creative || is_endless {
            Keep::Creative
        } else {
            Keep::Everyone
        };
        self.shoot(shot);
        if let (Some(place), false) = (place, creative) {
            if !is_endless {
                self.consume(slot, place, 0);
            }
            self.wear(slot, hand, 1);
        }
        let pitch = 1.0 / (1.2 + self.random.up_to(0.4)) + strain * 0.5;
        self.play(SOUND_ARROW_SHOOT, PLAYERS, at, 1.0, pitch);
    }

    /// Throws an item, if it is one for that. Returns whether it is.
    pub(crate) fn throw(&mut self, slot: usize, hand: usize, item: u16) -> bool {
        let (kind, sound, group) = match item {
            SNOWBALL => (Kind::Snowball, SOUND_SNOWBALL_THROW, NEUTRAL),
            EGG => (Kind::Egg(Climate::Temperate), SOUND_EGG_THROW, PLAYERS),
            BROWN_EGG => (Kind::Egg(Climate::Warm), SOUND_EGG_THROW, PLAYERS),
            BLUE_EGG => (Kind::Egg(Climate::Cold), SOUND_EGG_THROW, PLAYERS),
            ENDER_PEARL => (Kind::Pearl, SOUND_ENDER_PEARL_THROW, NEUTRAL),
            EXPERIENCE_BOTTLE => (Kind::Bottle, SOUND_EXPERIENCE_BOTTLE_THROW, NEUTRAL),
            SPLASH_POTION => (Kind::Potion(0), SOUND_SPLASH_POTION_THROW, PLAYERS),
            LINGERING_POTION => (Kind::Lingering(0), SOUND_LINGERING_POTION_THROW, NEUTRAL),
            _ => return false,
        };
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return true;
        };
        let inside = player.inventory.get(hand).damage as u8;
        let kind = match kind {
            Kind::Potion(_) => Kind::Potion(inside),
            Kind::Lingering(_) => Kind::Lingering(inside),
            kind => kind,
        };
        let at = player.at;
        if kind == Kind::Pearl {
            let is_ready = |since: u32| ticks.wrapping_sub(since) >= PEARL_PAUSE.into();
            if !player.stance.threw_pearl.is_none_or(is_ready) {
                return true;
            }
            player.stance.threw_pearl = Some(ticks);
            player.stance.has_thrown_pearl = true;
        }
        let speed = match kind {
            Kind::Bottle => 0.7,
            Kind::Potion(_) | Kind::Lingering(_) => 0.5,
            _ => 1.5,
        };
        if let Some(shot) = self.thrown(slot, kind, speed) {
            self.shoot(shot);
            self.consume(slot, hand, 0);
            let pitch = 0.4 / (0.8 + self.random.up_to(0.4));
            self.play(sound, group, at, 0.5, pitch);
        }
        true
    }

    /// Something that leaves a player's hands to where they look.
    pub(crate) fn thrown(&mut self, slot: usize, kind: Kind, speed: f32) -> Option<Shot> {
        const SPREAD: f32 = 0.0172275;
        const HEIGHT: f64 = 0.1;
        let player = self.players[slot].as_ref()?;
        let [x, y, z] = player.eyes();
        let from = Spot::new([x, y - HEIGHT, z]);
        let [px, py, pz] = player.pace(self.ticks);
        let pace = [px, if player.body.on_ground { 0.0 } else { py }, pz];
        let by = player.id as u16;
        let mut way = view::direction(player.yaw, player.pitch);
        if matches!(kind, Kind::Bottle | Kind::Potion(_) | Kind::Lingering(_)) {
            /// In degrees. It flies in a higher curve.
            const UP: f32 = 20.0;
            let [_, y, _] = view::direction(player.yaw, player.pitch - UP);
            way[1] = y;
            let long = root(way.iter().map(|c| c * c).sum());
            way = way.map(|c| c / long);
        }
        for (c, pace) in way.iter_mut().zip(pace) {
            let mut part = || self.random.up_to(1.0);
            *c = (*c + (part() - part()) * SPREAD) * speed + pace;
        }
        Some(Shot::new(kind, by, from, way))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_a_bow_takes_a_second() {
        let cases = [(0, 0.0), (2, 0.07), (3, 0.1075), (10, 0.416_667), (20, 1.0)];
        for (ticks, expected) in cases {
            assert!((strain(ticks) - expected).abs() < 1e-5, "{ticks}");
        }
        assert_eq!(strain(1000), 1.0);
    }
}

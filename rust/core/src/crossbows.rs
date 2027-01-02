//! Crossbows: loading them, which takes time but is kept, and shooting.
//!
//! The rules and numbers are those of the original game. Rockets don't fit into them yet.

use crate::{
    bows::next_arrow,
    edits::{Failed, Flash},
    enchantments::kind::{MULTISHOT, PIERCING, QUICK_CHARGE},
    fighting::PLAYERS,
    game::{Game, Mode},
    generated::{feats::ADVENTURE_OL_BETSY, ids::registry::*},
    inventory::Stack,
    math::root,
    shots::{Keep, Kind, Shot, Tip},
    view,
    walking::Spot,
};

/// How many arrows leave a crossbow at once.
pub(crate) fn arrows(multishot: u8) -> u8 {
    match multishot {
        0 => 1,
        _ => 3,
    }
}

impl<F: Flash> Game<'_, F> {
    /// Goes on with loading the crossbow in a hand, which began at some tick.
    #[inline(never)]
    pub(crate) fn load_crossbow(&mut self, slot: usize, hand: usize, since: u32) {
        const LONGEST: u32 = 25;
        const FASTER: u32 = 5;
        let Some(player) = &self.players[slot] else {
            return;
        };
        let stack = player.inventory.get(hand);
        if stack.is_loaded() {
            return;
        }
        let (at, creative) = (player.at, player.mode == Mode::Creative);
        let place = next_arrow(&player.inventory);
        let arrow = place.map_or(Stack::default(), |place| player.inventory.get(place));
        let level = self.charms_in(slot, hand).level(QUICK_CHARGE);
        let time = LONGEST.saturating_sub(FASTER * u32::from(level));
        let held = self.ticks.wrapping_sub(since);
        // Whether a part of the time is over just now.
        let passes = |parts: u32| held * parts >= time && (held.max(1) - 1) * parts < time;
        if held < time {
            const QUIET: f32 = 0.5;
            if passes(5) {
                let sound = match level {
                    0 => SOUND_CROSSBOW_LOADING_START,
                    1 => SOUND_CROSSBOW_QUICK_CHARGE_1,
                    2 => SOUND_CROSSBOW_QUICK_CHARGE_2,
                    _ => SOUND_CROSSBOW_QUICK_CHARGE_3,
                };
                self.play(sound, PLAYERS, at, QUIET, 1.0);
            }
            if level == 0 && passes(2) {
                self.play(SOUND_CROSSBOW_LOADING_MIDDLE, PLAYERS, at, QUIET, 1.0);
            }
            return;
        }
        if place.is_none() && !creative {
            return;
        }
        let mut extra = self.world.edits.extra(stack);
        extra.loaded = Tip::of(arrow).load();
        let Ok(Some(loaded)) = self.world.edits.with_extra(stack, &extra) else {
            return; // it can't be stored
        };
        if let Some(player) = &mut self.players[slot] {
            player.inventory.put(hand, loaded);
        }
        if let Some(place) = place {
            self.consume(slot, place, 0);
        }
        let pitch = 1.0 / (1.0 + self.random.up_to(0.5)) + 0.2;
        self.play(SOUND_CROSSBOW_LOADING_END, PLAYERS, at, 1.0, pitch);
    }

    /// Shoots with the loaded crossbow in a hand.
    #[inline(never)]
    pub(crate) fn shoot_crossbow(&mut self, slot: usize, hand: usize) -> Result<(), Failed> {
        /// Those of 10 degrees, the angle between two arrows.
        const COS: f32 = 0.984_807_7;
        const SIN: f32 = 0.173_648_18;
        const SPREAD: f32 = 0.0172275;
        const SPEED: f32 = 3.15;
        const HEIGHT: f64 = 0.1;
        let Some(player) = &self.players[slot] else {
            return Ok(());
        };
        let stack = player.inventory.get(hand);
        let (at, id, creative) = (player.at, player.id, player.mode == Mode::Creative);
        let [x, y, z] = player.eyes();
        let from = Spot::new([x, y - HEIGHT, z]);
        let ahead = view::direction(player.yaw, player.pitch);
        let up = view::direction(player.yaw, player.pitch - 90.0);
        let aside = [
            up[1] * ahead[2] - up[2] * ahead[1],
            up[2] * ahead[0] - up[0] * ahead[2],
            up[0] * ahead[1] - up[1] * ahead[0],
        ];
        let extra = self.world.edits.extra(stack);
        let mut empty = extra;
        empty.loaded = 0;
        let Some(empty) = self.world.edits.with_extra(stack, &empty)? else {
            return Ok(());
        };
        if let Some(player) = &mut self.players[slot] {
            player.inventory.put(hand, empty);
        }
        let magic = extra.enchantments;
        let piercing = magic.level(PIERCING);
        let count = arrows(magic.level(MULTISHOT));
        for (i, side) in (0..count).zip([0.0, -SIN, SIN]) {
            let straight = if i == 0 { 1.0 } else { COS };
            let way = [0, 1, 2].map(|axis| ahead[axis] * straight + aside[axis] * side);
            let long = root(way.iter().map(|c| c * c).sum());
            let mut part = || self.random.up_to(1.0);
            let way = way.map(|c| (c / long + (part() - part()) * SPREAD) * SPEED);
            let mut shot = Shot::new(Kind::Arrow, id as u16, from, way);
            (shot.critical, shot.is_bolt) = (true, true);
            shot.tip = Tip::loaded(extra.loaded);
            shot.passes = if piercing > 0 { piercing + 2 } else { 0 };
            shot.keep = match i == 0 && !creative {
                true => Keep::Everyone,
                false => Keep::Creative,
            };
            self.shoot(shot);
            let pitch = match i {
                0 => 1.0,
                _ => {
                    let higher = if i == 1 { 0.63 } else { 0.43 };
                    1.0 / (1.8 + self.random.up_to(0.5)) + higher
                }
            };
            self.play(SOUND_CROSSBOW_SHOOT, PLAYERS, at, 1.0, pitch);
        }
        if !creative {
            self.wear(slot, hand, count);
        }
        self.achieve(slot, ADVENTURE_OL_BETSY);
        Ok(())
    }
}

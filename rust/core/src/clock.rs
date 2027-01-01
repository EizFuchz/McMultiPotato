//! The time of day and the weather, which decide how bright it is outside, and when monsters come.
//!
//! The clock only runs while someone plays.

use crate::{
    bytes::{Put, Writer},
    difficulty::Difficulty,
    edits::{Edits, Failed, Flash, kept},
    generated::ids::{
        packet::play::clientbound::{CHANGE_DIFFICULTY, SET_TIME},
        registry::CLOCK_OVERWORLD,
    },
    mining::Random,
    weather::{Weather, Wish},
};

/// Ticks in a day.
pub const DAY: u32 = 24_000;

/// Stored numbers can't be much larger than this many bits allow, so the time needs three of them.
const PART_BITS: u32 = 15;

/// What a world's rules are stored as.
const RULE_PEACEFUL: u16 = 1;
const RULE_KEEP_INVENTORY: u16 = 2;
const RULE_NO_LOCATOR_BAR: u16 = 4;
const RULE_EASY: u16 = 8;
const RULE_HARD: u16 = 16;
const RULE_NO_GRIEFING: u16 = 32;
const RULE_CONFETTI: u16 = 64;

/// Something that players decide with `/gamerule`. All but the confetti is from the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    KeepInventory,
    LocatorBar,
    MobGriefing,
    CreeperConfetti,
}

impl Rule {
    /// Finds a rule by the original's name, or by the one that it had in older versions.
    pub fn of(name: &str) -> Option<Self> {
        Some(match name {
            "keep_inventory" | "keepInventory" => Self::KeepInventory,
            "locator_bar" | "locatorBar" => Self::LocatorBar,
            "mob_griefing" | "mobGriefing" => Self::MobGriefing,
            "creeper_confetti" => Self::CreeperConfetti,
            _ => return None,
        })
    }

    /// What it means for players.
    pub fn meaning(self, is_on: bool) -> &'static str {
        match (self, is_on) {
            (Self::KeepInventory, true) => "Players keep their items when they die",
            (Self::KeepInventory, false) => "Players lose their items when they die",
            (Self::LocatorBar, true) => "Players see on a bar where the others are",
            (Self::LocatorBar, false) => "Players don't see on a bar where the others are",
            (Self::MobGriefing, true) => "Animals and monsters can change blocks",
            (Self::MobGriefing, false) => "Animals and monsters leave all blocks alone",
            (Self::CreeperConfetti, true) => "Creepers burst into confetti, which hurts nobody",
            (Self::CreeperConfetti, false) => "Creepers explode",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// Ticks since the first day began.
    time: u32,
    pub difficulty: Difficulty,
    /// Whether the dead keep their items and experience.
    pub keep_inventory: bool,
    /// Whether clients show in which directions the other players are.
    pub locator_bar: bool,
    /// Whether animals and monsters can change blocks.
    pub mob_griefing: bool,
    /// Whether creepers burst into confetti instead of exploding.
    pub creeper_confetti: bool,
    pub weather: Weather,
}

impl Clock {
    /// In the morning of the first day.
    pub const fn new() -> Self {
        Self {
            time: 1000,
            difficulty: Difficulty::Normal,
            keep_inventory: false,
            locator_bar: true,
            mob_griefing: true,
            creeper_confetti: false,
            weather: Weather::new(),
        }
    }

    /// The time when the world was used last.
    pub fn load<F: Flash>(edits: &mut Edits<F>) -> Self {
        let mut numbers = [0; 4];
        let is_known = edits.load_numbers(kept::CLOCK, &mut numbers).is_ok() && numbers != [0; 4];
        if !is_known {
            return Self::new();
        }
        let mut weather = [0; Weather::NUMBERS];
        if edits.load_numbers(kept::WEATHER, &mut weather).is_err() {
            weather.fill(0);
        }
        let [low, middle, rules, high] = numbers;
        let parts = [high, middle, low].map(u32::from);
        let time = parts
            .iter()
            .fold(0, |time: u32, part| (time << PART_BITS).wrapping_add(*part));
        Self {
            time,
            difficulty: match rules {
                _ if rules & RULE_PEACEFUL != 0 => Difficulty::Peaceful,
                _ if rules & RULE_EASY != 0 => Difficulty::Easy,
                _ if rules & RULE_HARD != 0 => Difficulty::Hard,
                _ => Difficulty::Normal,
            },
            keep_inventory: rules & RULE_KEEP_INVENTORY != 0,
            locator_bar: rules & RULE_NO_LOCATOR_BAR == 0,
            mob_griefing: rules & RULE_NO_GRIEFING == 0,
            creeper_confetti: rules & RULE_CONFETTI != 0,
            weather: Weather::from_numbers(weather, time),
        }
    }

    pub fn store<F: Flash>(&self, edits: &mut Edits<F>) -> Result<(), Failed> {
        let part =
            |number: u32| (self.time >> (number * PART_BITS)) as u16 & ((1 << PART_BITS) - 1);
        let rule = |is_on: bool, bit: u16| if is_on { bit } else { 0 };
        let difficulty = match self.difficulty {
            Difficulty::Peaceful => RULE_PEACEFUL,
            Difficulty::Easy => RULE_EASY,
            Difficulty::Normal => 0,
            Difficulty::Hard => RULE_HARD,
        };
        let rules = difficulty
            | rule(self.keep_inventory, RULE_KEEP_INVENTORY)
            | rule(!self.locator_bar, RULE_NO_LOCATOR_BAR)
            | rule(!self.mob_griefing, RULE_NO_GRIEFING)
            | rule(self.creeper_confetti, RULE_CONFETTI);
        let numbers = [part(0), part(1), rules, part(2)];
        edits.store_numbers(kept::CLOCK, 0, &numbers)?;
        edits.store_numbers(kept::WEATHER, 0, &self.weather.numbers())
    }

    pub(crate) fn rule(&mut self, rule: Rule) -> &mut bool {
        match rule {
            Rule::KeepInventory => &mut self.keep_inventory,
            Rule::LocatorBar => &mut self.locator_bar,
            Rule::MobGriefing => &mut self.mob_griefing,
            Rule::CreeperConfetti => &mut self.creeper_confetti,
        }
    }

    pub fn tick(&mut self) {
        self.time = self.time.wrapping_add(1);
    }

    /// Ticks since sunrise.
    pub fn of_day(&self) -> u32 {
        self.time % DAY
    }

    /// Moves on to the next time when it is this late in the day.
    pub fn set(&mut self, of_day: u32) {
        self.skip((of_day % DAY + DAY - self.of_day()) % DAY);
    }

    /// Lets this many ticks pass at once. The weather stays.
    pub fn skip(&mut self, ticks: u32) {
        self.time = self.time.wrapping_add(ticks);
        self.weather.postpone(ticks);
    }

    /// Lets the weather change. Returns whether there is more or less rain now, and the same for
    /// thunder.
    pub(crate) fn change_weather(&mut self, random: &mut Random) -> [bool; 2] {
        self.weather.tick(self.time, random)
    }

    /// Changes the weather for some ticks, or for as long as usual.
    pub fn set_weather(&mut self, wish: Wish, ticks: Option<u32>, random: &mut Random) {
        self.weather.set(wish, ticks, self.time, random);
    }

    /// Ends rain, which also decides when it comes back.
    pub(crate) fn clear_up(&mut self) {
        if self.weather.is_raining() {
            self.weather.clear_up(self.time);
        }
    }

    /// See [`Difficulty::threat`].
    pub(crate) fn threat(&self) -> f32 {
        self.difficulty.threat(self.time)
    }

    /// See [`Difficulty::special`].
    pub(crate) fn special(&self) -> f32 {
        self.difficulty.special(self.time)
    }

    /// How bright it is under the open sky, from 4 to 15.
    pub fn sky(&self) -> u8 {
        const DUSK: u32 = 11_867;
        const NIGHT: u32 = 13_670;
        const DAWN: u32 = 22_330;
        const LONG: u32 = NIGHT - DUSK;
        const DARKEST: u32 = 11;
        const ALL: u32 = 4096;
        // The morning reaches a little into the next day.
        let time = (self.of_day() + DAY - 133) % DAY + 133;
        let light = match time {
            ..DUSK => LONG,
            DUSK..NIGHT => NIGHT - time,
            NIGHT..DAWN => 0,
            DAWN.. => time - DAWN,
        };
        let light = light * self.weather.daylight();
        let darkness = DARKEST * (LONG * ALL - light) / (LONG * ALL);
        15 - darkness as u8
    }

    /// How bright it is outside for monsters that want to appear. They like thunderstorms.
    pub(crate) fn sky_for_monsters(&self) -> u8 {
        const STORMY: u8 = 5;
        match self.weather.is_thundering() {
            true => STORMY,
            false => self.sky(),
        }
    }

    /// Whether it is dark enough for sleeping.
    pub fn is_dark(&self) -> bool {
        self.sky() < 12
    }

    /// Whether the sun is strong enough to burn monsters.
    pub fn is_sunny(&self) -> bool {
        !(12_542..23_460).contains(&self.of_day()) && self.sky() >= 12
    }

    /// Writes a packet that sets a client's clock. It goes on by itself from there.
    pub fn tell(&self, p: &mut Writer) {
        p.varint(SET_TIME);
        p.i64(self.time.into()); // age of the world
        p.varint(1);
        p.varint(CLOCK_OVERWORLD);
        p.varint(self.time as i32);
        p.f32(0.0); // nothing of the next tick
        p.f32(1.0); // at normal speed
    }

    /// Writes a packet about the difficulty, which clients only show in a menu.
    pub fn tell_difficulty(&self, p: &mut Writer) {
        p.varint(CHANGE_DIFFICULTY);
        p.varint(self.difficulty.number().into());
        p.bool(true); // it can't be changed in the menu
    }
}

/// The time that a word or a number stands for, in ticks since sunrise.
pub fn time_of(word: &str) -> Option<u32> {
    Some(match word {
        "day" => 1000,
        "noon" => 6000,
        "night" => 13_000,
        "midnight" => 18_000,
        number => number.parse().ok()?,
    })
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The times are those at which the original's level of light changes.
    #[test]
    fn it_gets_dark_and_bright_again() {
        let at = |of_day| {
            let mut clock = Clock::new();
            clock.set(of_day);
            assert_eq!(clock.of_day(), of_day);
            clock
        };
        let cases = [
            (0, 15),
            (12_700, 10),
            (133, 15),
            (6000, 15),
            (11_867, 15),
            (13_670, 4),
            (18_000, 4),
            (22_330, 4),
        ];
        for (time, sky) in cases {
            assert_eq!(at(time).sky(), sky, "at {time}");
        }
        for time in 0..DAY {
            let step = at(time).sky().abs_diff(at((time + 1) % DAY).sky());
            assert!(step <= 1, "it changes too fast at {time}");
        }
        assert!(at(12_520).is_sunny() && !at(12_540).is_sunny());
        assert!(!at(23_460).is_sunny() && at(23_480).is_sunny());
    }
}

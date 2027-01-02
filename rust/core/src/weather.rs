//! Rain, snow and thunderstorms.
//!
//! As in the original game, rain and thunder come and go independently of each other, and there is
//! only a thunderstorm while both are there. Clients show it all by themselves. They only have to
//! know how strong it is.

use core::ops::RangeInclusive;

use crate::{
    blocks::{Block, Pos, Property},
    body::Cause,
    bytes::{Put, Writer},
    edits::{Failed, Flash},
    game::Game,
    generated::ids::{
        block::{CAULDRON, POWDER_SNOW_CAULDRON, WATER_CAULDRON},
        packet::play::clientbound::{GAME_EVENT, REMOVE_ENTITIES},
        registry::ENTITY_LIGHTNING_BOLT,
    },
    herds::Species,
    mining::Random,
    others::describe_entity,
    session::WINDOW,
    terrain::Falls,
    walking::Spot,
};

/// Ticks without rain, and with it.
const DRY: RangeInclusive<u32> = 12_000..=180_000;
const WET: RangeInclusive<u32> = 12_000..=24_000;
/// The same for thunder.
const QUIET: RangeInclusive<u32> = 12_000..=180_000;
const LOUD: RangeInclusive<u32> = 3600..=15_600;

/// The level of something that has fully begun. It changes by one per tick.
const FULL: u8 = 100;

/// What `/weather` can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Clear,
    Rain,
    Thunder,
}

/// Something that comes and goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spell {
    is_on: bool,
    /// When that changes, as a time of the world.
    until: u32,
    /// From 0 to [`FULL`].
    level: u8,
}

impl Spell {
    /// It ends in the first tick. That decides how long it takes until the next one.
    const NEW: Self = Self {
        is_on: true,
        until: 0,
        level: 0,
    };

    fn set(&mut self, is_on: bool, until: u32) {
        (self.is_on, self.until) = (is_on, until);
    }

    /// Returns whether the level is different now.
    fn tick(&mut self, now: u32, pause: Lasting, length: Lasting, random: &mut Random) -> bool {
        if now.wrapping_sub(self.until) as i32 >= 0 {
            let next = if self.is_on { pause } else { length };
            self.set(!self.is_on, now.wrapping_add(some(next, random)));
        }
        let old = self.level;
        self.level = match self.is_on {
            true => (old + 1).min(FULL),
            false => old.saturating_sub(1),
        };
        self.level != old
    }
}

type Lasting<'a> = &'a RangeInclusive<u32>;

fn some(range: Lasting, random: &mut Random) -> u32 {
    range.start() + random.below(range.end() - range.start() + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weather {
    rain: Spell,
    thunder: Spell,
}

/// Bits of a time that are stored in one number.
const PART_BITS: u32 = 15;
const PART: u32 = (1 << PART_BITS) - 1;

impl Weather {
    /// Numbers that are stored about it.
    pub(crate) const NUMBERS: usize = 5;

    pub(crate) const fn new() -> Self {
        Self {
            rain: Spell::NEW,
            thunder: Spell::NEW,
        }
    }

    /// Only the time when something changes is stored, so that waiting for it doesn't have to be.
    pub(crate) fn numbers(&self) -> [u16; Self::NUMBERS] {
        let part = |spell: &Spell, i: u32| (spell.until >> (i * PART_BITS) & PART) as u16;
        let Self { rain, thunder } = self;
        let flags = 4 | u16::from(rain.is_on) | u16::from(thunder.is_on) << 1;
        [
            flags,
            part(rain, 0),
            part(rain, 1),
            part(thunder, 0),
            part(thunder, 1),
        ]
    }

    /// Worlds from before there was weather have only zeros here.
    pub(crate) fn from_numbers(numbers: [u16; Self::NUMBERS], now: u32) -> Self {
        let [flags, numbers @ ..] = numbers;
        if flags & 4 == 0 {
            return Self::new();
        }
        let spell = |bit: u16, low: u16, high: u16| {
            const MISSING: u32 = 32 - 2 * PART_BITS;
            let until = u32::from(high) << PART_BITS | u32::from(low);
            // The highest bits follow from the time. It can also be over already.
            let left = (until.wrapping_sub(now) << MISSING) as i32 >> MISSING;
            let is_on = flags & bit != 0;
            Spell {
                is_on,
                until: now.wrapping_add_signed(left),
                level: if is_on && left > 0 { FULL } else { 0 },
            }
        };
        let [a, b, c, d] = numbers;
        Self {
            rain: spell(1, a, b),
            thunder: spell(2, c, d),
        }
    }

    /// Returns whether there is more or less rain now, and the same for thunder.
    pub(crate) fn tick(&mut self, now: u32, random: &mut Random) -> [bool; 2] {
        [
            self.rain.tick(now, &DRY, &WET, random),
            self.thunder.tick(now, &QUIET, &LOUD, random),
        ]
    }

    /// Changes the weather for some ticks, or as long as usual. After that, rain and thunder are
    /// back when it was clear, and gone otherwise.
    pub(crate) fn set(&mut self, wish: Wish, ticks: Option<u32>, now: u32, random: &mut Random) {
        let usual = match wish {
            Wish::Clear => &DRY,
            Wish::Rain => &WET,
            Wish::Thunder => &LOUD,
        };
        let ticks = ticks.unwrap_or_else(|| some(usual, random));
        let until = now.wrapping_add(ticks);
        self.rain.set(wish != Wish::Clear, until);
        self.thunder.set(wish == Wish::Thunder, until);
    }

    /// Ends the weather and decides anew when the next one comes.
    pub(crate) fn clear_up(&mut self, now: u32) {
        self.rain.set(true, now);
        self.thunder.set(true, now);
    }

    /// Waits as much longer as the clock was put forward.
    pub(crate) fn postpone(&mut self, ticks: u32) {
        for spell in [&mut self.rain, &mut self.thunder] {
            spell.until = spell.until.wrapping_add(ticks);
        }
    }

    /// The level of a thunderstorm, from 0 to 10,000. Without rain, there is none.
    fn storm(&self) -> u32 {
        u32::from(self.rain.level) * u32::from(self.thunder.level)
    }

    pub fn is_raining(&self) -> bool {
        self.rain.level > 20
    }

    pub fn is_thundering(&self) -> bool {
        self.storm() > 9000
    }

    /// The share of the daylight that gets through the clouds, of 4096.
    pub(crate) fn daylight(&self) -> u32 {
        const MOST: u32 = 10_000;
        const RAIN: u32 = 1280;
        const STORM: u32 = 2160;
        let storm = self.storm();
        let rain = u32::from(self.rain.level) * u32::from(FULL) - storm;
        (4096 - RAIN * rain / MOST) * (4096 - STORM * storm / MOST) / 4096
    }

    /// Writes packets that tell a new client how the weather is.
    pub(crate) fn tell(&self, out: &mut Writer) {
        if self.rain.level > 0 {
            out.packet(true, |p| self.tell_rain(p));
        }
        if self.thunder.level > 0 {
            out.packet(true, |p| self.tell_thunder(p));
        }
    }

    fn tell_rain(&self, p: &mut Writer) {
        const RAIN: u8 = 7;
        tell_level(RAIN, self.rain.level, p);
    }

    fn tell_thunder(&self, p: &mut Writer) {
        const THUNDER: u8 = 8;
        tell_level(THUNDER, self.thunder.level, p);
    }
}

fn tell_level(what: u8, level: u8, p: &mut Writer) {
    p.varint(GAME_EVENT);
    p.u8(what);
    p.f32(f32::from(level) / f32::from(FULL));
}

/// Lightning that clients still know about.
#[derive(Clone, Copy)]
pub(crate) struct Bolt {
    id: i32,
    /// When it struck.
    since: u32,
}

impl<F: Flash> Game<'_, F> {
    /// Changes the weather because someone wants it.
    pub(crate) fn set_weather(&mut self, wish: Wish, ticks: Option<u32>) -> Result<(), Failed> {
        self.clock.set_weather(wish, ticks, &mut self.random);
        self.say(&[match wish {
            Wish::Clear => "The weather is getting clear",
            Wish::Rain => "It is starting to rain",
            Wish::Thunder => "A thunderstorm is coming",
        }]);
        self.clock.store(&mut self.world.edits)
    }

    /// Lets the weather go on.
    #[inline(never)]
    pub(crate) fn go_on_raining(&mut self) -> Result<(), Failed> {
        /// Ticks until clients have finished showing lightning.
        const VISIBLE: u32 = 60;
        let [rain, thunder] = self.clock.change_weather(&mut self.random);
        let weather = self.clock.weather;
        if rain {
            self.news.publish(None, |p| weather.tell_rain(p));
        }
        if thunder {
            self.news.publish(None, |p| weather.tell_thunder(p));
        }
        if let Some(bolt) = self.bolt
            && self.ticks.wrapping_sub(bolt.since) >= VISIBLE
        {
            self.forget_bolt();
        }
        if !weather.is_thundering() {
            return Ok(());
        }

        /// Lightning strikes in a chunk once in this many ticks.
        const RARE: u32 = 100_000;
        const CHUNKS: u32 = (WINDOW * WINDOW) as u32;
        let mut result = Ok(());
        for slot in 0..self.players.len() {
            let Some(player) = &self.players[slot] else {
                continue;
            };
            let at = Spot::new(player.at).cell;
            if self.random.below(RARE) >= CHUNKS {
                continue;
            }
            let mut some = |at: i32| {
                let first = (at >> 4) - WINDOW / 2;
                first * 16 + self.random.below(WINDOW as u32 * 16) as i32
            };
            let place = [some(at.x), some(at.z)];
            // Only once where several players are.
            let away = |player: &crate::game::Player| {
                let [x, _, z] = player.at;
                let [x, z] = [x - f64::from(place[0]), z - f64::from(place[1])];
                x * x + z * z
            };
            let others = self.players.iter().enumerate();
            let others = others.filter_map(|(slot, other)| Some((slot, other.as_ref()?)));
            let nearest = others.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
            if nearest.is_some_and(|(nearest, _)| nearest == slot) {
                result = result.and(self.strike_near(place));
            }
        }
        result
    }

    /// Whether rain falls on a place. Snow doesn't count.
    pub(crate) fn rains_on(&mut self, at: Pos) -> Result<bool, Failed> {
        Ok(self.falls_on(at)? == Falls::Rain)
    }

    /// What falls on a place at the moment.
    pub(crate) fn falls_on(&mut self, at: Pos) -> Result<Falls, Failed> {
        if !self.clock.weather.is_raining() || self.world.is_below_roof(at)? {
            return Ok(Falls::Nothing);
        }
        let land = self.world.terrain.column(at.x, at.z).kind;
        Ok(land.falls(at.y))
    }

    /// Lets lightning strike a column, or someone who is close to it.
    pub fn strike_near(&mut self, [x, z]: [i32; 2]) -> Result<(), Failed> {
        const NEAR: i32 = 3;
        let y = self.world.roof(x, z)? + 1;
        let is_near = |at: Pos| {
            let away = (at.x - x).abs().max((at.z - z).abs());
            away <= NEAR && at.y >= y - NEAR
        };
        let (mut target, mut count) = (Pos { x, y, z }, 0);
        for i in 0..self.players.len() + self.mobs.list().len() {
            let someone = match i.checked_sub(self.players.len()) {
                None => {
                    let player = self.players[i].as_ref().filter(|p| p.death.is_none());
                    player.map(|player| Spot::new(player.at))
                }
                Some(i) => {
                    let mob = self.mobs.list()[i].as_ref().filter(|mob| mob.dying == 0);
                    mob.map(|mob| mob.motion.spot)
                }
            };
            let Some(at) = someone.map(|spot| spot.cell).filter(|&at| is_near(at)) else {
                continue;
            };
            if self.world.sees_sky(at)? {
                count += 1;
                if self.random.below(count) == 0 {
                    target = at;
                }
            }
        }
        if !self.rains_on(target)? {
            return Ok(());
        }
        self.strike_at(target)?;
        self.light_around(target)?;
        self.clean_copper(target)
    }

    /// Lets lightning strike, which hurts everyone there and lights a few fires.
    #[inline(never)]
    pub(crate) fn strike_at(&mut self, at: Pos) -> Result<(), Failed> {
        const HARM: f32 = 5.0;
        const FAR: f32 = 3.0;
        const HIGH: f32 = 9.0;
        self.forget_bolt();
        let id = self.new_id();
        let spot = Spot::on(at);
        self.news.publish(None, |p| {
            describe_entity(
                id,
                ENTITY_LIGHTNING_BOLT,
                &spot.exact(),
                [0.0; 3],
                [0; 3],
                0,
                p,
            );
        });
        let since = self.ticks;
        self.bolt = Some(Bolt { id, since });

        let is_near = |other: &Spot, half: f32, height: f32| {
            let [x, y, z] = spot.to(other);
            x.abs().max(z.abs()) < FAR + half && y < HIGH && y + height > -FAR
        };
        for slot in 0..self.players.len() {
            let player = self.players[slot].as_ref();
            if player.is_some_and(|player| is_near(&Spot::new(player.at), 0.3, 1.8)) {
                self.hurt(slot, Cause::Lightning, HARM, None);
            }
        }
        let mut result = Ok(());
        for i in 0..self.mobs.list().len() {
            let is_hit = self.mobs.list()[i].as_ref().is_some_and(|mob| {
                let size = mob.size();
                is_near(&mob.motion.spot, size.half, size.height)
            });
            if is_hit {
                let hit = self.with_mob(i, |game, mob| {
                    if mob.species == Species::Creeper {
                        mob.charge();
                    }
                    game.harm(mob, HARM, Cause::Lightning.number())
                });
                result = result.and(hit.unwrap_or(Ok(())));
            }
        }
        result
    }

    /// Lets clients forget lightning. Those who are far away can't show it, and would keep it.
    fn forget_bolt(&mut self) {
        if let Some(bolt) = self.bolt.take() {
            self.news.publish(None, |p| {
                p.varint(REMOVE_ENTITIES);
                p.varint(1);
                p.varint(bolt.id);
            });
        }
    }

    /// Lets rain or snow fill a cauldron a bit, if it is lucky.
    pub(crate) fn fill_cauldron(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        /// In the original, the weather gets to a cauldron only once in this many turns.
        const RARE: u32 = 3;
        const FULL: u8 = 2;
        let above = Pos { y: at.y + 1, ..at };
        let block = Block::of(state);
        let (kind, chance) = match self.falls_on(above)? {
            Falls::Nothing => return Ok(()),
            Falls::Rain => (WATER_CAULDRON, 5),
            Falls::Snow => (POWDER_SNOW_CAULDRON, 10),
        };
        if self.random.below(100 * RARE) >= chance {
            return Ok(());
        }
        match block.get(state, Property::Level) {
            None => self.change(at, kind),
            Some(level) if block.default == kind && level < FULL => {
                self.change(at, block.with(state, Property::Level, level + 1))
            }
            Some(_) => Ok(()),
        }
    }
}

/// Whether rain or snow can fill a block.
pub(crate) fn is_cauldron(block: &Block) -> bool {
    matches!(
        block.default,
        CAULDRON | WATER_CAULDRON | POWDER_SNOW_CAULDRON
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn it_rains_now_and_then() {
        let mut random = Random::new(5);
        let mut weather = Weather::new();
        const LONG: u32 = 20_000_000;
        const FIRST: u32 = 1000;
        let (mut wet, mut stormy) = (0, 0);
        let mut changes = Vec::new();
        for now in FIRST..FIRST + LONG {
            let old = weather;
            let [rain, thunder] = weather.tick(now, &mut random);
            let step = |old: &Spell, new: &Spell| u32::from(old.level.abs_diff(new.level));
            assert_eq!(step(&old.rain, &weather.rain), rain.into());
            assert_eq!(step(&old.thunder, &weather.thunder), thunder.into());
            wet += u32::from(weather.is_raining());
            stormy += u32::from(weather.is_thundering());
            if old.is_raining() != weather.is_raining() {
                changes.push(now);
            }
        }
        // On average, 96,000 ticks without rain are followed by 18,000 with it.
        let share = wet / (LONG / 1000);
        assert!((140..175).contains(&share), "{share} of 1000");
        assert!(stormy > 0 && stormy < wet / 5, "{stormy} of {wet}");
        let lengths = changes.windows(2).map(|at| at[1] - at[0]);
        for (i, length) in lengths.enumerate() {
            let expected = if i % 2 == 0 { &WET } else { &DRY };
            assert!(expected.contains(&length), "{length}");
        }
        assert!(changes[0] - FIRST > 11_000, "not right at the beginning");
    }

    #[test]
    fn it_is_the_same_after_a_restart() {
        let mut random = Random::new(1);
        for now in [0, 1000, 999_999_999, u32::MAX - 5] {
            for wish in [Wish::Clear, Wish::Rain, Wish::Thunder] {
                let mut weather = Weather::new();
                weather.set(wish, None, now, &mut random);
                (0..=u32::from(FULL)).for_each(|i| {
                    weather.tick(now.wrapping_add(i), &mut random);
                });
                let later = now.wrapping_add(3000);
                let numbers = weather.numbers();
                assert!(numbers.iter().all(|&number| number < 1 << 15));
                assert_eq!(Weather::from_numbers(numbers, later), weather);
            }
        }
        // One that is about to end
        let mut weather = Weather::new();
        weather.clear_up(70_000);
        assert_eq!(Weather::from_numbers(weather.numbers(), 70_000), weather);
        // Worlds from before there was weather
        let old = Weather::from_numbers([0; _], 50_000);
        assert_eq!(old, Weather::new());
    }

    #[test]
    fn clouds_take_some_of_the_light() {
        let mut weather = Weather::new();
        assert_eq!(weather.daylight(), 4096);
        weather.thunder.level = FULL;
        assert_eq!(weather.daylight(), 4096, "only with rain");
        weather.rain.level = FULL;
        assert_eq!(weather.daylight(), 4096 - 2160);
        weather.thunder.level = 0;
        assert_eq!(weather.daylight(), 4096 - 1280);
    }
}

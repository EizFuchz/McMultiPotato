//! How dangerous the world is. Players choose it with `/difficulty`.

use crate::clock::DAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difficulty {
    /// Without monsters, and nobody goes hungry.
    Peaceful,
    Easy,
    Normal,
    Hard,
}

impl Difficulty {
    /// Finds it by the original's name.
    pub fn of(name: &str) -> Option<Self> {
        let all = [Self::Peaceful, Self::Easy, Self::Normal, Self::Hard];
        all.into_iter().find(|difficulty| difficulty.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Peaceful => "peaceful",
            Self::Easy => "easy",
            Self::Normal => "normal",
            Self::Hard => "hard",
        }
    }

    /// What it means for players.
    pub fn meaning(self) -> &'static str {
        match self {
            Self::Peaceful => "The world is peaceful",
            Self::Easy => "The difficulty is easy",
            Self::Normal => "The difficulty is normal",
            Self::Hard => "The difficulty is hard",
        }
    }

    /// The original's number for it, from 0 to 3.
    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn is_peaceful(self) -> bool {
        self == Self::Peaceful
    }

    /// How much monsters and explosions hurt a player, if it would be this much normally.
    pub(crate) fn scale(self, harm: f32) -> f32 {
        match self {
            Self::Peaceful => 0.0,
            Self::Easy => harm.min(harm / 2.0 + 1.0),
            Self::Normal => harm,
            Self::Hard => harm * 1.5,
        }
    }

    /// Hunger takes a player's health down to this.
    pub(crate) fn least_health(self) -> f32 {
        match self {
            Self::Peaceful | Self::Easy => 10.0,
            Self::Normal => 1.0,
            Self::Hard => 0.0,
        }
    }

    /// How dangerous monsters are after this many ticks. In the first three days, it is 1.5 at normal
    /// difficulty. Then it slowly grows, up to 2.5 when the moon is full, or to 3.75 on hard.
    ///
    /// The original also counts how long players have been in each part of the world. Nobody
    /// remembers that here.
    pub(crate) fn threat(self, time: u32) -> f32 {
        const QUIET: u32 = 3 * DAY;
        const GROWS: f32 = (60 * DAY) as f32;
        /// How bright the moon is in each night, in quarters.
        const MOON: [u8; 8] = [4, 3, 2, 1, 0, 1, 2, 3];
        let age = (time.saturating_sub(QUIET) as f32 / GROWS).min(1.0) * 0.25;
        let moon = f32::from(MOON[(time / DAY % 8) as usize]) / 16.0;
        let share = if self == Self::Easy { 0.5 } else { 1.0 };
        f32::from(self.number()) * (0.75 + age + moon.min(age) * share)
    }

    /// The same from 0 to 1, for what only happens when it is very dangerous.
    pub(crate) fn special(self, time: u32) -> f32 {
        ((self.threat(time) - 2.0) / 2.0).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_gets_more_dangerous() {
        use Difficulty::*;
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.001, "{a} instead of {b}");
        // Days until the full moon and the new moon after more than 60 days.
        let (full, new) = (64 * DAY, 68 * DAY);
        for (difficulty, first, dark, bright) in [
            (Peaceful, 0.0, 0.0, 0.0),
            (Easy, 0.75, 1.0, 1.125),
            (Normal, 1.5, 2.0, 2.5),
            (Hard, 2.25, 3.0, 3.75),
        ] {
            near(difficulty.threat(3 * DAY), first);
            near(difficulty.threat(new), dark);
            near(difficulty.threat(full), bright);
        }
        near(Normal.special(0), 0.0);
        near(Hard.special(0), 0.125);
        near(Hard.special(full), 0.875);
    }

    #[test]
    fn harm_depends_on_it() {
        use Difficulty::*;
        let cases = [(3.0, [0.0, 2.5, 3.0, 4.5]), (1.0, [0.0, 1.0, 1.0, 1.5])];
        for (harm, expected) in cases {
            let scaled = [Peaceful, Easy, Normal, Hard].map(|d| d.scale(harm));
            assert_eq!(scaled, expected);
        }
        assert_eq!(Difficulty::of("hard"), Some(Hard));
        assert_eq!(Difficulty::of("Hard"), None);
    }
}

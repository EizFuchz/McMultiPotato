//! Polar bears: how they look after their young ones, and how they attack.
//!
//! The rules are those of the original game. They leave everyone alone who doesn't hurt them, as
//! long as no young bear is around.

use crate::{
    edits::{Failed, Flash},
    game::{Game, MAX_PLAYERS},
    generated::ids::registry::SOUND_POLAR_BEAR_WARNING,
    herds::{NEW_BORN, Record, Species},
    mobs::{Mob, NEUTRAL, People, Person, nearest},
    monsters::{Hunt, mood},
};

/// The second one of a group is always a young one. For others, it does nothing.
pub(crate) fn take_place(bear: &mut Record, place: usize) {
    if bear.species == Species::PolarBear {
        bear.age = if place == 0 { 0 } else { NEW_BORN };
    }
}

impl Mob {
    /// Whether it defends itself instead of running away.
    pub(crate) fn is_brave(&self) -> bool {
        self.species == Species::Wolf || self.species == Species::PolarBear && !self.is_young()
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets a grown-up bear notice a player who is too close to a young one, or a fox. Returns
    /// whether it did.
    pub(crate) fn guard(&mut self, mob: &mut Mob, people: &People) -> bool {
        /// How close players may come.
        const SHY: f32 = 10.0;
        /// How far away young ones can be.
        const ASIDE: f32 = 8.0;
        const ABOVE: f32 = 4.0;
        if mob.is_young() || mob.idle > 0 {
            return false;
        }
        if self.random.below(10) == 0
            && let Some(&person) = nearest(mob, people, SHY, |person| person.is_prey)
        {
            let reach = 2.0 * mob.size().half;
            let has_young = self.mobs.list().iter().flatten().any(|other| {
                let [x, y, z] = mob.motion.spot.to(&other.motion.spot);
                let is_near = x.abs().max(z.abs()) < ASIDE + reach && y.abs() < ABOVE + reach;
                is_near && other.species == mob.species && other.is_young() && other.dying == 0
            });
            if has_young && self.sees(mob, &person) {
                mob.start_hunting(person.slot, Hunt::ANGER);
                return true;
            }
        }
        self.scents(mob)
    }

    /// How bears attack: they stand up and roar before they hit.
    #[inline(never)]
    pub(crate) fn maul(
        &mut self,
        mob: &mut Mob,
        hunt: &mut Hunt,
        person: &Person,
    ) -> Result<(), Failed> {
        const REACH: f32 = 0.828;
        const PAUSE: u8 = 20;
        /// How close someone has to be until it gets ready.
        const CLOSE: f32 = 3.0;
        /// Ticks between two roars.
        const ROARS: u8 = 40;
        let [x, y, z] = mob.motion.spot.to(&person.spot);
        let size = mob.size();
        let reach = size.half + REACH + person.size.half;
        let touches = x.abs().max(z.abs()) < reach && y < size.height && -y < person.size.height;
        let close = CLOSE + 2.0 * person.size.half;
        hunt.draws = hunt.draws.saturating_sub(1);
        if touches && hunt.sees && hunt.pause == 0 {
            hunt.pause = PAUSE;
            self.bite(mob, person, mob.species.traits().harm)?;
            mob.set_mood(0);
        } else if x * x + y * y + z * z < close * close {
            if hunt.pause == 0 {
                hunt.pause = PAUSE;
                mob.set_mood(0);
            }
            if hunt.pause <= PAUSE / 2 {
                mob.set_mood(mood::REARS);
                if hunt.draws == 0 {
                    hunt.draws = ROARS;
                    let (at, pitch) = (mob.motion.spot.exact(), self.pitch());
                    self.play(SOUND_POLAR_BEAR_WARNING, NEUTRAL, at, 1.0, pitch);
                }
            }
        } else {
            hunt.pause = PAUSE;
            mob.set_mood(0);
        }
        self.chase(mob, hunt, person);
        Ok(())
    }

    /// Lets all bears around a young one attack whoever hurt it.
    pub(crate) fn call_bears(&mut self, mob: &Mob, slot: usize) {
        const HEIGHT: f32 = 10.0;
        let sight = mob.species.traits().sight;
        debug_assert!(slot < MAX_PLAYERS + crate::mobs::MAX_MOBS);
        for other in self.mobs.all_mut() {
            let [x, y, z] = mob.motion.spot.to(&other.motion.spot);
            let is_near = x.abs() < sight && y.abs() < HEIGHT && z.abs() < sight;
            let is_free = other.dying == 0 && !other.is_young() && !other.is_hunting();
            if other.species == mob.species && is_near && is_free {
                other.start_hunting(slot, Hunt::ANGER);
            }
        }
    }
}

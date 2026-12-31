//! The clouds that lingering potions leave. They fly with the [`shots`](crate::shots), but stay
//! where they are.

use crate::{
    edits::{Failed, Flash},
    fighting::Target,
    game::Game,
    generated::potions::POTIONS,
    math::Turn,
    potions::{Potion, is_quick},
    shots::{Kind, Shot},
    walking::Spot,
};

/// For how many ticks nobody feels a new cloud.
pub(crate) const WAIT: u16 = 10;

/// How large a cloud is after some ticks, when this many have felt it. It becomes smaller all the
/// time, and by more each time that someone feels it.
pub(crate) fn radius(age: u16, used: u8) -> f32 {
    const FIRST: f32 = 3.0;
    const LASTS: f32 = 600.0;
    const USE: f32 = 0.5;
    let shrinks = age.saturating_sub(WAIT - 1);
    FIRST - f32::from(shrinks) * (FIRST / LASTS) - f32::from(used) * USE
}

pub(crate) fn potion(number: u8) -> &'static Potion {
    &POTIONS[usize::from(number.saturating_sub(1))]
}

impl<F: Flash> Game<'_, F> {
    pub(crate) fn leave_cloud(&mut self, by: u16, at: Spot, potion: u8) {
        let mut cloud = Shot::new(Kind::Cloud { potion, used: 0 }, by, at, [0.0; 3]);
        (cloud.yaw, cloud.pitch) = (Turn(0), Turn(0));
        self.shoot(cloud);
    }

    /// Lets one tick pass for a cloud. Returns whether it is still there.
    #[inline(never)]
    pub(crate) fn hang(
        &mut self,
        cloud: &mut Shot,
        number: u8,
        mut used: u8,
    ) -> Result<bool, Failed> {
        /// It is gone when it is smaller than that.
        const SMALLEST: f32 = 0.5;
        const HEIGHT: f32 = 0.5;
        const EVERY: u16 = 5;
        /// It takes so many ticks until the same one feels it again.
        const PAUSE: u16 = 20;
        /// The effects last for a part of the time, and those that work at once are weaker.
        const PART: u16 = 4;
        const SHARE: f32 = 0.5;
        if radius(cloud.age, used) < SMALLEST {
            return Ok(false);
        }
        if cloud.age.is_multiple_of(PAUSE) || cloud.age == WAIT {
            cloud.revision = cloud.revision.wrapping_add(1); // it is smaller now
        }
        if cloud.age < WAIT || !cloud.age.is_multiple_of(EVERY) {
            return Ok(true);
        }
        let potion = potion(number);
        let now = self.ticks as u16;
        for (i, target) in Target::all().enumerate() {
            let reach = radius(cloud.age, used);
            let is_ready = now.wrapping_sub(self.shots.felt[i]) >= PAUSE;
            let Some((spot, size)) = self.place_of(target).filter(|_| is_ready) else {
                continue;
            };
            let [x, y, z] = cloud.spot.to(&spot);
            if x * x + z * z > reach * reach || y > HEIGHT || y < -size.height {
                continue;
            }
            match target {
                Target::Player(slot) => self.feel_part(slot, potion, SHARE, PART),
                Target::Mob(i) => {
                    if !potion.effects.iter().any(is_quick) {
                        continue; // it does nothing to them
                    }
                    self.with_mob(i, |game, mob| {
                        for given in potion.effects {
                            game.mob_feels(mob, cloud, given, SHARE);
                        }
                    });
                }
            }
            self.shots.felt[i] = now;
            used += 1;
            cloud.kind = Kind::Cloud {
                potion: number,
                used,
            };
            cloud.revision = cloud.revision.wrapping_add(1);
            if radius(cloud.age, used) < SMALLEST {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clouds_become_smaller() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(radius(0, 0), 3.0));
        assert!(near(radius(10, 0), 2.995));
        assert!(near(radius(109, 2), 1.5));
        assert!(radius(508, 0) >= 0.5 && radius(511, 0) < 0.5);
    }
}

//! Witches: they throw potions at players, and drink some themselves.
//!
//! The rules and numbers are those of the original game.

use crate::{
    bytes::Put,
    edits::Flash,
    effects::at_once,
    game::Game,
    generated::{
        ids::{
            effect::{
                FIRE_RESISTANCE, INSTANT_HEALTH, POISON, SLOWNESS, SPEED, WATER_BREATHING, WEAKNESS,
            },
            item::{
                GLASS_BOTTLE, GLOWSTONE_DUST, GUNPOWDER, POTION, REDSTONE, SPIDER_EYE, STICK, SUGAR,
            },
            packet::play::clientbound::SET_EQUIPMENT,
            registry::*,
        },
        potions::POTIONS,
    },
    herds::Species,
    inventory::Stack,
    math::root,
    mobs::{Mob, People, Person, Task},
    monsters::{HOSTILE, Hunt},
    potions,
    shots::{Kind, Shot},
};

impl<F: Flash> Game<'_, F> {
    /// Lets a witch drink something if that helps, once per tick.
    #[inline(never)]
    pub(crate) fn sip(&mut self, mob: &mut Mob, people: &People) {
        /// How long it drinks, in ticks.
        const LONG: u8 = 32;
        /// Clients show that it is up to something.
        const MAGIC: u8 = 15;
        if mob.swell > 0 {
            mob.swell -= 1;
            if mob.swell == 0 {
                let potion = &POTIONS[usize::from(mob.carries.saturating_sub(1))];
                for given in potion.effects {
                    match given.kind {
                        INSTANT_HEALTH => mob.heal(at_once(true, given.level, 1.0)),
                        kind => mob.feel(kind, given.level, given.ticks),
                    }
                }
                mob.carries = 0;
                mob.change_looks();
                self.hold(mob.id, Stack::default());
            }
        } else if let Some(number) = self.wanted(mob, people) {
            (mob.swell, mob.carries) = (LONG, number);
            mob.change_looks();
            let mut bottle = Stack::one(POTION);
            bottle.damage = number;
            self.hold(mob.id, bottle);
            self.cackle(mob, SOUND_WITCH_DRINK);
        }
        if self.random.below(1333) == 0 {
            self.tell(mob.id, MAGIC);
        }
    }

    /// The potion that a witch wants to drink now.
    fn wanted(&mut self, mob: &Mob, people: &People) -> Option<u16> {
        const FAR: f32 = 11.0 * 11.0;
        let mut likely = |percent| self.random.below(100) < percent;
        if likely(15) && mob.motion.depth > mob.eyes() && !mob.effects.has(WATER_BREATHING) {
            return Some(potions::WATER_BREATHING);
        }
        if likely(15) && mob.burns() && !mob.effects.has(FIRE_RESISTANCE) {
            return Some(potions::FIRE_RESISTANCE);
        }
        if likely(5) && mob.health < mob.species.traits().health {
            return Some(potions::HEALING);
        }
        let Task::Hunt(hunt) = &mob.task else {
            return None;
        };
        if !likely(50) || mob.effects.has(SPEED) {
            return None;
        }
        let person = self.hunted(people, hunt.slot)?;
        let is_far = mob.motion.spot.square_to(&person.spot) > FAR;
        is_far.then_some(potions::SWIFTNESS)
    }

    /// Shows everyone what a monster holds in its hand.
    fn hold(&mut self, id: u16, stack: Stack) {
        const HAND: u8 = 0;
        self.news.publish(None, |p| {
            p.varint(SET_EQUIPMENT);
            p.varint(id.into());
            p.u8(HAND);
            stack.write(p);
        });
    }

    fn cackle(&mut self, mob: &Mob, sound: i32) {
        let pitch = 0.8 + self.random.up_to(0.4);
        self.play(sound, HOSTILE, mob.motion.spot.exact(), 1.0, pitch);
    }

    /// How witches and snow golems attack.
    #[inline(never)]
    pub(crate) fn pelt(&mut self, mob: &mut Mob, hunt: &mut Hunt, person: &Person) {
        const NEAR: f32 = 10.0 * 10.0;
        /// For how long it has to see a player before it stops, in ticks.
        const ENOUGH: i8 = 5;
        hunt.watched = match hunt.sees {
            true => hunt.watched.saturating_add(1),
            false => 0,
        };
        let away = mob.motion.spot.square_to(&person.spot);
        if away > NEAR || hunt.watched < ENOUGH {
            self.chase(mob, hunt, person);
        } else {
            mob.stop();
        }
        let is_golem = mob.species == Species::SnowGolem;
        if hunt.draws == 0 {
            hunt.draws = if is_golem { 20 } else { 60 };
        }
        hunt.draws -= 1;
        // It can't drink and throw.
        if hunt.draws == 0 && hunt.sees && mob.swell == 0 {
            match is_golem {
                true => self.throw_snowball(mob, person),
                false => self.throw_potion(mob, person),
            }
        }
    }

    fn throw_potion(&mut self, mob: &mut Mob, person: &Person) {
        const SPREAD: f32 = 0.0172 * 8.0;
        let [x, y, z] = mob.motion.spot.to(&person.spot);
        let far = root(x * x + z * z);
        let player = self.players.get(person.slot).and_then(Option::as_ref);
        let is_weak = player.is_some_and(|player| player.body.health < 8.0);
        let feels = |kind| player.is_some_and(|player| player.effects.has(kind));
        let number = if far >= 8.0 && !feels(SLOWNESS) {
            potions::SLOWNESS
        } else if !is_weak && !feels(POISON) {
            potions::POISON
        } else if far <= 3.0 && !feels(WEAKNESS) && self.random.below(4) == 0 {
            potions::WEAKNESS
        } else {
            potions::HARMING
        };
        // It aims a bit below the eyes, as seen from its feet, because the bottle falls on the way.
        let height = person.size.height * 0.9 - 1.1;
        let way = [x, y + height + far * 0.2, z];
        let speed = if far <= 2.0 { 0.45 } else { 0.75 };
        let shot = self.hurl(mob, Kind::Potion(number as u8), way, speed, SPREAD);
        self.shoot(shot);
        self.cackle(mob, SOUND_WITCH_THROW);
    }

    /// Something that a monster shoots or throws in some direction, more or less.
    pub(crate) fn hurl(
        &mut self,
        mob: &Mob,
        kind: Kind,
        way: [f32; 3],
        speed: f32,
        spread: f32,
    ) -> Shot {
        let mut from = mob.motion.spot;
        from.rise(mob.eyes() - 0.1);
        let long = root(way.iter().map(|c| c * c).sum()).max(0.01);
        let speed = way.map(|c| (c / long + self.random.around(spread)) * speed);
        Shot::new(kind, mob.id, from, speed)
    }

    /// Lets everything drop that a dead witch had with it.
    pub(crate) fn empty_pockets(&mut self, mob: &Mob, looting: u32) {
        for _ in 0..=self.random.below(3) {
            let item = match self.random.below(7) {
                0 => GLOWSTONE_DUST,
                1 => SUGAR,
                2 => SPIDER_EYE,
                3 => GLASS_BOTTLE,
                4 => GUNPOWDER,
                _ => STICK,
            };
            let count = self.random.below(3) as i32 + self.bounty(looting);
            if count > 0 {
                self.toss(&mob.motion.spot, Stack::new(item.into(), count));
            }
        }
        let count = 4 + self.random.below(5) as i32 + self.bounty(looting);
        self.toss(&mob.motion.spot, Stack::new(REDSTONE.into(), count));
    }
}

impl Mob {
    /// Whether a witch drinks a potion now.
    pub(crate) fn drinks(&self) -> bool {
        self.species == Species::Witch && self.swell > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::ids::effect::INSTANT_DAMAGE;

    #[test]
    fn the_potions_are_the_right_ones() {
        for (number, kind) in [
            (potions::SLOWNESS, SLOWNESS),
            (potions::WEAKNESS, WEAKNESS),
            (potions::POISON, POISON),
            (potions::HARMING, INSTANT_DAMAGE),
            (potions::HEALING, INSTANT_HEALTH),
            (potions::SWIFTNESS, SPEED),
            (potions::FIRE_RESISTANCE, FIRE_RESISTANCE),
            (potions::WATER_BREATHING, WATER_BREATHING),
        ] {
            let effects = POTIONS[usize::from(number) - 1].effects;
            assert_eq!((effects.len(), effects[0].kind), (1, kind));
            // Each one is the plain version, which is neither longer nor stronger.
            assert_ne!(
                POTIONS[usize::from(number) - 2]
                    .effects
                    .first()
                    .map(|g| g.kind),
                Some(kind)
            );
        }
    }
}

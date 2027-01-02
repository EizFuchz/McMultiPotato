//! What the enchantments do that someone wears or holds.
//!
//! Some matter all the time, such as those of armour, so each player has them ready as [`Charms`].
//! The others are only read from the storage when a weapon or a tool does something.

use crate::{
    blocks::{Block, Blocks, Pos},
    body::{Body, Cause},
    bytes::Put,
    edits::Flash,
    enchantments::{Enchantments, kind::*},
    fighting::{Foe, PLAYERS, Target, Who},
    game::{Game, Mode, Player},
    generated::ids::{
        block::{SOUL_SAND, SOUL_SOIL},
        effect::SLOWNESS,
        packet::play::clientbound,
        registry::{
            DAMAGE_PLAYER_ATTACK, DAMAGE_SPEAR, PARTICLE_SOUL, SOUND_SOUL_ESCAPE,
            SOUND_SPEAR_LUNGE_1, SOUND_SPEAR_LUNGE_2, SOUND_SPEAR_LUNGE_3,
        },
    },
    herds::Species,
    inventory::{ARMOUR, OTHER_HAND, Stack},
    items::Item,
    math::root,
    mining::Breaker,
    view,
    walking::Spot,
};

/// The enchantments that matter all the time. Those of armour are added up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Charms {
    /// What makes the armour and the main hand special, from which all of this comes.
    from: [u16; 5],
    pub efficiency: u8,
    pub aqua_affinity: u8,
    pub depth_strider: u8,
    pub swift_sneak: u8,
    pub soul_speed: u8,
    /// Whether the player runs on soul sand, or has just jumped from it.
    pub is_on_souls: bool,
    frost_walker: u8,
    protection: u8,
    fire_protection: u8,
    blast_protection: u8,
    projectile_protection: u8,
    feather_falling: u8,
    respiration: u8,
    /// Armour that can't be taken off, one bit for each piece.
    bound: u8,
    /// For each piece of armour.
    thorns: [u8; 4],
}

impl Charms {
    /// The share of a blow that gets through.
    pub(crate) fn lets_through(&self, cause: Cause) -> f32 {
        /// Each point takes 4 % away.
        const MOST: u8 = 20;
        if matches!(cause, Cause::Hunger | Cause::Own | Cause::Void) {
            return 1.0;
        }
        let more = match cause {
            Cause::Arrow | Cause::Trident => 2 * self.projectile_protection,
            Cause::Explosion => 2 * self.blast_protection,
            Cause::Fall => 3 * self.feather_falling,
            _ if cause.is_fire() => 2 * self.fire_protection,
            _ => 0,
        };
        let points = self.protection.saturating_add(more).min(MOST);
        1.0 - 0.04 * f32::from(points)
    }

    /// Whether the player can walk on hot blocks.
    pub(crate) fn has_cool_feet(&self) -> bool {
        self.frost_walker > 0
    }

    /// How much faster than usual the player walks, in blocks per tick.
    pub fn haste(&self) -> f64 {
        match self.soul_speed {
            level if self.is_on_souls && level > 0 => 0.03 + 0.0105 * f64::from(level),
            _ => 0.0,
        }
    }
}

impl Body {
    /// Lets someone burn for some ticks, or not as long if something protects them.
    pub(crate) fn ignite(&mut self, ticks: u16) {
        let share = 100u32.saturating_sub(15 * u32::from(self.fireproof));
        let ticks = (u32::from(ticks) * share).div_ceil(100) as u16;
        self.fire = self.fire.max(ticks);
    }
}

/// How much more a weapon hurts someone.
fn sharpness(weapon: &Enchantments, victim: Option<Species>) -> f32 {
    let level = |kind| f32::from(weapon.level(kind));
    let mut more = 0.0;
    if level(SHARPNESS) > 0.0 {
        more += 0.5 + 0.5 * level(SHARPNESS);
    }
    if victim.is_some_and(Species::is_undead) {
        more += 2.5 * level(SMITE);
    }
    if victim == Some(Species::Spider) {
        more += 2.5 * level(BANE_OF_ARTHROPODS);
    }
    more
}

/// What a weapon does for whoever finds the things of its victim.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Spoils {
    /// The level of this enchantment.
    pub looting: u8,
    /// Whether meat is cooked already.
    pub cooks: bool,
}

impl<F: Flash> Game<'_, F> {
    /// Looks at a player's things again if there are others now.
    pub(crate) fn refresh_charms(&mut self, slot: usize) {
        let Some(player) = &self.players[slot] else {
            return;
        };
        let hand = player.inventory.hand(false);
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| ARMOUR.start + i);
        let things = [a, b, c, d, hand].map(|place| player.inventory.get(place));
        if things.map(|stack| stack.extra) != player.charms.from {
            self.read_charms(slot, &things);
        }
        if let Some(player) = &mut self.players[slot] {
            let Charms {
                respiration,
                fire_protection,
                bound,
                ..
            } = player.charms;
            (player.body.lungs, player.body.fireproof) = (respiration, fire_protection);
            player.inventory.bound = bound;
        }
    }

    #[inline(never)]
    fn read_charms(&mut self, slot: usize, things: &[Stack; 5]) {
        const HAND: usize = 4;
        let mut charms = Charms {
            from: things.map(|stack| stack.extra),
            ..Charms::default()
        };
        for (i, &stack) in things.iter().enumerate() {
            let all = self.charms_of(stack);
            let level = |kind| all.level(kind);
            if i == HAND {
                charms.efficiency = level(EFFICIENCY);
                continue;
            }
            charms.protection += level(PROTECTION);
            charms.fire_protection += level(FIRE_PROTECTION);
            charms.blast_protection += level(BLAST_PROTECTION);
            charms.projectile_protection += level(PROJECTILE_PROTECTION);
            charms.feather_falling += level(FEATHER_FALLING);
            charms.thorns[i] = level(THORNS);
            // These are only possible on one kind of armour each.
            charms.respiration += level(RESPIRATION);
            charms.aqua_affinity += level(AQUA_AFFINITY);
            charms.depth_strider += level(DEPTH_STRIDER);
            charms.swift_sneak += level(SWIFT_SNEAK);
            charms.soul_speed += level(SOUL_SPEED);
            charms.frost_walker += level(FROST_WALKER);
            charms.bound |= u8::from(level(BINDING_CURSE) > 0) << i;
        }
        if let Some(player) = &mut self.players[slot] {
            charms.is_on_souls = player.charms.is_on_souls;
            player.charms = charms;
        }
    }

    /// The enchantments of an item, except for those that a book only keeps for others.
    pub(crate) fn charms_of(&mut self, stack: Stack) -> Enchantments {
        match stack.is_enchanted() && Item::of(stack.item).durability > 0 {
            true => self.world.edits.extra(stack).enchantments,
            false => Enchantments::default(),
        }
    }

    /// The enchantments of what a player holds in a hand.
    pub(crate) fn charms_in(&mut self, slot: usize, hand: usize) -> Enchantments {
        let player = self.players[slot].as_ref();
        let stack = player.map(|player| player.inventory.get(hand));
        self.charms_of(stack.unwrap_or_default())
    }

    /// What a player breaks blocks with.
    pub(crate) fn breaker(&mut self, slot: usize) -> Breaker {
        let Some(player) = &self.players[slot] else {
            return Breaker::NOBODY;
        };
        let held = player.inventory.held();
        let all = self.charms_of(held);
        Breaker {
            item: held.item,
            silk_touch: all.level(SILK_TOUCH) > 0,
            fortune: all.level(FORTUNE),
        }
    }

    /// How much more a weapon hurts someone.
    pub(crate) fn sharpness(&self, weapon: &Enchantments, target: Target) -> f32 {
        if weapon.is_empty() {
            return 0.0;
        }
        let victim = match target {
            Target::Player(_) => None,
            Target::Mob(i) => self.mobs.list()[i].as_ref().map(|mob| mob.species),
        };
        sharpness(weapon, victim) + self.impaling(weapon.level(IMPALING), target)
    }

    /// What a weapon does to someone it has hit, besides hurting.
    #[inline(never)]
    pub(crate) fn curse(&mut self, weapon: &Enchantments, target: Target) {
        const SLOWED: u8 = 4;
        let burns = 80 * u16::from(weapon.level(FIRE_ASPECT));
        let bane = u32::from(weapon.level(BANE_OF_ARTHROPODS));
        let slowed = match bane {
            0 => 0,
            level => 30 + self.random.below(10 * level - 9) as u16,
        };
        match target {
            Target::Player(slot) => {
                if let Some(player) = self.players[slot].as_mut().filter(|_| burns > 0) {
                    player.body.ignite(burns);
                }
            }
            Target::Mob(i) => {
                self.with_mob(i, |_, mob| {
                    if mob.dying > 0 {
                        return;
                    }
                    if burns > 0 {
                        mob.set_fire(burns);
                    }
                    if slowed > 0 && mob.species == Species::Spider {
                        mob.feel(SLOWNESS, SLOWED, slowed);
                    }
                });
            }
        }
    }

    /// Lets everyone see that an enchanted weapon has hit someone.
    pub(crate) fn show_magic(&mut self, id: i32) {
        const MAGIC: u8 = 2;
        self.news.publish(None, |p| {
            p.varint(clientbound::ANIMATE);
            p.varint(id);
            p.u8(MAGIC);
        });
    }

    /// Lets a player's armour hurt whoever has hit them. That happens in the next tick, because the
    /// other one still has its turn.
    #[inline(never)]
    pub(crate) fn prick(&mut self, slot: usize, foe: &Foe) {
        const WEAR: u8 = 2;
        let Some(player) = &self.players[slot] else {
            return;
        };
        let thorns = player.charms.thorns;
        for (i, level) in thorns.into_iter().enumerate() {
            if level == 0 || self.random.below(100) >= 15 * u32::from(level) {
                continue;
            }
            let harm = 1.0 + self.random.up_to(4.0);
            if let Some(player) = &mut self.players[slot] {
                let worst = player.stance.sting.map_or(0.0, |(_, harm)| harm);
                player.stance.sting = Some((foe.id, harm.max(worst)));
            }
            self.wear(slot, ARMOUR.start + i, WEAR);
        }
    }

    /// Hurts whoever the player's armour has pricked.
    pub(crate) fn sting(&mut self, slot: usize) -> Result<(), crate::edits::Failed> {
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let Some((id, harm)) = player.stance.sting.take() else {
            return Ok(());
        };
        let foe = Foe {
            id: player.id,
            who: Who::Player(player.name),
            at: Spot::new(player.at),
            disarms: false,
        };
        let is_it = |target: &Target| self.id_of(*target) == Some(id);
        match Target::all().find(is_it) {
            Some(target) => (self.wound_target(target, harm, &foe, Cause::Thorns)).map(drop),
            None => Ok(()),
        }
    }

    /// What is left of some wear after the enchantment against it.
    pub(crate) fn spared(&mut self, slot: usize, place: usize, amount: u8) -> u8 {
        let level = u32::from(self.charms_in(slot, place).level(UNBREAKING));
        if level == 0 {
            return amount;
        }
        let item = self.players[slot]
            .as_ref()
            .map_or(0, |p| p.inventory.get(place).item);
        // The chance that each of it does nothing.
        let (share, whole) = match Item::of(item).armour > 0 {
            true => (2 * level, 5 + 5 * level),
            false => (level, 1 + level),
        };
        (0..amount)
            .filter(|_| self.random.below(whole) >= share)
            .count() as u8
    }

    /// Repairs something with experience. Returns how many points are left.
    #[inline(never)]
    pub(crate) fn mend(&mut self, slot: usize, mut points: u16) -> u16 {
        while points > 0 {
            let Some(player) = &self.players[slot] else {
                return points;
            };
            let hand = player.inventory.hand(false);
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| ARMOUR.start + i);
            let (mut found, mut count) = (None, 0);
            for place in [hand, OTHER_HAND, a, b, c, d] {
                let player = self.players[slot].as_ref();
                let is_used = player.is_some_and(|p| p.inventory.get(place).damage > 0);
                if is_used && self.charms_in(slot, place).level(MENDING) > 0 {
                    count += 1;
                    if self.random.below(count) == 0 {
                        found = Some(place);
                    }
                }
            }
            let (Some(place), Some(player)) = (found, &mut self.players[slot]) else {
                return points;
            };
            let mut stack = player.inventory.get(place);
            let mended = stack.damage.min(points.saturating_mul(2));
            stack.damage -= mended;
            player.inventory.put(place, stack);
            points -= mended / 2;
        }
        points
    }

    /// What someone's weapon means for what its victim leaves.
    pub(crate) fn spoils(&mut self, by: Option<&Foe>, kind: i32) -> Spoils {
        let Some(foe) = by.filter(|foe| matches!(foe.who, Who::Player(_))) else {
            return Spoils::default();
        };
        let is_it = |player: &Option<Player>| player.as_ref().is_some_and(|p| p.id == foe.id);
        let Some(slot) = self.players.iter().position(is_it) else {
            return Spoils::default();
        };
        let hand = self.players[slot]
            .as_ref()
            .map_or(0, |p| p.inventory.hand(false));
        let weapon = self.charms_in(slot, hand);
        let is_direct = matches!(kind, DAMAGE_PLAYER_ATTACK | DAMAGE_SPEAR);
        Spoils {
            looting: weapon.level(LOOTING),
            cooks: is_direct && weapon.level(FIRE_ASPECT) > 0,
        }
    }

    /// Throws a player forward who has stabbed with an enchanted spear.
    #[inline(never)]
    pub(crate) fn lunge(&mut self, slot: usize, weapon: &Enchantments) {
        const STRENGTH: f32 = 0.458;
        const LEAST_FOOD: u8 = 7;
        let level = weapon.level(LUNGE);
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let creative = player.mode == Mode::Creative;
        let is_able = creative || player.body.food >= LEAST_FOOD;
        let at = player.at;
        if level == 0 || player.seat.is_some() || !is_able {
            return;
        }
        if self.world.footing(Spot::new(at).cell).is_wet() {
            return;
        }
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let [x, _, z] = view::direction(player.yaw, player.pitch);
        let pace = player.pace(ticks);
        let impact = player.impact_from(pace);
        impact.speed[0] += x * STRENGTH * f32::from(level);
        impact.speed[2] += z * STRENGTH * f32::from(level);
        let hand = player.inventory.hand(false);
        if !creative {
            player.body.exhaust(4.0 * f32::from(level));
            self.wear(slot, hand, 1);
        }
        let sound = match level {
            1 => SOUND_SPEAR_LUNGE_1,
            2 => SOUND_SPEAR_LUNGE_2,
            _ => SOUND_SPEAR_LUNGE_3,
        };
        self.play(sound, PLAYERS, at, 1.0, 1.0);
    }

    /// Notes whether a player with the right boots runs on soul sand.
    pub(crate) fn walk_on_souls(&mut self, slot: usize) {
        const EVERY: u32 = 5;
        /// How far below the feet the block is that matters.
        const BELOW: f64 = 0.500_001;
        let Some(player) = &self.players[slot] else {
            return;
        };
        if player.charms.soul_speed == 0 && !player.charms.is_on_souls {
            return;
        }
        let [x, y, z] = player.at;
        let (on_ground, was_on) = (player.body.on_ground, player.charms.is_on_souls);
        let can_run = player.charms.soul_speed > 0 && !player.flying && player.seat.is_none();
        let way = player.pace(self.ticks);
        let moves = root(way[0] * way[0] + way[2] * way[2]) > 1e-5;
        let below = Spot::new([x, y - BELOW, z]).cell;
        let is_soul = matches!(self.world.block(below), SOUL_SAND | SOUL_SOIL);
        let is_on = can_run && (is_soul || was_on && !on_ground);
        if let Some(player) = &mut self.players[slot] {
            player.charms.is_on_souls = is_on;
        }
        if !(is_on && is_soul && on_ground && moves) {
            return;
        }
        // The original looks at this whenever someone reaches another block.
        let speed = root(way[0] * way[0] + way[2] * way[2]);
        if self.random.up_to(1.0) < speed.min(1.0) && self.random.below(25) == 0 {
            self.wear(slot, ARMOUR.end - 1, 1);
        }
        if self.ticks.is_multiple_of(EVERY) {
            let mut at = Spot::new([x, y, z]);
            at.rise(0.1);
            let away = [way[0] * -0.2, 0.1, way[2] * -0.2];
            self.show_particles(PARTICLE_SOUL, &at, away, 1.0, 0);
            if self.random.below(100) < 35 {
                let pitch = 0.6 + self.random.up_to(0.4);
                self.play(SOUND_SOUL_ESCAPE, PLAYERS, [x, y, z], 0.6, pitch);
            }
        }
    }

    /// Lets the ice that a player has broken melt, unless they keep it.
    pub(crate) fn melt(&mut self, at: Pos) -> Result<(), crate::edits::Failed> {
        use crate::{blocks::flags, generated::ids::block::WATER};
        let below = Pos { y: at.y - 1, ..at };
        let below = Block::of(self.world.block(below));
        if below.has(flags::SOLID) || crate::blocks::is_wet(below.default) {
            return self.change(at, WATER);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_adds_up() {
        let charms = Charms {
            protection: 8,
            fire_protection: 4,
            feather_falling: 4,
            projectile_protection: 9,
            ..Charms::default()
        };
        let cases = [
            (Cause::Player, 0.68),
            (Cause::Lava, 0.36),
            (Cause::Fall, 0.2), // no more than that
            (Cause::Arrow, 0.2),
            (Cause::Magic, 0.68),
            (Cause::Explosion, 0.68),
            (Cause::Hunger, 1.0),
            (Cause::Void, 1.0),
        ];
        for (cause, expected) in cases {
            let share = charms.lets_through(cause);
            assert!((share - expected).abs() < 1e-5, "{cause:?}: {share}");
        }
    }

    #[test]
    fn some_weapons_are_for_some_monsters() {
        let mut weapon = Enchantments::default();
        weapon.set(SHARPNESS, 5);
        assert_eq!(sharpness(&weapon, None), 3.0);
        let mut weapon = Enchantments::default();
        weapon.set(SMITE, 3);
        assert_eq!(sharpness(&weapon, None), 0.0);
        assert_eq!(sharpness(&weapon, Some(Species::Zombie)), 7.5);
        assert_eq!(sharpness(&weapon, Some(Species::Creeper)), 0.0);
        let mut weapon = Enchantments::default();
        weapon.set(BANE_OF_ARTHROPODS, 2);
        assert_eq!(sharpness(&weapon, Some(Species::Spider)), 5.0);
    }
}

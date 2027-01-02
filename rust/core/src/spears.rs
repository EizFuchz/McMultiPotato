//! Spears: stabbing everyone in a line, and charging at them with the spear held out.
//!
//! The rules and numbers are those of the original game. Speeds are in blocks per second.

use crate::{
    body::Cause,
    bytes::Put,
    edits::{Failed, Flash},
    enchantments::{Enchantments, kind::KNOCKBACK},
    fighting::{Foe, KNOCK, PLAYERS, Target, Who},
    game::{Game, MAX_PLAYERS, Mode, write_sound},
    generated::{
        feats::ADVENTURE_SPEAR_MANY_MOBS,
        ids::packet::play::clientbound::{ENTITY_EVENT, SWING_ANIMATION},
        items::SPEARS,
    },
    items::Item,
    math::{Turn, root},
    mobs::{MAX_MOBS, Mob},
    sight::{enters, first_block},
    view,
    walking::Spot,
};

/// Something this much faster than the target hurts it.
pub const HARMS_FROM: f32 = 4.6;
/// Someone this fast throws others back.
pub const THROWS_FROM: f32 = 5.1;
/// How much slower monsters may be.
const MONSTER_EASE: f32 = 0.2;
/// How close others have to be to a player, and how far they may be away.
const REACH: [f32; 2] = [2.0, 4.5];
const CREATIVE_REACH: [f32; 2] = [2.0, 6.5];
const MONSTER_REACH: [f32; 2] = [1.0, 2.25];
/// For how many ticks the same spear doesn't touch someone again.
pub(crate) const PAUSE: u8 = 10;
const EVERYONE: usize = MAX_PLAYERS + MAX_MOBS;
const _: () = assert!(
    EVERYONE <= u8::MAX as usize,
    "`Recent` needs larger numbers"
);

/// What sets a spear apart from others. The times are in ticks.
pub struct Spear {
    pub item: u16,
    /// How long it takes to hold it out.
    pub delay: u16,
    /// For how long after that it hurts others, throws them back, and throws them out of boats.
    pub harms: u16,
    pub throws: u16,
    pub unseats: u16,
    /// How fast someone has to be to throw others out of boats.
    pub unseats_from: f32,
    /// How much it hurts for each block per second.
    pub harm: f32,
    /// How long a stab takes.
    pub stab: u8,
    /// The numbers of the sounds of a stab, of one that hits someone, and of holding it out.
    pub sounds: [u16; 3],
}

impl Spear {
    pub fn of(item: u16) -> Option<&'static Self> {
        SPEARS.iter().find(|spear| spear.item == item)
    }

    /// What it does to someone this many ticks after it was held out. `own` is how fast the holder
    /// is, and `closer` how fast they come closer.
    fn blow(&self, time: u32, own: f32, closer: f32, ease: f32, bare: f32) -> Blow {
        let in_time = |longest: u16| time <= longest.into();
        let hurts = in_time(self.harms) && closer >= HARMS_FROM * ease;
        let more = (closer * self.harm) as i32 as f32;
        Blow {
            harm: if hurts { bare + more } else { 0.0 },
            throws: in_time(self.throws) && own >= THROWS_FROM * ease,
            unseats: in_time(self.unseats) && own >= self.unseats_from * ease,
        }
    }
}

/// What a spear does to someone.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Blow {
    harm: f32,
    throws: bool,
    unseats: bool,
}

/// Whom a spear has touched just now: the place in [`Target::all`], and for how many ticks it
/// doesn't count again. And all of them since it is held out, one bit each.
#[derive(Clone, Copy, Default)]
pub(crate) struct Recent([(u8, u8); 4], u64);

const _: () = assert!(EVERYONE <= u64::BITS as usize);

impl Recent {
    fn pass(&mut self) {
        for (_, left) in &mut self.0 {
            *left = left.saturating_sub(1);
        }
    }

    /// Notes someone. Returns whether they weren't in the list.
    fn note(&mut self, number: usize) -> bool {
        let number = number as u8;
        if self.0.iter().any(|&(n, left)| n == number && left > 0) {
            return false;
        }
        self.1 |= 1 << number;
        if let Some(oldest) = self.0.iter_mut().min_by_key(|(_, left)| *left) {
            *oldest = (number, PAUSE);
        }
        true
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(|&(_, left)| left == 0)
    }
}

/// Where someone holds a spear to.
struct Aim {
    eyes: Spot,
    way: [f32; 3],
    reach: [f32; 2],
    /// The player who holds it. Monsters that have their turn are never in the list.
    slot: Option<usize>,
}

/// Someone with their spear held out.
struct Charge {
    aim: Aim,
    spear: &'static Spear,
    /// Ticks since it is held out.
    time: u32,
    /// How fast they are into that direction.
    own: f32,
    ease: f32,
    /// How much they hurt others with their bare hands.
    bare: f32,
    foe: Foe,
    magic: Enchantments,
}

fn along(speed: [f32; 3], way: [f32; 3]) -> f32 {
    const TICKS: f32 = 20.0;
    (speed[0] * way[0] + speed[1] * way[1] + speed[2] * way[2]) * TICKS
}

impl<F: Flash> Game<'_, F> {
    /// Finds everyone who touches the line that a spear reaches along, in the order of
    /// [`Target::all`].
    #[inline(never)]
    fn aimed_at(&mut self, aim: &Aim) -> [bool; EVERYONE] {
        const MARGIN: f32 = 0.125;
        let mut found = [false; EVERYONE];
        let [nearest, farthest] = aim.reach;
        let whole = aim.way.map(|c| c * farthest);
        let block = first_block(&mut self.world, &aim.eyes, whole);
        let free = block.map_or(farthest, |(part, _)| part * farthest);
        if free <= nearest {
            return found;
        }
        let [x, y, z] = aim.way.map(|c| c * nearest);
        let mut start = aim.eyes;
        start.shift([x, z]);
        start.rise(y);
        let way = aim.way.map(|c| c * (free - nearest));
        let boat = |slot: usize| Some(self.players[slot].as_ref()?.seat?.boat);
        let own_boat = aim.slot.and_then(boat);
        for (found, target) in found.iter_mut().zip(Target::all()) {
            if let Target::Player(slot) = target
                && (aim.slot == Some(slot) || own_boat.is_some() && boat(slot) == own_boat)
            {
                continue;
            }
            if let Some((spot, size)) = self.place_of(target) {
                *found = enters(way, start.to(&spot), size, MARGIN).is_some();
            }
        }
        found
    }

    /// Hits someone with a spear. Returns whether that did anything.
    #[inline(never)]
    fn spear(
        &mut self,
        target: Target,
        blow: Blow,
        foe: &Foe,
        way: [f32; 2],
        magic: &Enchantments,
    ) -> Result<bool, Failed> {
        let more = self.sharpness(magic, target);
        let harm = blow.harm + more;
        let hurt = blow.harm > 0.0 && self.wound_target(target, harm, foe, Cause::Spear)?;
        if let Target::Player(slot) = target
            && let Some(player) = &self.players[slot]
            && player.mode == Mode::Survival
            && !player.is_prey(self.ticks)
        {
            return Ok(hurt);
        }
        if blow.throws {
            self.push(target, KNOCK, way);
            let knock = 0.5 * f32::from(magic.level(KNOCKBACK));
            if knock > 0.0 {
                self.push(target, knock, way);
            }
        }
        if hurt {
            self.curse(magic, target);
            if let (true, Some(id)) = (more > 0.0, self.id_of(target)) {
                self.show_magic(id);
            }
        }
        let mut falls = false;
        if let Target::Player(slot) = target
            && blow.unseats
        {
            falls = (self.players[slot].as_ref()).is_some_and(|player| player.seat.is_some());
            self.get_off(slot);
        }
        Ok(hurt || blow.throws || falls)
    }

    /// How a player holds a spear.
    fn aim_of(&self, slot: usize) -> Option<(Aim, Foe)> {
        let player = self.players[slot].as_ref()?;
        let way = view::direction(player.yaw, player.pitch);
        let [nearest, farthest] = match player.mode {
            Mode::Survival => REACH,
            Mode::Creative => CREATIVE_REACH,
        };
        let pace = player.pace(self.ticks);
        let ahead = pace[0] * way[0] + pace[1] * way[1] + pace[2] * way[2];
        let aim = Aim {
            eyes: Spot::new(player.eyes()),
            way,
            reach: [nearest, farthest + ahead.max(0.0)],
            slot: Some(slot),
        };
        let foe = Foe {
            id: player.id,
            who: Who::Player(player.name),
            at: Spot::new(player.at),
            disarms: false,
        };
        Some((aim, foe))
    }

    /// Everything else that hitting someone with a spear means for a player.
    fn has_pierced(&mut self, slot: usize, hand: usize) {
        if let Some(player) = &mut self.players[slot]
            && player.mode == Mode::Survival
        {
            player.body.exhaust(0.1);
            self.wear(slot, hand, 1);
        }
    }

    /// Lets a player stab with the spear in their hand.
    pub fn stab(&mut self, slot: usize) -> Result<(), Failed> {
        /// The clock of the client may be this far ahead.
        const EARLY: u32 = 5;
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let item = player.inventory.held().item;
        let Some(spear) = Spear::of(item) else {
            return Ok(());
        };
        let is_ready = player.strength(ticks.wrapping_add(EARLY)) >= 1.0;
        if !is_ready || player.is_loading(ticks) || player.death.is_some() {
            return Ok(());
        }
        player.has_swung(ticks);
        player.safe_until = None; // whoever fights doesn't need it
        let base = 1.0 + f32::from(Item::of(item).damage) / 10.0;
        let blow = Blow {
            harm: (base + player.force()).max(0.0),
            throws: true,
            unseats: false,
        };
        let (at, hand) = (player.at, player.inventory.hand(false));
        let Some((aim, foe)) = self.aim_of(slot) else {
            return Ok(());
        };
        let found = self.aimed_at(&aim);
        let magic = self.charms_in(slot, hand);
        let mut has_hit = false;
        for (target, _) in Target::all().zip(found).filter(|(_, found)| *found) {
            let way = self.ahead(slot);
            if self.spear(target, blow, &foe, way, &magic)? {
                self.has_pierced(slot, hand);
                has_hit = true;
            }
        }
        let [stab, hit, _] = spear.sounds.map(i32::from);
        // The player's own client has played the first one already.
        self.news
            .publish(Some(slot), |p| write_sound(p, stab, PLAYERS, at, 1.0, 1.0));
        if has_hit {
            self.play(hit, PLAYERS, at, 1.0, 1.0);
        }
        self.news.publish(Some(slot), |p| {
            const MAIN_HAND: i32 = 0;
            const STAB: i32 = 2;
            p.varint(SWING_ANIMATION);
            p.varint(foe.id);
            p.varint(MAIN_HAND);
            p.varint(STAB);
            p.varint(spear.stab.into());
        });
        self.lunge(slot, &magic);
        Ok(())
    }

    /// The direction that a player's body points in.
    fn ahead(&self, slot: usize) -> [f32; 2] {
        let yaw = self.players[slot].as_ref().map_or(0.0, |player| player.yaw);
        Turn::degrees(yaw).way()
    }

    /// Lets a player hold a spear out.
    pub(crate) fn hold_out(&mut self, slot: usize, spear: &Spear) {
        if let Some(player) = &self.players[slot] {
            let at = player.at;
            let sound = spear.sounds[2].into();
            self.news
                .publish(Some(slot), |p| write_sound(p, sound, PLAYERS, at, 1.0, 1.0));
        }
    }

    /// Lets one tick pass for a player who holds a spear out.
    #[inline(never)]
    pub(crate) fn charge(&mut self, slot: usize, spear: &'static Spear) -> Result<(), Failed> {
        let Some((aim, foe)) = self.aim_of(slot) else {
            return Ok(());
        };
        let ticks = self.ticks;
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let pace = player.pace(ticks);
        let Some(using) = &mut player.using else {
            return Ok(());
        };
        using.recent.pass();
        let (hand, mut recent) = (using.hand, using.recent);
        let held = ticks.wrapping_sub(using.since);
        let Some(time) = held.checked_sub(spear.delay.into()) else {
            return Ok(());
        };
        let charge = Charge {
            own: along(pace, aim.way),
            aim,
            spear,
            time,
            ease: 1.0,
            bare: 1.0,
            foe,
            magic: self.charms_in(slot, hand),
        };
        let hits = self.drive(&charge, &mut recent)?;
        if let Some(player) = &mut self.players[slot]
            && let Some(using) = &mut player.using
        {
            const MANY: u32 = 5;
            using.recent = recent;
            if hits > 0 && recent.1.count_ones() >= MANY {
                player.achieve(ADVENTURE_SPEAR_MANY_MOBS);
            }
        }
        (0..hits).for_each(|_| self.has_pierced(slot, hand));
        Ok(())
    }

    /// The same for a monster. Returns whether it has touched someone.
    #[inline(never)]
    pub(crate) fn charge_with(
        &mut self,
        mob: &Mob,
        spear: &'static Spear,
        time: u32,
        foe: Foe,
    ) -> Result<bool, Failed> {
        let way = view::direction(mob.head.in_degrees(), mob.pitch.in_degrees());
        let mut eyes = mob.motion.spot;
        eyes.rise(mob.eyes());
        let aim = Aim {
            eyes,
            way,
            reach: MONSTER_REACH,
            slot: None,
        };
        let charge = Charge {
            aim,
            spear,
            time,
            own: along(mob.motion.pace(), way),
            ease: MONSTER_EASE,
            bare: mob.species.traits().harm,
            foe,
            magic: Enchantments::default(),
        };
        let mut recent = Recent::default();
        self.drive(&charge, &mut recent)?;
        Ok(!recent.is_empty())
    }

    /// Hits everyone in front of a spear that is held out. Returns how many felt it.
    #[inline(never)]
    fn drive(&mut self, charge: &Charge, recent: &mut Recent) -> Result<u32, Failed> {
        let Charge {
            aim,
            spear,
            time,
            own,
            ease,
            bare,
            ..
        } = charge;
        if *time > spear.harms.max(spear.throws).into() {
            return Ok(0);
        }
        let found = self.aimed_at(aim);
        let mut hits = 0;
        for (number, target) in Target::all().enumerate() {
            if !found[number] || !recent.note(number) {
                continue;
            }
            let other = along(self.pace_of(target), aim.way);
            let closer = (own - other).max(0.0);
            let blow = spear.blow(*time, *own, closer, *ease, *bare);
            // Like in the original, this is where they look, not where the target is.
            let long = root(aim.way[0] * aim.way[0] + aim.way[2] * aim.way[2]);
            let way = [aim.way[0], aim.way[2]].map(|c| c / long.max(0.01));
            hits += u32::from(self.spear(target, blow, &charge.foe, way, &charge.magic)?);
        }
        if hits > 0 {
            const SPEAR_HITS: u8 = 2;
            self.news.publish(None, |p| {
                p.varint(ENTITY_EVENT);
                p.i32(charge.foe.id);
                p.u8(SPEAR_HITS);
            });
        }
        Ok(hits)
    }

    /// How far someone has just moved, in blocks per tick.
    fn pace_of(&self, target: Target) -> [f32; 3] {
        let pace = match target {
            Target::Player(slot) => self.players[slot].as_ref().map(|p| p.pace(self.ticks)),
            Target::Mob(i) => self.mobs.list()[i].as_ref().map(|mob| mob.motion.pace()),
        };
        pace.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::ids::item::{IRON_SPEAR, IRON_SWORD, WOODEN_SPEAR};

    #[test]
    fn speed_decides_what_a_spear_does() {
        let spear = Spear::of(IRON_SPEAR).unwrap();
        assert!(Spear::of(IRON_SWORD).is_none());
        let blow = |time, own, closer| spear.blow(time, own, closer, 1.0, 1.0);
        let harm = |time, own, closer| blow(time, own, closer).harm;
        assert_eq!(harm(0, 4.5, 4.5), 0.0, "walking is too slow");
        // Running: 5.6 * 0.95 = 5.3
        assert_eq!(harm(0, 5.6, 5.6), 6.0);
        assert_eq!(harm(0, 0.0, 5.6), 6.0, "others can run into it");
        assert!(blow(0, 5.6, 5.6).throws && !blow(0, 5.6, 5.6).unseats);
        assert!(!blow(0, 0.0, 5.6).throws);
        assert!(blow(50, 11.0, 0.0).unseats && !blow(51, 11.0, 0.0).unseats);
        assert!(blow(135, 5.6, 5.6).throws && !blow(136, 5.6, 5.6).throws);
        assert!(harm(225, 5.6, 5.6) > 0.0 && harm(226, 5.6, 5.6) == 0.0);
        let wooden = Spear::of(WOODEN_SPEAR).unwrap();
        assert_eq!(wooden.blow(0, 5.6, 5.6, 1.0, 1.0).harm, 4.0);
        assert!(wooden.sounds != spear.sounds);
    }

    #[test]
    fn nobody_is_touched_twice_at_once() {
        let mut recent = Recent::default();
        assert!(recent.note(7) && !recent.note(7) && recent.note(8));
        for _ in 1..PAUSE {
            recent.pass();
            assert!(!recent.note(7));
        }
        recent.pass();
        assert!(recent.note(7));
    }
}

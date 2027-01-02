//! Horses: how players tame, feed, saddle and ride them.
//!
//! As in the original game, the client of whoever rides a horse with a saddle moves it, like a boat.
//! Without a saddle it goes where it wants to, and the player with it.

use crate::{
    blocks::Direction,
    boats::{Seat, crew},
    body::Cause,
    edits::{Failed, Flash},
    game::{Game, MAX_PLAYERS, Mode, Player},
    generated::{
        feats::HUSBANDRY_TAME_AN_ANIMAL,
        ids::{item::*, registry::*},
    },
    herds::Species,
    inventory::{Armour, Stack, Window},
    math::Turn,
    mining::Random,
    mobs::{EYES, Mob, NEUTRAL, People, Task},
    monsters::mood,
    pets::{Bond, mark},
    walking::{Matter, Spot},
};

/// What is special about one horse, and what it wears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Build {
    /// How fast it runs, from 0 to [`Self::MOST_SPEED`].
    pub speed: u8,
    /// How high it jumps, from 0 to [`Self::MOST`].
    pub jump: u8,
    /// How much health it can have beyond the least, from 0 to [`Self::MOST`].
    pub health: u8,
    pub has_saddle: bool,
    /// The kind of its armour, in the order of the items from 1 on, or 0.
    pub armour: u8,
}

/// How many kinds of armour there are for horses.
const ARMOURS: u16 = 6;
const _: () = assert!(LEATHER_HORSE_ARMOR == COPPER_HORSE_ARMOR + ARMOURS - 1);

/// The places in the window of a horse.
const SADDLES: usize = 0;
const ARMOUR: usize = 1;
pub(crate) const TACK: usize = 2;

/// The kind of armour for horses that an item is, or 0.
fn armour_of(item: u16) -> u8 {
    let kind = item.wrapping_sub(COPPER_HORSE_ARMOR);
    if kind < ARMOURS { kind as u8 + 1 } else { 0 }
}

/// Whether an item belongs into one of the places for what a horse wears. What is special about it
/// would get lost, because there is no space to remember that.
pub(crate) fn fits(place: usize, stack: Stack) -> bool {
    let is_plain = stack.extra == 0;
    is_plain
        && match place {
            SADDLES => stack.item == SADDLE,
            _ => armour_of(stack.item) != 0,
        }
}

impl Build {
    pub(crate) const MOST_SPEED: u8 = 31;
    pub(crate) const MOST: u8 = 15;

    /// A new horse. Most are neither good nor bad at anything.
    pub(crate) fn new(random: &mut Random) -> Self {
        let mut some = |most: u8| {
            let sum: f32 = (0..3).map(|_| random.up_to(1.0)).sum();
            (sum / 3.0 * f32::from(most) + 0.5) as u8
        };
        Self {
            speed: some(Self::MOST_SPEED),
            jump: some(Self::MOST),
            health: (random.below(8) + random.below(9)) as u8,
            ..Self::default()
        }
    }

    /// What a young one gets from its parents: something around the middle, and rarely more or less
    /// than both.
    fn mixed(&self, other: &Self, random: &mut Random) -> Self {
        let mut mix = |one: u8, other: u8, most: u8| {
            let [one, other, most] = [one, other, most].map(f32::from);
            let sum: f32 = (0..3).map(|_| random.up_to(1.0)).sum();
            let width = (one - other).abs() + 0.3 * most;
            let new = (one + other) / 2.0 + width * (sum / 3.0 - 0.5);
            let inside = if new > most {
                2.0 * most - new
            } else {
                new.abs()
            };
            (inside + 0.5) as u8
        };
        Self {
            speed: mix(self.speed, other.speed, Self::MOST_SPEED),
            jump: mix(self.jump, other.jump, Self::MOST),
            health: mix(self.health, other.health, Self::MOST),
            ..Self::default()
        }
    }

    /// The original's number for how fast it goes.
    pub fn pace(&self) -> f32 {
        const SLOWEST: f32 = 0.1125;
        const FASTEST: f32 = 0.3375;
        SLOWEST + (FASTEST - SLOWEST) / f32::from(Self::MOST_SPEED) * f32::from(self.speed)
    }

    /// The original's number for how high it jumps.
    pub fn leap(&self) -> f32 {
        const LOWEST: f32 = 0.4;
        const HIGHEST: f32 = 1.0;
        LOWEST + (HIGHEST - LOWEST) / f32::from(Self::MOST) * f32::from(self.jump)
    }

    pub fn most_health(&self) -> f32 {
        const LEAST: f32 = 15.0;
        LEAST + f32::from(self.health)
    }

    /// The items for its saddle and its armour, or 0.
    pub fn items(&self) -> [u16; TACK] {
        let saddle = if self.has_saddle { SADDLE } else { 0 };
        let armour = match self.armour {
            0 => 0,
            kind => COPPER_HORSE_ARMOR + u16::from(kind) - 1,
        };
        [saddle, armour]
    }

    /// Puts something on, or takes it off.
    fn wear(&mut self, [saddle, armour]: [u16; TACK]) {
        self.has_saddle = saddle == SADDLE;
        self.armour = armour_of(armour);
    }

    /// How well its armour protects it.
    pub(crate) fn armour(&self) -> Armour {
        let (points, toughness, steadiness) = match self.armour {
            0 => (0, 0, 0),
            1 => (4, 0, 0),
            2 => (5, 0, 0),
            3 => (7, 0, 0),
            4 => (11, 2, 0),
            5 => (19, 3, 1),
            _ => (3, 0, 0),
        };
        Armour {
            points,
            toughness,
            steadiness,
        }
    }
}

/// How a horse looks: its colour and its markings.
pub(crate) fn new_looks(random: &mut Random) -> [u8; 2] {
    const COLOURS: u32 = 7;
    const MARKINGS: u32 = 5;
    [COLOURS, MARKINGS].map(|kinds| random.below(kinds) as u8)
}

/// What a horse thinks of food: how much it heals, by how many seconds a young one gets older, and
/// how much better the horse likes players afterwards.
fn meal(item: u16) -> Option<(f32, i16, u8)> {
    Some(match item {
        WHEAT => (2.0, 20, 3),
        SUGAR => (1.0, 30, 3),
        HAY_BLOCK => (20.0, 180, 0),
        APPLE | CARROT => (3.0, 60, 3),
        RED_MUSHROOM => (3.0, 0, 3),
        GOLDEN_CARROT => (4.0, 60, 5),
        GOLDEN_APPLE | ENCHANTED_GOLDEN_APPLE => (10.0, 240, 10),
        _ => return None,
    })
}

/// A horse that trusts players this much gets tame at once.
const MOST_TEMPER: u8 = 100;
/// How high a player sits above the ground that the horse stands on.
const SADDLE_HEIGHT: f64 = 1.44375 - 0.6;

impl Mob {
    /// How much a horse likes players, from 0 to 100.
    fn calm_down(&mut self, by: u8) {
        self.swell = (self.swell + by).min(MOST_TEMPER);
    }

    /// Lets a horse do something for some ticks that others see.
    fn pose(&mut self, mood: u8, ticks: u8) {
        self.soaked = ticks;
        self.set_mood(mood);
    }

    /// Lets a horse stand up on its hind legs.
    pub(crate) fn rear(&mut self) {
        const TICKS: u8 = 20;
        self.pose(mood::REARS, TICKS);
    }

    /// Whether a horse stands still because of what it does.
    pub(crate) fn is_posing(&self) -> bool {
        self.species == Species::Horse && self.mood & (mood::GRAZES | mood::REARS) != 0
    }
}

/// Whether the client of its rider moves a horse.
pub(crate) fn is_led(mob: &Mob, people: &People) -> bool {
    mob.build.has_saddle && is_ridden(mob, people)
}

fn is_ridden(mob: &Mob, people: &People) -> bool {
    let mut people = people.iter().flatten();
    people.any(|person| person.rides == mob.id)
}

impl<F: Flash> Game<'_, F> {
    /// The player who sits on a horse.
    fn rider_of(&self, horse: u16) -> Option<usize> {
        crew(self.players, horse)[0]
    }

    /// What horses do on their own: heal, eat grass, and run around with someone they don't know.
    pub(crate) fn be_a_horse(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        const HEALS: u32 = 900;
        const GRAZES: u32 = 300;
        const MEAL: u8 = 50;
        if mob.soaked > 0 {
            mob.soaked -= 1;
            if mob.soaked == 0 {
                mob.set_mood(0);
            }
        }
        if self.random.below(HEALS) == 0 {
            mob.heal(1.0);
        }
        if mob.idle > 0 {
            return Ok(());
        }
        if is_ridden(mob, people) {
            if mob.bond.owner == 0 && !mob.is_going() {
                mob.task = Task::Flee;
                self.start(mob, people)?;
            }
        } else if mob.mood == 0 && self.random.below(GRAZES) == 0 {
            let below = mob.motion.spot.cell.next(Direction::Down);
            if self.world.footing(below).matter() == Matter::Grass {
                mob.stop();
                mob.pose(mood::GRAZES, MEAL);
            }
        }
        Ok(())
    }

    /// What players can do with a horse. Returns whether that was all.
    #[inline(never)]
    pub(crate) fn groom(
        &mut self,
        slot: usize,
        other_hand: bool,
        mob: &mut Mob,
    ) -> Result<bool, Failed> {
        let Some(player) = &self.players[slot] else {
            return Ok(true);
        };
        let hand = player.inventory.hand(other_hand);
        let held = player.inventory.get(hand);
        let is_tame = mob.bond.owner != 0;
        if Species::from_egg(held.item) == Some(mob.species) {
            return Ok(false);
        }
        if self.rider_of(mob.id).is_some() {
            return Ok(true);
        }
        if is_tame && player.sneaking && !mob.is_young() {
            return self.open_tack(slot, mob).map(|_| true);
        }
        if let Some(meal) = meal(held.item) {
            return self.feed(slot, hand, mob, meal).map(|_| true);
        }
        if mob.is_young() {
            return Ok(true);
        }
        if !is_tame && !held.is_empty() {
            self.get_mad(mob);
            return Ok(true);
        }
        let mut items = mob.build.items();
        let free = (0..TACK).find(|&place| items[place] == 0 && fits(place, held));
        if let Some(place) = free {
            let survival = player.mode == Mode::Survival;
            items[place] = held.item;
            self.put_on(mob, items)?;
            if survival {
                self.with_inventory(slot, |i, thrown| i.use_up(hand, Stack::default(), thrown));
            }
            return Ok(true);
        }
        self.mount(slot, mob);
        Ok(true)
    }

    /// Lets a horse eat something, if that does it any good.
    fn feed(
        &mut self,
        slot: usize,
        hand: usize,
        mob: &mut Mob,
        (heals, ages, calms): (f32, i16, u8),
    ) -> Result<(), Failed> {
        const HEARTS: u8 = 18;
        const CHEWS: u8 = 30;
        const PART: f32 = 0.2;
        let Some(player) = &self.players[slot] else {
            return Ok(());
        };
        let (fan, survival) = (mark(&player.name), player.mode == Mode::Survival);
        let is_golden = mob.eats(player.inventory.get(hand).item);
        let is_tame = mob.bond.owner != 0;
        let mut helps = false;
        if mob.health < mob.build.most_health() {
            mob.heal(heals);
            helps = true;
        }
        if mob.is_young() && ages > 0 {
            mob.grow(ages);
            helps = true;
        }
        if calms > 0 && (helps || !is_tame) && mob.swell < MOST_TEMPER {
            mob.calm_down(calms);
            helps = true;
        }
        if helps {
            let at = mob.motion.spot.exact();
            let pitch = 1.0 + self.random.up_to(PART) - self.random.up_to(PART);
            self.play(SOUND_HORSE_EAT, NEUTRAL, at, 1.0, pitch);
            mob.pose(mood::CHEWS, CHEWS);
        }
        if is_golden && is_tame && mob.age == 0 && !mob.is_in_love() {
            mob.fall_in_love(fan);
            self.tell(mob.id, HEARTS);
            helps = true;
        }
        if helps {
            if survival {
                self.with_inventory(slot, |i, thrown| i.use_up(hand, Stack::default(), thrown));
            }
            self.adopt(mob)?;
            self.remember(mob)?;
        }
        Ok(())
    }

    /// Changes what a horse wears.
    fn put_on(&mut self, mob: &mut Mob, items: [u16; TACK]) -> Result<(), Failed> {
        const VOLUME: f32 = 0.5;
        let sounds = [SOUND_HORSE_SADDLE, SOUND_HORSE_ARMOR];
        let old = mob.build.items();
        if old == items {
            return Ok(());
        }
        let at = mob.motion.spot.exact();
        for (place, sound) in sounds.into_iter().enumerate() {
            if items[place] != old[place] && items[place] != 0 {
                self.play(sound, NEUTRAL, at, VOLUME, 1.0);
            }
        }
        mob.build.wear(items);
        mob.change_looks();
        self.remember(mob)
    }

    /// Lets a horse show that it doesn't like something.
    fn get_mad(&mut self, mob: &mut Mob) {
        const VOLUME: f32 = 0.8;
        if mob.mood & mood::REARS == 0 {
            mob.rear();
            let pitch = self.pitch();
            let at = mob.motion.spot.exact();
            self.play(SOUND_HORSE_ANGRY, NEUTRAL, at, VOLUME, pitch);
        }
    }

    /// Lets a player get on a horse.
    fn mount(&mut self, slot: usize, mob: &mut Mob) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        if player.sneaking {
            return;
        }
        player.seat = Some(Seat::on(mob.id));
        mob.pose(0, 0);
        mob.stop();
        self.sit_on(slot, &mob.motion.spot);
    }

    /// Moves a player along with the horse they sit on.
    fn sit_on(&mut self, slot: usize, horse: &Spot) {
        if let Some(player) = &mut self.players[slot] {
            let mut at = horse.exact();
            at[1] += SADDLE_HEIGHT;
            let from = core::mem::replace(&mut player.at, at);
            let way = [0, 1, 2].map(|i| (at[i] - from[i]) as f32);
            player.stance.moved = Some((way, self.ticks));
            player.body.peak = at[1];
        }
    }

    /// Lets one tick pass for everyone who sits on a horse.
    #[inline(never)]
    pub(crate) fn ride(&mut self) -> Result<(), Failed> {
        /// A horse that doesn't know someone makes up its mind in one of so many ticks.
        const DECIDES: u32 = 50;
        let mut result = Ok(());
        for slot in 0..MAX_PLAYERS {
            let seat = self.players[slot].as_ref().and_then(|player| player.seat);
            let Some(seat) = seat.filter(|seat| self.boats.place_of(seat.id).is_none()) else {
                continue;
            };
            let place = self.mobs.index(seat.id);
            let horse = place.and_then(|place| self.mobs.list()[place].as_ref());
            let horse = horse.filter(|mob| mob.dying == 0).map(|mob| {
                let is_wild = mob.bond.owner == 0;
                (mob.motion.spot, is_wild)
            });
            let Some((place, (spot, is_wild))) = place.zip(horse) else {
                self.get_off(slot);
                continue;
            };
            self.sit_on(slot, &spot);
            let mut eyes = spot;
            eyes.rise(SADDLE_HEIGHT as f32 + EYES);
            let mut throws = self.world.footing(eyes.cell).is_wet();
            if is_wild && self.random.below(DECIDES) == 0 {
                let decide = |game: &mut Self, mob: &mut Mob| game.trust(slot, mob);
                let trusts = self.with_mob(place, decide).unwrap_or(Ok(true));
                throws |= matches!(trusts, Ok(false));
                result = result.and(trusts.map(|_| ()));
            }
            if throws {
                self.get_off(slot);
            }
        }
        result
    }

    /// Lets a wild horse decide about the player on its back. Returns whether they may stay, because
    /// it is tame now.
    fn trust(&mut self, slot: usize, mob: &mut Mob) -> Result<bool, Failed> {
        const TAMED: u8 = 7;
        const REFUSES: u8 = 6;
        const BETTER: u8 = 5;
        if self.random.below(MOST_TEMPER.into()) >= mob.swell.into() {
            mob.calm_down(BETTER);
            self.get_mad(mob);
            self.tell(mob.id, REFUSES);
            return Ok(false);
        }
        mob.bond.owner = Bond::SOMEONE;
        mob.give_up();
        mob.change_looks();
        self.achieve(slot, HUSBANDRY_TAME_AN_ANIMAL);
        self.tell(mob.id, TAMED);
        self.adopt(mob)?;
        self.remember(mob)?;
        Ok(true)
    }

    /// Notes where a player rides with a horse that has a saddle.
    pub(crate) fn lead(
        &mut self,
        slot: usize,
        at: [f64; 3],
        yaw: f32,
        on_ground: bool,
    ) -> Result<(), Failed> {
        /// Everyone hears it each time it has run this far, in hundredths of a block.
        const GALLOP: u16 = 500;
        const VOLUME: f32 = 0.15;
        const ALL_AROUND: f32 = 180.0;
        let seat = self.players[slot].as_ref().and_then(|player| player.seat);
        let Some(place) = seat.and_then(|seat| self.mobs.index(seat.id)) else {
            return Ok(());
        };
        let follow = |game: &mut Self, mob: &mut Mob| {
            if !mob.build.has_saddle || mob.dying > 0 {
                return Ok(());
            }
            let (from, to) = (mob.motion.spot, Spot::new(at));
            let fallen = mob.motion.follow(&mut game.world, to, on_ground);
            let yaw = Turn::degrees(yaw);
            mob.turn_to(yaw, ALL_AROUND);
            mob.head = yaw;
            if from != to {
                mob.disturb();
                let [x, _, z] = from.to(&to);
                let far = (x.abs().max(z.abs()) * 100.0).min(f32::from(GALLOP)) as u16;
                mob.pause += if on_ground { far } else { 0 };
                if mob.pause >= GALLOP {
                    mob.pause -= GALLOP;
                    game.play(SOUND_HORSE_GALLOP, NEUTRAL, at, VOLUME, 1.0);
                    if game.random.below(10) == 0 {
                        game.play(SOUND_HORSE_BREATHE, NEUTRAL, at, 4.0 * VOLUME, 1.0);
                    }
                }
            }
            game.sit_on(slot, &to);
            fallen.map_or(Ok(()), |fallen| game.come_down(mob, fallen))
        };
        self.with_mob(place, follow).unwrap_or(Ok(()))
    }

    /// Lets a horse jump, as its rider wants.
    pub(crate) fn leap(&mut self, slot: usize) {
        const VOLUME: f32 = 0.4;
        let seat = self.players[slot].as_ref().and_then(|player| player.seat);
        let horse = seat.and_then(|seat| self.mobs.index(seat.id));
        let horse = horse.and_then(|place| self.mobs.get_mut(place));
        if let Some(mob) = horse.filter(|mob| mob.build.has_saddle && mob.dying == 0) {
            mob.rear();
            let at = mob.motion.spot.exact();
            self.play(SOUND_HORSE_JUMP, NEUTRAL, at, VOLUME, 1.0);
        }
    }

    /// What a horse and its rider feel when they have fallen this far.
    pub(crate) fn land_horse(&mut self, mob: &mut Mob, fallen: f32) -> Result<(), Failed> {
        const HEARD: f32 = 1.0;
        const VOLUME: f32 = 0.4;
        const SAFE: f32 = 6.0;
        const RIDER_SAFE: f32 = 3.0;
        if fallen > HEARD {
            let at = mob.motion.spot.exact();
            self.play(SOUND_HORSE_LAND, NEUTRAL, at, VOLUME, 1.0);
        }
        let harm = ((fallen - SAFE) * 0.5) as i32;
        if harm <= 0 {
            return Ok(());
        }
        self.harm(mob, harm as f32, DAMAGE_FALL)?;
        if let Some(slot) = self.rider_of(mob.id) {
            let harm = (fallen - RIDER_SAFE) as i32 as f32;
            self.hurt(slot, Cause::Fall, harm, None);
        }
        Ok(())
    }

    /// Where someone stands who gets off a horse: to the right of it, or to the left, or where it is
    /// if there is no space.
    pub(crate) fn beside_horse(&mut self, id: u16) -> Option<[f64; 3]> {
        const AWAY: f32 = 0.9983;
        const QUARTER: u16 = 1 << 14;
        /// Blocks that are at most this much higher than the horse stands.
        const HEIGHTS: i32 = 3;
        let mob = self.mobs.get(id)?;
        let (horse, yaw) = (mob.motion.spot, mob.heading());
        for side in [QUARTER, 3 * QUARTER] {
            let way = Turn(yaw.0.wrapping_add(side)).way();
            let longer = way[0].abs().max(way[1].abs());
            let mut beside = horse;
            beside.shift(way.map(|way| way / longer * AWAY));
            let [x, _, z] = beside.exact();
            for up in 0..HEIGHTS {
                let mut cell = beside.cell;
                cell.y += up;
                if let Some(at) = self.stand_at(cell, [x, z], false) {
                    return Some(at);
                }
            }
        }
        Some(horse.exact())
    }

    /// Lets a player see and change what the horse wears that they ride.
    pub(crate) fn open_own_tack(&mut self, slot: usize) -> Result<(), Failed> {
        let seat = self.players[slot].as_ref().and_then(|player| player.seat);
        let Some(place) = seat.and_then(|seat| self.mobs.index(seat.id)) else {
            return Ok(());
        };
        let open = |game: &mut Self, mob: &mut Mob| {
            let can = mob.species == Species::Horse && mob.bond.owner != 0;
            if can {
                game.open_tack(slot, mob)
            } else {
                Ok(())
            }
        };
        self.with_mob(place, open).unwrap_or(Ok(()))
    }

    fn open_tack(&mut self, slot: usize, mob: &Mob) -> Result<(), Failed> {
        self.close(slot)?;
        if let Some(player) = &mut self.players[slot] {
            player.grooms = Some(mob.id);
            player.has_new_window = true;
            player.inventory.window = Window::Horse;
            player.show_tack(mob.build.items());
        }
        Ok(())
    }

    /// Shows a player what the horse wears whose window is open. Closes that if the horse is gone.
    #[inline(never)]
    pub(crate) fn look_at_tack(&mut self, slot: usize) {
        let Some(id) = self.players[slot].as_ref().and_then(|p| p.grooms) else {
            return;
        };
        let mob = self.mobs.get(id).filter(|mob| mob.dying == 0);
        let horse = mob.map(|mob| (mob.motion.spot, mob.size(), mob.build.items()));
        let horse = horse.filter(|(spot, size, _)| self.is_within_reach(slot, *spot, *size));
        match (horse, &mut self.players[slot]) {
            (Some((.., items)), Some(player)) => player.show_tack(items),
            _ => self.shut(slot),
        }
    }

    /// Puts on the horse what a player has put into its window, or takes it off.
    pub(crate) fn change_tack(&mut self, slot: usize) -> Result<(), Failed> {
        let Some(player) = &self.players[slot] else {
            return Ok(());
        };
        let items = [SADDLES, ARMOUR].map(|place| player.inventory.shelf(place).item);
        let Some(place) = player.grooms.and_then(|id| self.mobs.index(id)) else {
            return Ok(());
        };
        let change = |game: &mut Self, mob: &mut Mob| game.put_on(mob, items);
        self.with_mob(place, change).unwrap_or(Ok(()))
    }

    /// Decides what a foal is like. At first, it looks like one of its parents.
    pub(crate) fn mix_horses(
        &mut self,
        looks: [[u8; 2]; 2],
        builds: [Build; 2],
    ) -> ([u8; 2], Build) {
        // How often in so many cases it looks like one of them. Otherwise, it is a surprise.
        let parts = [(9, 4), (5, 2)];
        let mut new = new_looks(&mut self.random);
        for (i, (all, each)) in parts.into_iter().enumerate() {
            let parent = self.random.below(all) / each;
            if let Some(parent) = looks.get(parent as usize) {
                new[i] = parent[i];
            }
        }
        (new, builds[0].mixed(&builds[1], &mut self.random))
    }
}

impl Player {
    fn show_tack(&mut self, items: [u16; TACK]) {
        for (place, item) in items.into_iter().enumerate() {
            let stack = if item == 0 {
                Stack::default()
            } else {
                Stack::one(item)
            };
            self.inventory.set_shelf(place, stack);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANY: usize = 20_000;

    #[test]
    fn horses_are_as_strong_as_in_the_original() {
        let mut random = Random::new(3);
        let (mut paces, mut leaps, mut health) = (0.0, 0.0, 0.0);
        for _ in 0..MANY {
            let build = Build::new(&mut random);
            assert!(build.speed <= Build::MOST_SPEED);
            assert!(build.jump <= Build::MOST && build.health <= Build::MOST);
            paces += build.pace();
            leaps += build.leap();
            health += build.most_health();
        }
        let many = MANY as f32;
        assert!((paces / many - 0.225).abs() < 0.002);
        assert!((leaps / many - 0.7).abs() < 0.005);
        assert!((health / many - 22.5).abs() < 0.1);
        let best = Build {
            speed: Build::MOST_SPEED,
            jump: Build::MOST,
            health: Build::MOST,
            ..Build::default()
        };
        assert!((best.pace() - 0.3375).abs() < 1e-6 && (best.leap() - 1.0).abs() < 1e-6);
        assert!((best.most_health() - 30.0).abs() < 1e-6);
    }

    #[test]
    fn foals_are_like_their_parents_or_a_bit_better() {
        let mut random = Random::new(4);
        let parents = [(20, 10, 9), (24, 12, 11)].map(|(speed, jump, health)| Build {
            speed,
            jump,
            health,
            has_saddle: true,
            armour: 3,
        });
        let (mut sum, mut better) = (0, 0);
        for _ in 0..MANY {
            let foal = parents[0].mixed(&parents[1], &mut random);
            assert!(foal.speed <= Build::MOST_SPEED && foal.jump <= Build::MOST);
            assert!(!foal.has_saddle && foal.armour == 0);
            sum += u32::from(foal.speed);
            better += usize::from(foal.speed > 24);
        }
        let average = sum as f32 / MANY as f32;
        assert!((average - 22.0).abs() < 0.2, "{average}");
        assert!((MANY / 50..MANY / 3).contains(&better), "{better}");
    }

    #[test]
    fn armour_keeps_its_kind() {
        for item in COPPER_HORSE_ARMOR..=LEATHER_HORSE_ARMOR {
            let mut build = Build::default();
            build.wear([0, item]);
            assert_eq!(build.items(), [0, item]);
            assert!(build.armour().points > 0);
            assert!(fits(ARMOUR, Stack::one(item)) && !fits(SADDLES, Stack::one(item)));
        }
        assert_eq!(armour_of(SADDLE), 0);
        assert!(fits(SADDLES, Stack::one(SADDLE)) && !fits(ARMOUR, Stack::one(SADDLE)));
        assert!(!fits(ARMOUR, Stack::default()) && !fits(SADDLES, Stack::default()));
    }
}

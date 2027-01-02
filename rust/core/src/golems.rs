//! Golems: players build them, and they fight monsters.
//!
//! The rules and numbers are those of the original game. Since there are no villages, nobody else
//! brings iron golems into the world.

use crate::{
    blocks::{Block, Blocks as _, Direction, Pos},
    edits::{Failed, Flash},
    fighting::{PLAYERS, Target},
    game::{Game, MAX_PLAYERS, Mode},
    generated::{
        feats::ADVENTURE_SUMMON_IRON_GOLEM,
        ids::{
            block::{AIR, CARVED_PUMPKIN, IRON_BLOCK, JACK_O_LANTERN, SNOW, SNOW_BLOCK},
            item::{self, IRON_INGOT, SHEARS},
            registry::*,
        },
    },
    herds::{Species, new_animal},
    inventory::Stack,
    math::{Turn, root},
    mobs::{Mob, NEUTRAL, Person},
    monsters::Hunt,
    shots::Kind,
    terrain::Kind as Land,
    walking::Spot,
};

impl Species {
    pub fn is_golem(self) -> bool {
        matches!(self, Self::IronGolem | Self::SnowGolem)
    }
}

impl Mob {
    /// Whether a player has built an iron golem. It never fights players then.
    pub fn is_built(&self) -> bool {
        self.coat.colour != 0
    }

    /// How damaged an iron golem looks: how many quarters of its health are gone.
    pub(crate) fn cracks(&self) -> u8 {
        let part = self.health / self.species.traits().health;
        [0.75, 0.5, 0.25]
            .iter()
            .filter(|&&least| part < least)
            .count() as u8
    }
}

impl<F: Flash> Game<'_, F> {
    /// Turns blocks into a golem if a head was just added to the right ones. Golems can also be
    /// built lying down or upside down.
    #[inline(never)]
    pub(crate) fn assemble(&mut self, head: Pos) -> Result<(), Failed> {
        let kind = Block::of(self.world.block(head)).default;
        if !matches!(kind, CARVED_PUMPKIN | JACK_O_LANTERN) {
            return Ok(());
        }
        for down in [Direction::Down].into_iter().chain(Direction::ALL) {
            let body = head.next(down);
            let feet = body.next(down);
            let material = self.world.block(body);
            if !matches!(material, SNOW_BLOCK | IRON_BLOCK) || self.world.block(feet) != material {
                continue;
            }
            if material == SNOW_BLOCK {
                return self.bring_to_life(Species::SnowGolem, &[head, body, feet], feet);
            }
            for side in Direction::ALL {
                let other = side.opposite();
                let mut all = |from: Pos, state: u16| {
                    [side, other].map(|side| self.world.block(from.next(side)) == state)
                        == [true; 2]
                };
                let fits = side.axis() != down.axis()
                    && all(body, IRON_BLOCK)
                    && all(head, AIR)
                    && all(feet, AIR);
                if fits {
                    let blocks = [head, body, body.next(side), body.next(other), feet];
                    return self.bring_to_life(Species::IronGolem, &blocks, feet);
                }
            }
        }
        Ok(())
    }

    /// Puts a golem where the blocks were that it consists of, if there is space for one more.
    fn bring_to_life(&mut self, species: Species, blocks: &[Pos], feet: Pos) -> Result<(), Failed> {
        const BREAKS: i32 = 2001;
        /// Players up to this far away have helped.
        const NEAR: f32 = 5.0;
        let mut spot = Spot::on(feet);
        spot.rise(0.05);
        let mut golem = new_animal(species, Land::Plains, spot, &mut self.random);
        (golem.coat.colour, golem.yaw) = (1, Turn(0));
        let has_space = self.settle(&golem)?;
        let size = species.traits().size;
        for player in self.players.iter_mut().flatten() {
            let [x, y, z] = spot.to(&Spot::new(player.at));
            let is_near = x.abs().max(z.abs()) < size.half + NEAR + 0.3
                && -y < NEAR + 1.8
                && y < size.height + NEAR;
            if is_near && !has_space {
                player.hint = Some("There are as many animals as the server can handle");
            } else if is_near && species == Species::IronGolem {
                player.achieve(ADVENTURE_SUMMON_IRON_GOLEM);
            }
        }
        if !has_space {
            return Ok(());
        }
        for &at in blocks {
            let state = self.world.block(at);
            self.event(None, BREAKS, at, state.into());
            let changes = self.plan(|draft| draft.remove(at));
            self.drop_all(&changes, Some(at), crate::mining::Breaker::NOBODY);
            self.apply(&changes)?;
        }
        Ok(())
    }

    /// What players can do with golems: repair them with iron, and take the head off.
    pub(crate) fn tend(&mut self, slot: usize, hand: usize, mob: &mut Mob) -> Result<(), Failed> {
        const REPAIRS: f32 = 25.0;
        let Some(player) = &self.players[slot] else {
            return Ok(());
        };
        let item = player.inventory.get(hand).item;
        let survival = player.mode == Mode::Survival;
        let at = mob.motion.spot.exact();
        match (mob.species, item) {
            (Species::IronGolem, IRON_INGOT) => {
                let before = mob.health;
                mob.heal(REPAIRS);
                if mob.health == before {
                    return Ok(());
                }
                let pitch = 1.0 + self.random.around(0.2);
                self.play(SOUND_IRON_GOLEM_REPAIR, NEUTRAL, at, 1.0, pitch);
                self.consume(slot, hand, 0);
            }
            (Species::SnowGolem, SHEARS) if !mob.coat.sheared => {
                self.play(SOUND_SNOW_GOLEM_SHEAR, PLAYERS, at, 1.0, 1.0);
                mob.coat.sheared = true;
                let mut from = mob.motion.spot;
                from.rise(mob.eyes());
                self.toss(&from, Stack::one(item::CARVED_PUMPKIN));
                if survival {
                    self.wear(slot, hand, 1);
                }
            }
            _ => return Ok(()),
        }
        mob.change_looks();
        self.remember(mob)
    }

    /// Lets a golem notice a monster to fight. Returns whether it did.
    pub(crate) fn watch(&mut self, mob: &mut Mob) -> bool {
        /// How far above or below itself it cares about them.
        const HEIGHT: f32 = 4.0;
        let is_iron = mob.species == Species::IronGolem;
        let chance = if is_iron { 3 } else { 5 };
        if mob.idle > 0 || self.random.below(chance) != 0 {
            return false;
        }
        let (sight, height) = (mob.species.traits().sight, mob.size().height);
        let others = (MAX_PLAYERS..).zip(self.mobs.list());
        let others = others.filter_map(|(slot, other)| Some((slot, other.as_ref()?)));
        let foes = others.filter(|(_, other)| {
            // Iron golems are too clever to get close to a creeper.
            let is_foe = other.species.is_monster();
            is_foe && other.dying == 0 && !(is_iron && other.species == Species::Creeper)
        });
        let away = foes.filter_map(|(slot, other)| {
            let [x, y, z] = mob.motion.spot.to(&other.motion.spot);
            let is_level = y < height + HEIGHT && -y < other.size().height + HEIGHT;
            is_level.then_some((x * x + y * y + z * z, slot))
        });
        let near = away.filter(|(away, _)| *away < sight * sight);
        let Some((_, slot)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return false;
        };
        // They feel monsters through walls, but only iron golems go to look for them.
        let person = self.hunted(&[None; MAX_PLAYERS], slot as u8);
        if !is_iron && !person.is_some_and(|person| self.sees(mob, &person)) {
            return false;
        }
        mob.start_hunting(slot, Hunt::MEMORY);
        true
    }

    /// The place in the list of an iron golem that a monster sees and wants to fight, with
    /// [`MAX_PLAYERS`] added.
    pub(crate) fn golem_for(&mut self, mob: &Mob) -> Option<usize> {
        let species = mob.species;
        if !species.is_zombie() && !species.is_archer() && species != Species::Spider {
            return None;
        }
        let sight = species.traits().sight;
        let others = (MAX_PLAYERS..).zip(self.mobs.list());
        let others = others.filter_map(|(slot, other)| Some((slot, other.as_ref()?)));
        let golems = others.filter(|(_, other)| other.species == Species::IronGolem);
        let away =
            golems.map(|(slot, other)| (mob.motion.spot.square_to(&other.motion.spot), slot));
        let near = away.filter(|(away, _)| *away < sight * sight);
        let (_, slot) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        let person = self.hunted(&[None; MAX_PLAYERS], slot as u8)?;
        (self.is_fair_game(mob, &person) && self.sees(mob, &person)).then_some(slot)
    }

    /// Shows how damaged an iron golem is after it has lost so much of its health.
    pub(crate) fn crack(&mut self, mob: &mut Mob, lost: f32) {
        let now = mob.cracks();
        mob.health += lost;
        let before = mob.cracks();
        mob.health -= lost;
        if now != before {
            let at = mob.motion.spot.exact();
            self.play(SOUND_IRON_GOLEM_DAMAGE, NEUTRAL, at, 1.0, 1.0);
        }
        mob.change_looks();
    }

    /// Lets an iron golem hit someone, who then flies up.
    pub(crate) fn smite(&mut self, mob: &Mob, person: &Person) -> Result<(), Failed> {
        const SWINGS: u8 = 4;
        const UP: f32 = 0.4;
        let harm = mob.species.traits().harm;
        let harm = harm / 2.0 + self.random.below(harm as u32) as f32;
        self.tell(mob.id, SWINGS);
        if self.bite(mob, person, harm)? {
            let target = match person.slot.checked_sub(MAX_PLAYERS) {
                Some(place) => Target::Mob(place),
                None => Target::Player(person.slot),
            };
            self.shove(target, [0.0, UP, 0.0]);
        }
        let at = mob.motion.spot.exact();
        self.play(SOUND_IRON_GOLEM_ATTACK, NEUTRAL, at, 1.0, 1.0);
        Ok(())
    }

    /// Lets a snow golem throw a snowball.
    pub(crate) fn throw_snowball(&mut self, mob: &Mob, person: &Person) {
        const SPEED: f32 = 1.6;
        const SPREAD: f32 = 0.0172 * 12.0;
        let [x, y, z] = mob.motion.spot.to(&person.spot);
        let far = root(x * x + z * z);
        let height = person.size.height * 0.9 - 1.1 - (mob.eyes() - 0.1);
        let way = [x, y + height + far * 0.2, z];
        let shot = self.hurl(mob, Kind::Snowball, way, SPEED, SPREAD);
        self.shoot(shot);
        let pitch = 0.4 / (0.8 + self.random.up_to(0.4));
        let at = mob.motion.spot.exact();
        self.play(SOUND_SNOW_GOLEM_SHOOT, NEUTRAL, at, 1.0, pitch);
    }

    /// Lets a snow golem melt where it is hot or wet, and leave a trail of snow.
    #[inline(never)]
    pub(crate) fn thaw(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        /// It can't be hurt more often, in ticks.
        const HURTS: u32 = 10;
        const TRAIL: u32 = 3;
        const ASIDE: f32 = 0.25;
        let ticks = self.ticks.wrapping_add(mob.id.into());
        let spot = mob.motion.spot;
        if ticks.is_multiple_of(HURTS) {
            let is_in_water = mob.motion.depth > 0.0 && !mob.motion.in_lava;
            if is_in_water || self.rains_on(spot.cell)? {
                self.harm(mob, 1.0, DAMAGE_DROWN)?;
            }
            if self.world.terrain.column(spot.cell.x, spot.cell.z).kind == Land::Desert {
                self.harm(mob, 1.0, DAMAGE_ON_FIRE)?;
            }
        }
        let walks = mob.dying == 0 && !mob.motion.rests();
        if !walks || !ticks.is_multiple_of(TRAIL) || !self.clock.mob_griefing {
            return Ok(());
        }
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let mut corner = spot;
            corner.part[0] += x * ASIDE;
            corner.part[2] += z * ASIDE;
            corner.settle();
            let at = corner.cell;
            if !at.is_in_world() || self.world.block(at) != AIR {
                continue;
            }
            let changes = self.plan(|draft| draft.put(at, SNOW));
            if changes.iter().any(|change| change == (at, SNOW)) {
                self.apply(&changes)?;
            }
        }
        Ok(())
    }
}

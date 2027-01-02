//! Wolves and cats, and the players they belong to.
//!
//! The rules are those of the original game. Wolves live in forests and taigas. Cats only come out
//! of spawn eggs, because there are no villages.

use crate::{
    blocks::{Blocks as _, Direction},
    body::Cause,
    bytes::{Put, Word},
    crafting::{Grid, craft},
    edits::{Failed, Flash},
    fighting::{Foe, Target, Who},
    foxes::pose,
    game::{Game, MAX_PLAYERS, Mode, Name, Player},
    generated::{
        feats::HUSBANDRY_TAME_AN_ANIMAL,
        ids::{item::*, packet::play::clientbound, registry::*},
    },
    herds::Species,
    horses::Build,
    inventory::Stack,
    items::Item,
    mining::Random,
    mobs::{Mob, NEUTRAL, People, Person, Task, holds_food, nearest},
    monsters::{Hunt, mood},
    places::hash,
    terrain::Kind as Land,
    walking::{Motion, Spot},
};

/// What is special about an animal that can belong to a player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bond {
    /// The [`mark`] of the player it belongs to, or 0.
    pub owner: u16,
    /// Which of the wolves or cats it looks like, as in the registries of the game. For a horse, its
    /// markings.
    pub variant: u8,
    /// Whether its owner wants it to sit.
    pub waits: bool,
    /// Whether it sits.
    pub sits: bool,
    /// Whether it tilts its head because a player holds something good.
    pub begs: bool,
}

impl Bond {
    /// The owner of everything that belongs to all players, such as tame horses. No player has
    /// this [`mark`].
    pub const SOMEONE: u16 = 1 << 15;
}

/// The number that stands for a player as an owner.
pub fn mark(name: &Name) -> u16 {
    const BITS: u32 = 15; // as many as are stored
    ((hash(name) & ((1 << BITS) - 1)) as u16).max(1)
}

/// The bond of a new animal.
pub(crate) fn new_bond(species: Species, land: Land, random: &mut Random) -> Bond {
    let variant = match (species, land) {
        (Species::Wolf, Land::Taiga | Land::SnowyPlains) => WOLF_ASHEN,
        (Species::Wolf, _) => WOLF_WOODS,
        (Species::Cat, _) => CAT_BLACK + random.below((CAT_WHITE - CAT_BLACK) as u32 + 1) as i32,
        _ => 0,
    };
    Bond {
        variant: variant as u8,
        ..Bond::default()
    }
}

/// How healthy an animal can be. Wolves get stronger when they have an owner, and no two horses are
/// the same.
pub(crate) fn most_health(species: Species, bond: &Bond, build: &Build) -> f32 {
    const TAME_WOLF: f32 = 40.0;
    match species {
        Species::Wolf if bond.owner != 0 => TAME_WOLF,
        Species::Horse => build.most_health(),
        _ => species.traits().health,
    }
}

/// The player that an animal belongs to, if they are here.
pub(crate) fn owner_of<'a>(mob: &Mob, people: &'a People) -> Option<&'a Person> {
    let mut all = people.iter().flatten();
    all.find(|person| mob.bond.owner == person.mark)
}

/// Whether two animals can have a young one, apart from being in the mood for it.
pub(crate) fn fit_together(mob: &Mob, other: &Mob) -> bool {
    let is_ready = |mob: &Mob| match mob.species {
        Species::Horse => mob.bond.owner != 0 && mob.health >= mob.build.most_health(),
        species => !species.is_pet() || mob.bond.owner != 0,
    };
    mob.species == other.species && is_ready(mob) && is_ready(other) && !other.bond.sits
}

impl<F: Flash> Game<'_, F> {
    /// What it says now and then, or 0.
    pub(crate) fn voice(&mut self, mob: &Mob) -> i32 {
        const WEAK: f32 = 20.0;
        let is_tame = mob.bond.owner != 0;
        match mob.species {
            Species::Wolf if matches!(mob.task, Task::Hunt(_)) => SOUND_WOLF_GROWL,
            Species::Wolf if self.random.below(3) == 0 => match is_tame && mob.health < WEAK {
                true => SOUND_WOLF_WHINE,
                false => SOUND_WOLF_PANT,
            },
            Species::Fox if mob.poses(pose::SLEEPS) => SOUND_FOX_SLEEP,
            Species::Goat => mob.bleat(mob.species.traits().voice),
            Species::PolarBear if mob.is_young() => SOUND_POLAR_BEAR_AMBIENT_BABY,
            Species::Cat if !is_tame => SOUND_CAT_STRAY_AMBIENT,
            Species::Cat if mob.is_in_love() => SOUND_CAT_PURR,
            Species::Cat if self.random.below(4) == 0 => SOUND_CAT_PURREOW,
            Species::Enderman if mob.is_in(mood::ATTACKS) => SOUND_ENDERMAN_SCREAM,
            Species::Drowned if mob.motion.depth > 0.0 => SOUND_DROWNED_AMBIENT_WATER,
            species => species.traits().voice,
        }
    }

    /// Lets a pet sit down or get up, and beg. Returns whether it sits. It also does so while its
    /// owner isn't there.
    pub(crate) fn sits(&mut self, mob: &mut Mob, people: &People) -> bool {
        const NEAR: f32 = 8.0;
        let before = mob.bond;
        let is_tame = mob.bond.owner != 0;
        let wants_to = mob.bond.waits || is_tame && owner_of(mob, people).is_none();
        let can = mob.motion.on_ground && mob.motion.depth <= 0.0 && mob.fright == 0;
        mob.bond.sits = wants_to && can;
        if mob.species == Species::Wolf {
            let person = nearest(mob, people, NEAR, |person| {
                holds_food(mob, person) || is_tame && person.hands.contains(&BONE)
            });
            mob.bond.begs = person.is_some();
            if let Some(person) = person {
                mob.gaze = Some((person.slot as u8, 2));
            }
        }
        if mob.bond != before {
            mob.change_looks();
        }
        if mob.bond.sits && mob.task != Task::Nothing {
            mob.give_up();
        }
        mob.bond.sits
    }

    /// Lets a wolf notice something to hunt: skeletons, and sheep if it is a wild one. Wild cats
    /// hunt rabbits. Returns whether it did.
    pub(crate) fn scents(&mut self, mob: &mut Mob) -> bool {
        const SELDOM: u32 = 5;
        let hunts = matches!(
            mob.species,
            Species::Wolf | Species::Cat | Species::Fox | Species::PolarBear
        );
        if !hunts || mob.idle > 0 || self.random.below(SELDOM) != 0 {
            return false;
        }
        let sight = mob.species.traits().sight;
        let is_wild = mob.bond.owner == 0;
        let others = (MAX_PLAYERS..).zip(self.mobs.list());
        let others = others.filter_map(|(slot, other)| Some((slot, other.as_ref()?)));
        let prey = others.filter(|(_, other)| {
            use Species::*;
            let is_prey = match mob.species {
                Wolf if is_wild && matches!(other.species, Sheep | Rabbit | Fox) => true,
                Wolf => other.species.is_archer(),
                Cat => is_wild && other.species == Rabbit,
                Fox => matches!(other.species, Chicken | Rabbit),
                PolarBear => other.species == Fox,
                _ => false,
            };
            is_prey && other.dying == 0
        });
        let away = prey.map(|(slot, other)| (mob.motion.spot.square_to(&other.motion.spot), slot));
        let near = away.filter(|(away, _)| *away < sight * sight);
        let Some((_, slot)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return false;
        };
        mob.start_hunting(slot, Hunt::MEMORY);
        true
    }

    /// Something that only pets do and that is more important than what this one does now.
    pub(crate) fn task_of_pet(&self, mob: &Mob, people: &People) -> Option<Task> {
        const FAR: f32 = 10.0 * 10.0;
        let left = |owner: &&Person| mob.motion.spot.square_to(&owner.spot) >= FAR;
        let can_heel = mob.task.is_below(&Task::Heel) && !mob.is_tied();
        if can_heel && owner_of(mob, people).filter(left).is_some() {
            return Some(Task::Heel);
        }
        let avoid = Task::Avoid { hurries: false };
        let is_scared = mob.task.is_below(&avoid) && self.scare(mob, people).is_some();
        is_scared.then_some(avoid)
    }

    /// Whether a pet still has to go to its owner.
    pub(crate) fn heels(&self, mob: &Mob, people: &People) -> bool {
        let close = match mob.species {
            Species::Wolf => 2.0,
            _ => 5.0,
        };
        owner_of(mob, people).is_some_and(|owner| {
            let away = mob.motion.spot.square_to(&owner.spot);
            away > close * close && (mob.is_going() || away >= Self::LEFT_BEHIND)
        })
    }

    /// From this far away, squared, pets don't walk any more.
    const LEFT_BEHIND: f32 = 12.0 * 12.0;

    /// Brings a pet closer to its owner.
    pub(crate) fn heel(&mut self, mob: &mut Mob, people: &People) {
        const EVERY: u32 = 10;
        let Some(owner) = owner_of(mob, people) else {
            return;
        };
        if mob.motion.spot.square_to(&owner.spot) < Self::LEFT_BEHIND {
            self.approach(mob, &owner.spot);
        } else if self.ticks.wrapping_add(mob.id.into()) % EVERY < 2 {
            self.catch_up(mob, &owner.spot);
        }
    }

    /// Lets a pet appear next to its owner, if there is space.
    fn catch_up(&mut self, mob: &mut Mob, to: &Spot) {
        const TRIES: u32 = 10;
        for _ in 0..TRIES {
            let mut some = |most: i32| self.random.below(2 * most as u32 + 1) as i32 - most;
            let (x, z, y) = (some(3), some(3), some(1));
            if x.abs() < 2 && z.abs() < 2 {
                continue;
            }
            let mut at = to.cell;
            (at.x, at.y, at.z) = (at.x + x, at.y + y, at.z + z);
            let motion = Motion::new(Spot::on(at));
            if self.can_stand(at)
                && !crate::leaves::is_leaf(self.world.block(at.next(Direction::Down)))
                && motion.has_space(&mut self.world, mob.size())
            {
                mob.motion = motion;
                mob.stop();
                mob.wake();
                return;
            }
        }
    }

    /// Where something is that this one runs away from.
    pub(crate) fn scare(&self, mob: &Mob, people: &People) -> Option<Spot> {
        // How close players may come.
        let shy = match mob.species {
            Species::Cat if mob.bond.owner == 0 => 16.0,
            Species::Rabbit => 8.0,
            Species::Fox => 16.0,
            Species::Creeper => 0.0,
            species if species.is_archer() => 0.0,
            _ => return None,
        };
        let person = nearest(mob, people, shy, |person| mob.fears(person));
        if let Some(person) = person {
            return Some(person.spot);
        }
        // And others.
        let far = |other: &Mob| match (mob.species, other.species) {
            (Species::Fox, Species::Wolf) if other.bond.owner == 0 => 8.0,
            (Species::Creeper, Species::Cat) => 6.0,
            (Species::Rabbit, Species::Wolf) => 10.0,
            (Species::Rabbit, other) if other.is_monster() => 4.0,
            (own, Species::Wolf) if own.is_archer() => 6.0,
            _ => 0.0,
        };
        let others = self.mobs.list().iter().flatten();
        let near = others.filter_map(|other| {
            let (spot, far) = (other.motion.spot, far(other));
            let away = mob.motion.spot.square_to(&spot);
            (away < far * far).then_some((away, spot))
        });
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|near| near.1)
    }

    /// What players can only do with wolves and cats: tame them, heal them, colour their collars,
    /// and let them sit. Returns whether that was all.
    #[inline(never)]
    pub(crate) fn command(
        &mut self,
        slot: usize,
        other_hand: bool,
        mob: &mut Mob,
    ) -> Result<bool, Failed> {
        const TAMED: u8 = 7;
        const REFUSES: u8 = 6;
        let Some(player) = &self.players[slot] else {
            return Ok(true);
        };
        let hand = player.inventory.hand(other_hand);
        let item = player.inventory.get(hand).item;
        let (own, survival) = (mark(&player.name), player.mode == Mode::Survival);
        let is_own = mob.bond.owner == own;
        let is_wolf = mob.species == Species::Wolf;
        let is_food = mob.eats(item);
        let food = Item::of(item).food.as_ref();
        let most = most_health(mob.species, &mob.bond, &mob.build);
        let dye = item.checked_sub(WHITE_DYE).filter(|dye| *dye < 16);
        if mob.bond.owner == 0 {
            let is_angry = matches!(mob.task, Task::Hunt(_));
            if is_angry || !(if is_wolf { item == BONE } else { is_food }) {
                return Ok(false);
            }
            let works = self.random.below(3) == 0;
            if works {
                (mob.bond.owner, mob.bond.waits) = (own, true);
                mob.health = most_health(mob.species, &mob.bond, &mob.build).max(mob.health);
                mob.give_up();
                self.achieve(slot, HUSBANDRY_TAME_AN_ANIMAL);
            }
            self.tell(mob.id, if works { TAMED } else { REFUSES });
        } else if is_food && mob.health < most && (is_wolf || is_own) {
            let meal = food.map_or(1, |food| food.nutrition);
            mob.heal(f32::from(meal) * if is_wolf { 2.0 } else { 1.0 });
        } else if is_own && let Some(colour) = dye {
            if mob.coat.colour == colour as u8 {
                return Ok(true);
            }
            mob.coat.colour = colour as u8;
        } else if is_food && mob.wants_food() || Species::from_egg(item) == Some(mob.species) {
            return Ok(false);
        } else {
            // The other hand also comes after a bone, because clients don't know what it does.
            if is_own && !other_hand {
                mob.bond.waits = !mob.bond.waits;
                mob.give_up();
                self.remember(mob)?;
            }
            return Ok(true);
        }
        if is_food && !is_wolf {
            let at = mob.motion.spot.exact();
            self.play(SOUND_CAT_EAT, NEUTRAL, at, 1.0, 1.0);
        }
        mob.change_looks();
        if survival {
            let leftover = Stack::one(food.map_or(0, |food| food.leftover));
            self.with_inventory(slot, |i, thrown| i.use_up(hand, leftover, thrown));
        }
        self.remember(mob)?;
        Ok(true)
    }

    /// The colour of a young animal: both colours mixed if there is a dye like that, and otherwise
    /// one of them.
    pub(crate) fn mix(&mut self, colours: [u8; 2]) -> u8 {
        let mut grid = Grid::default();
        for (place, colour) in grid.iter_mut().zip(colours) {
            *place = Stack::one(WHITE_DYE + u16::from(colour));
        }
        let mixed = craft(&grid).item.checked_sub(WHITE_DYE);
        let one = colours[self.random.below(2) as usize];
        mixed.filter(|dye| *dye < 16).map_or(one, |dye| dye as u8)
    }

    /// Sends the wolves of a player after someone: a player, or an animal or monster with
    /// [`MAX_PLAYERS`] added to its place in the list.
    fn send_wolves(&mut self, owner: u16, prey: usize, spot: &Spot) {
        for wolf in self.mobs.all_mut() {
            let sight = wolf.species.traits().sight;
            let is_free = !wolf.bond.waits && !wolf.bond.sits && wolf.dying == 0;
            let is_near = wolf.motion.spot.square_to(spot) < sight * sight;
            if wolf.species == Species::Wolf && wolf.bond.owner == owner && is_free && is_near {
                wolf.start_hunting(prey, Hunt::ANGER);
            }
        }
    }

    /// Lets the wolves of a player take part when the player has hit an animal or a monster. That
    /// one is not in the list at the moment.
    #[inline(never)]
    pub(crate) fn join_in(&mut self, by: &Name, mob: &Mob) {
        let owner = mark(by);
        let is_pet = mob.bond.owner != 0
            && (mob.bond.owner == owner || matches!(mob.species, Species::Cat | Species::Horse));
        if let Some(place) = self.mobs.away
            && mob.species != Species::Creeper
            && !is_pet
        {
            self.send_wolves(owner, MAX_PLAYERS + place, &mob.motion.spot);
        }
    }

    /// The same when a player was hurt. Wolves of both sides take part.
    #[inline(never)]
    pub(crate) fn defend(&mut self, slot: usize, foe: &Foe) {
        let Some(player) = &self.players[slot] else {
            return;
        };
        let (own, spot) = (mark(&player.name), Spot::new(player.at));
        let prey = match foe.who {
            Who::Player(by) => {
                let by = mark(&by);
                if by == own {
                    return;
                }
                self.send_wolves(by, slot, &spot);
                let is_it =
                    |player: &Option<Player>| player.as_ref().is_some_and(|p| p.id == foe.id);
                self.players.iter().position(is_it)
            }
            // While a monster has its turn, it is not in the list.
            Who::Monster(Species::Creeper, _) => None,
            Who::Monster(..) => {
                (self.mobs.index(foe.id as u16).or(self.mobs.away)).map(|place| MAX_PLAYERS + place)
            }
            _ => None,
        };
        if let Some(prey) = prey {
            self.send_wolves(own, prey, &foe.at);
        }
    }

    /// Tells a player how one of their pets has died.
    #[inline(never)]
    pub(crate) fn mourn(&mut self, mob: &Mob, kind: i32, by: Option<&Foe>) {
        let mut slots = self.players.iter();
        let is_owner = |player: &Option<Player>| {
            let player = player.as_ref();
            player.is_some_and(|player| mark(&player.name) == mob.bond.owner)
        };
        let Some(slot) = slots.position(is_owner).filter(|_| mob.species.is_pet()) else {
            return;
        };
        let by = by.map(|foe| foe.who);
        let death = self.death_by(Cause::from_number(kind), by, mob.last_harm);
        let names = death.names(&mut self.world.edits);
        let own = self.world.edits.extra(mob.tag.label());
        let word = match mob.tag.name {
            0 => Word::Entity(mob.species.name()),
            _ => Word::Name(own.name()),
        };
        self.news.publish_except(!(1 << slot), |p| {
            p.varint(clientbound::SYSTEM_CHAT);
            death.tell(word, &names, p);
            p.bool(false); // in the chat
        });
    }

    /// Lets a monster or a wolf hit whom it hunts. Returns whether that was felt.
    pub(crate) fn bite(&mut self, mob: &Mob, person: &Person, harm: f32) -> Result<bool, Failed> {
        let foe = Self::foe(mob);
        let Some(i) = person.slot.checked_sub(MAX_PLAYERS) else {
            return Ok(self.hurt(person.slot, Cause::Monster, harm, Some(&foe)));
        };
        if mob.species.is_pet()
            && mob.bond.owner != 0
            && let Some(other) = self.mobs.get_mut(i)
        {
            // As if the owner had done it.
            (other.credit, other.fan) = (Mob::CREDIT, mob.bond.owner);
        }
        let own = self.mobs.away;
        let felt = self.wound_target(Target::Mob(i), harm, &foe, Cause::Monster)?;
        if felt
            && let (Some(own), Some(other)) = (own, self.mobs.get_mut(i))
            && (other.species.is_monster()
                || matches!(other.species, Species::Wolf | Species::IronGolem)
                || other.species == Species::PolarBear && !other.is_young())
            && other.species != Species::Creeper
            && other.dying == 0
        {
            other.start_hunting(MAX_PLAYERS + own, Hunt::ANGER);
        }
        Ok(felt)
    }
}

//! Fishing: the bobber on the line of a player, what bites, and what comes out of the water.
//!
//! The bobber flies and floats together with [arrows and thrown things](crate::shots). Clients move
//! it on their own, and only hear about it when something happens to it.

use crate::{
    blocks::Pos,
    edits::{Failed, Flash},
    enchantments::{
        Found, JavaRandom, choose, enchanted,
        kind::{LUCK_OF_THE_SEA, LURE},
    },
    extras::Extra,
    fighting::Target,
    flowing::current,
    game::{Game, Mode, Player},
    generated::enchantments::{IN_LOOT, NAMES},
    generated::feats::HUSBANDRY_FISHY_BUSINESS,
    generated::ids::{
        block,
        effect::{LUCK, UNLUCK},
        item::{
            BONE, BOOK, BOW, BOWL, COD, FISHING_ROD, INK_SAC, LEATHER, LEATHER_BOOTS, LILY_PAD,
            NAME_TAG, NAUTILUS_SHELL, POTION, PUFFERFISH, ROTTEN_FLESH, SADDLE, SALMON, STICK,
            STRING, TRIPWIRE_HOOK, TROPICAL_FISH,
        },
        registry::{
            PARTICLE_BUBBLE, PARTICLE_FISHING, PARTICLE_SPLASH, SOUND_FISHING_BOBBER_RETRIEVE,
            SOUND_FISHING_BOBBER_SPLASH, SOUND_FISHING_BOBBER_THROW,
        },
    },
    inventory::{OTHER_HAND, Stack},
    items::Item,
    loose::{Loose, slide},
    math::{Turn, root},
    mobs::NEUTRAL,
    shots::{Kind, Shot},
    sight,
    tables::seed,
    view,
    walking::{Size, Spot},
};

/// What a player with a line in the water waits for.
#[derive(Clone, Copy, Debug, Default)]
pub struct Line {
    /// The number of the bobber.
    pub bobber: u16,
    floats: bool,
    /// Ticks until a fish comes near, then until it bites, and then for how long it does.
    pub calm: u16,
    pub nears: u8,
    pub bites: u8,
    /// Where the fish comes from.
    from: Turn,
    /// Whether there is so much water around the bobber that there can be treasure.
    pub is_open: bool,
    /// For how many of the last ticks the bobber was not in the water, or on the ground.
    dry: u8,
    ground: u16,
    /// What is above the bobber.
    rains: bool,
    has_sky: bool,
    /// The levels of the rod's enchantments Lure and Luck of the Sea.
    lure: u8,
    luck: u8,
}

/// What can hang on a line.
enum Prey {
    Someone(Target),
    /// The place of an item in the pile.
    Thing(usize),
}

/// What lies in the water, and how often it is found compared with the others.
type Finds = [(u16, u8)];

const FISH: &Finds = &[
    (COD, 60),
    (SALMON, 25),
    (TROPICAL_FISH, 2),
    (PUFFERFISH, 13),
];
const JUNK: &Finds = &[
    (LILY_PAD, 17),
    (LEATHER_BOOTS, 10),
    (LEATHER, 10),
    (BONE, 10),
    // The original has water in it, but no item can remember that here.
    (POTION, 10),
    (STRING, 5),
    (FISHING_ROD, 2),
    (BOWL, 10),
    (STICK, 5),
    (INK_SAC, 1),
    (TRIPWIRE_HOOK, 10),
    (ROTTEN_FLESH, 10),
];
/// Bows, rods and books are also enchanted.
const TREASURE: &Finds = &[
    (NAME_TAG, 1),
    (SADDLE, 1),
    (BOW, 1),
    (FISHING_ROD, 1),
    (BOOK, 1),
    (NAUTILUS_SHELL, 1),
];

/// How a layer of blocks looks in which there could be treasure.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Layer {
    Neither,
    Water,
    Above,
}

impl Layer {
    fn of(state: u16) -> Self {
        match state {
            block::AIR | block::LILY_PAD => Self::Above,
            block::WATER => Self::Water, // only sources
            _ => Self::Neither,
        }
    }
}

/// Whether the layers from the lowest to the highest are water, and then only air.
fn is_open(layers: impl Iterator<Item = Layer>) -> bool {
    let mut last = Layer::Neither;
    for layer in layers {
        match (last, layer) {
            (_, Layer::Neither) | (Layer::Neither, Layer::Above) | (Layer::Above, Layer::Water) => {
                return false;
            }
            _ => last = layer,
        }
    }
    true
}

impl Player {
    /// Whether the player can hold a line that goes to some place.
    fn can_fish(&self, bobber: &Spot) -> bool {
        const LONGEST: f32 = 32.0;
        let hands = [self.inventory.hand(false), OTHER_HAND];
        let has_rod = hands.map(|hand| self.inventory.get(hand).item == FISHING_ROD);
        let way = Spot::new(self.at).to(bobber);
        let square = way.iter().map(|c| c * c).sum::<f32>();
        has_rod != [false; 2] && self.death.is_none() && square <= LONGEST * LONGEST
    }

    /// How much more often than usual the player finds something good.
    fn luck(&self) -> i32 {
        let level = |kind| i32::from(self.effects.level(kind));
        level(LUCK) - level(UNLUCK)
    }
}

impl<F: Flash> Game<'_, F> {
    /// Throws the bobber, or pulls it in.
    pub(crate) fn fish(&mut self, slot: usize, hand: usize) {
        let Some(player) = &self.players[slot] else {
            return;
        };
        let (at, line, id) = (player.at, player.line, player.id as u16);
        let slowness = 0.8 + self.random.up_to(0.4);
        let (sound, volume) = match line {
            Some(line) => {
                self.pull_in(slot, hand, &line);
                (SOUND_FISHING_BOBBER_RETRIEVE, 1.0)
            }
            None => {
                let (from, speed) = self.cast(slot);
                let rod = self.charms_in(slot, hand);
                let bobber = self.shoot(Shot::new(Kind::BOBBER, id, from, speed));
                if let Some(player) = &mut self.players[slot] {
                    player.line = Some(Line {
                        bobber,
                        lure: rod.level(LURE),
                        luck: rod.level(LUCK_OF_THE_SEA),
                        ..Line::default()
                    });
                }
                (SOUND_FISHING_BOBBER_THROW, 0.5)
            }
        };
        self.play(sound, NEUTRAL, at, volume, 0.4 / slowness);
    }

    /// Where a bobber starts, and how fast it is.
    fn cast(&mut self, slot: usize) -> (Spot, [f32; 3]) {
        const SPREAD: f32 = 0.010_336_5;
        const AHEAD: f64 = 0.3;
        const STEEPEST: f32 = 5.0;
        let Some(player) = &self.players[slot] else {
            return (Spot::new([0.0; 3]), [0.0; 3]);
        };
        let [x, y, z] = player.eyes();
        let [side, ahead] = Turn::degrees(player.yaw).way();
        let from = [x + f64::from(side) * AHEAD, y, z + f64::from(ahead) * AHEAD];
        let [dx, up, dz] = view::direction(player.yaw, player.pitch);
        let flat = root(dx * dx + dz * dz).max(0.001);
        let way = [side, (up / flat).clamp(-STEEPEST, STEEPEST), ahead];
        let long = root(way.iter().map(|c| c * c).sum());
        let speed = way.map(|c| {
            let mut part = || self.random.up_to(SPREAD);
            c * (0.6 / long + 0.5 + part() - part())
        });
        (Spot::new(from), speed)
    }

    /// Finds what hangs on a line, by the number of the entity.
    fn prey(&self, id: u16) -> Option<(Prey, Spot, Size)> {
        let is_it = |target: &Target| self.id_of(*target) == Some(id.into());
        if let Some(target) = Target::all().find(is_it) {
            let (spot, size) = self.place_of(target)?;
            return Some((Prey::Someone(target), spot, size));
        }
        let mut items = self.pile.items().iter().enumerate();
        items.find_map(|(i, item)| {
            let item = item.as_ref().filter(|item| item.id == i32::from(id))?;
            Some((Prey::Thing(i), item.spot, Loose::SIZE))
        })
    }

    /// The number of what a bobber hits on some part of its way.
    fn hooked(&self, shot: &Shot, free: f32) -> Option<u16> {
        const MARGIN: f32 = 0.3;
        if let Some((_, target)) = self.first_in_way(shot, free, &[]) {
            return self.id_of(target).map(|id| id as u16);
        }
        let way = shot.speed.map(|c| c * free);
        let items = self.pile.items().iter().flatten();
        let mut near = items.filter(|item| {
            let base = shot.spot.to(&item.spot);
            base.iter().all(|c| c.abs() < 4.0)
                && sight::enters(way, base, Loose::SIZE, MARGIN).is_some()
        });
        near.next().map(|item| item.id as u16)
    }

    /// Pulls in a line and whatever is on it, which wears out the rod.
    #[inline(never)]
    fn pull_in(&mut self, slot: usize, hand: usize, line: &Line) {
        const PULLS: u8 = 31;
        const FORCE: f32 = 0.1;
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        player.line = None;
        let (at, survival) = (player.at, player.mode == Mode::Survival);
        let Some(shot) = self.shots.take(line.bobber) else {
            return;
        };
        let way = shot.spot.to(&Spot::new(at));
        let holds = match shot.kind {
            Kind::Bobber { holds, .. } if holds != 0 => self.prey(holds),
            _ => None,
        };
        let mut wear = 0;
        if let Some((prey, ..)) = holds {
            let pull = way.map(|c| c * FORCE);
            wear = match prey {
                Prey::Thing(place) => {
                    self.pile.pull(place, pull);
                    3
                }
                Prey::Someone(target) => {
                    if let Target::Mob(i) = target {
                        self.with_mob(i, |_, mob| {
                            let speed = mob.motion.speed.iter_mut().zip(pull);
                            speed.for_each(|(speed, pull)| *speed += pull);
                        });
                    }
                    5
                }
            };
            self.tell(shot.id, PULLS); // clients of players who hang on it move themselves
        } else if line.bites > 0 {
            const UP: f32 = 0.08;
            let far = root(way.iter().map(|c| c * c).sum());
            let [x, y, z] = way.map(|c| c * FORCE);
            let speed = [x, y + root(far) * UP, z];
            let found = self.find(slot, line);
            if matches!(found.item, COD | SALMON | TROPICAL_FISH | PUFFERFISH) {
                self.achieve(slot, HUSBANDRY_FISHY_BUSINESS);
            }
            let id = self.new_id();
            let found = Loose::new(id, found, shot.spot.exact(), speed, 0);
            self.pile.add(found);
            let points = 1 + self.random.below(6);
            self.award([at[0], at[1] + 0.5, at[2] + 0.5], points);
            wear = 1;
        }
        if shot.stuck {
            wear = 2;
        }
        if survival && wear > 0 {
            self.wear(slot, hand, wear);
        }
    }

    /// Something that a player finds in the water.
    fn find(&mut self, slot: usize, line: &Line) -> Stack {
        let luck = self.players[slot].as_ref().map_or(0, Player::luck) + i32::from(line.luck);
        let junk = (10 - 2 * luck).max(0) as u32;
        let treasure = if line.is_open {
            (5 + 2 * luck).max(0)
        } else {
            0
        } as u32;
        let fish = (85 - luck).max(0) as u32;
        // The share that is left of what has been used already, at most, in percent.
        let (finds, left) = match self.random.below(junk + treasure + fish) {
            n if n < junk => (JUNK, 90),
            n if n < junk + treasure => (TREASURE, 25),
            _ => (FISH, 0),
        };
        let all = finds.iter().map(|&(_, often)| u32::from(often)).sum();
        let mut n = self.random.below(all);
        let mut item = COD;
        for &(find, often) in finds {
            if n < u32::from(often) {
                item = find;
                break;
            }
            n -= u32::from(often);
        }
        let count = if item == INK_SAC { 10 } else { 1 };
        if item == POTION {
            return Stack::water_bottle();
        }
        let mut stack = Stack::new(item.into(), count);
        let durability = u32::from(Item::of(item).durability);
        if durability > 0 {
            let left = durability * self.random.below(left * 10) / 1000;
            stack.damage = (durability - left.max(1)) as u16;
        }
        if matches!(item, BOW | BOOK) || item == FISHING_ROD && finds == TREASURE {
            return self.enchanted(stack);
        }
        stack
    }

    /// The same item with random enchantments, like those of the most expensive ones on a table.
    #[inline(never)]
    fn enchanted(&mut self, stack: Stack) -> Stack {
        const POWER: i32 = 30;
        let mut random = JavaRandom::new(seed(&mut self.random));
        let mut found = Found::default();
        let (mut all, mut count) = ([0; NAMES.len()], 0);
        for kind in (0..NAMES.len() as u8).filter(|kind| IN_LOOT >> kind & 1 != 0) {
            all[count] = kind;
            count += 1;
        }
        choose(&mut random, stack.item, POWER, &all[..count], &mut found);
        let mut extra = Extra::default();
        for (kind, level) in found.iter() {
            extra.enchantments.set(kind, level);
        }
        let item = enchanted(stack.item);
        let result = self.world.edits.with_extra(Stack { item, ..stack }, &extra);
        result.ok().flatten().unwrap_or(stack)
    }

    /// Lets a bobber fly or float for one tick. Returns whether it is still there.
    #[inline(never)]
    pub(crate) fn float(&mut self, shot: &mut Shot) -> Result<bool, Failed> {
        let by = i32::from(shot.by);
        let is_owner = |player: &Option<Player>| player.as_ref().is_some_and(|p| p.id == by);
        let slot = self.players.iter().position(is_owner);
        let player = slot.and_then(|slot| self.players[slot].as_ref());
        let line = player.and_then(|player| {
            let line = player.line.filter(|line| line.bobber == shot.id)?;
            player.can_fish(&shot.spot).then_some(line)
        });
        let (Some(slot), Some(mut line)) = (slot, line) else {
            if let Some(player) = slot.and_then(|slot| self.players[slot].as_mut())
                && player.line.is_some_and(|line| line.bobber == shot.id)
            {
                player.line = None;
            }
            return Ok(false);
        };
        let result = self.drift(shot, &mut line);
        let stays = result.unwrap_or(true);
        if let Some(player) = &mut self.players[slot] {
            player.line = stays.then_some(line);
        }
        result.map(|_| stays)
    }

    fn drift(&mut self, shot: &mut Shot, line: &mut Line) -> Result<bool, Failed> {
        const LIFETIME: u16 = 1200;
        const GRAVITY: f32 = 0.03;
        const DRAG: f32 = 0.92;
        const PULL: f32 = 0.014;
        const CHECKED: u16 = 10;
        /// Clients get the place again after this many ticks: while it flies, and later.
        const SHOWN: [u16; 2] = [5, 40];
        line.ground = if shot.stuck { line.ground + 1 } else { 0 };
        if line.ground >= LIFETIME {
            return Ok(false);
        }
        let Kind::Bobber { holds, .. } = shot.kind else {
            return Ok(false);
        };
        if holds != 0 {
            if let Some((_, spot, size)) = self.prey(holds) {
                shot.spot = spot;
                shot.spot.rise(size.height * 0.8);
                return Ok(true);
            }
            shot.kind = Kind::BOBBER;
            shot.revision = shot.revision.wrapping_add(1);
        }
        let cell = shot.spot.cell;
        let water = match self.world.footing(cell).is_wet() {
            true => current(&mut self.world, cell).filter(|water| !water.is_lava),
            false => None,
        };
        if shot.stuck {
            let stays = !shot.age.is_multiple_of(CHECKED) || self.is_held(&shot.spot);
            if water.is_none() && stays {
                return Ok(true);
            }
            shot.stuck = false;
        }
        if let Some(water) = &water {
            let speed = shot.speed.iter_mut().zip(water.pull);
            speed.for_each(|(speed, way)| *speed += way * PULL);
        }
        if line.floats {
            let height = water.as_ref().map_or(0.0, |water| water.height.min(1.0));
            let mut off = shot.spot.part[1] + shot.speed[1] - height;
            if off.abs() < 0.01 {
                off += 0.1f32.copysign(off);
            }
            shot.speed[0] *= 0.9;
            shot.speed[1] -= off * self.random.up_to(0.2);
            shot.speed[2] *= 0.9;
            if water.is_some() {
                line.dry = line.dry.saturating_sub(1);
                if line.bites > 0 {
                    let part = self.random.up_to(0.1);
                    shot.speed[1] -= self.random.up_to(part);
                }
                self.lure(shot, line)?;
            } else {
                line.dry = (line.dry + 1).min(10);
            }
        } else if water.is_some() {
            let [x, y, z] = shot.speed;
            shot.speed = [x * 0.3, y * 0.2, z * 0.3];
            line.floats = true;
            shot.revision = shot.revision.wrapping_add(1);
            return Ok(true);
        } else {
            shot.has_left = shot.has_left || self.has_left(shot);
            let block = sight::first_block(&mut self.world, &shot.spot, shot.speed);
            let free = block.map_or(1.0, |(free, _)| free);
            if let Some(holds) = self.hooked(shot, free) {
                shot.kind = Kind::Bobber {
                    holds,
                    bites: false,
                };
                shot.speed = [0.0; 3];
                shot.revision = shot.revision.wrapping_add(1);
                return Ok(true);
            }
        }
        if water.is_none() {
            shot.speed[1] -= GRAVITY;
        }
        let slide = slide(&mut self.world, &mut shot.spot, &mut shot.speed);
        shot.stuck = slide.landed && water.is_none();
        if !line.floats && (slide.landed || slide.bumped) {
            shot.speed = [0.0; 3];
        }
        shot.speed = shot.speed.map(|c| c * DRAG);
        let is_due = shot.age.is_multiple_of(SHOWN[usize::from(line.floats)]);
        if shot.stuck || is_due {
            shot.revision = shot.revision.wrapping_add(1);
        }
        Ok(shot.spot.cell.y > crate::terrain::MIN_Y - 64)
    }

    /// Lets a tick pass in which a fish may come and bite.
    fn lure(&mut self, shot: &mut Shot, line: &mut Line) -> Result<(), Failed> {
        /// The sky is only looked at now and then, because that takes long.
        const LOOKS: u16 = 32;
        let cell = shot.spot.cell;
        if line.bites > 0 {
            line.bites -= 1;
            if line.bites == 0 {
                (line.calm, line.nears) = (0, 0);
                shot.kind = Kind::BOBBER;
                shot.revision = shot.revision.wrapping_add(1);
            }
            return Ok(());
        }
        if line.calm == 0 && line.nears == 0 || shot.age.is_multiple_of(LOOKS) {
            let above = Pos {
                y: cell.y + 1,
                ..cell
            };
            line.has_sky = self.world.sees_sky(above)?;
            line.rains = line.has_sky && self.rains_on(above)?;
        }
        let mut passed = 1;
        if line.rains && self.random.below(4) == 0 {
            passed += 1;
        }
        if !line.has_sky && self.random.below(2) == 0 {
            passed -= 1;
        }
        if line.nears > 0 {
            line.nears = line.nears.saturating_sub(passed);
            if line.nears > 0 {
                self.show_fish(shot, line);
                return Ok(());
            }
            line.is_open &= line.dry < 10 && self.is_open_water(cell)?;
            line.bites = 20 + self.random.below(21) as u8;
            shot.kind = Kind::Bobber {
                holds: 0,
                bites: true,
            };
            shot.speed[1] = -0.4 * (0.6 + self.random.up_to(0.4));
            shot.revision = shot.revision.wrapping_add(1);
            self.splash_around(&shot.spot);
        } else if line.calm > 0 {
            line.calm = line.calm.saturating_sub(passed.into());
            // The closer the fish is, the more often the water moves.
            let often = match line.calm {
                0..20 => 150 + (20 - line.calm) * 50,
                20..40 => 150 + (40 - line.calm) * 20,
                40..60 => 150 + (60 - line.calm) * 10,
                _ => 150,
            };
            if self.random.below(1000) < often.into() {
                let far = 2.5 + self.random.up_to(3.5);
                let way = Turn(self.random.below(1 << 16) as u16).way();
                let count = 2 + self.random.below(2) as i32;
                self.show_in_water(shot, way.map(|c| c * far), |game, at| {
                    game.show_particles(PARTICLE_SPLASH, at, [0.1, 0.0, 0.1], 0.0, count);
                });
            }
            if line.calm == 0 {
                line.from = Turn(self.random.below(1 << 16) as u16);
                line.nears = 20 + self.random.below(61) as u8;
                line.is_open = line.dry < 10 && self.is_open_water(cell)?;
            }
        } else {
            // With the enchantment Lure, this is 0 now and then, and comes again in the next tick.
            let sooner = 100 * u16::from(line.lure);
            line.calm = (100 + self.random.below(501) as u16).saturating_sub(sooner);
        }
        Ok(())
    }

    /// Shows the trail of a fish that comes to the bobber.
    fn show_fish(&mut self, shot: &Shot, line: &mut Line) {
        const TURNS: f32 = 9.188;
        let mut part = || self.random.up_to(TURNS);
        let turn = Turn::degrees(part() - part());
        let bubbles = self.random.below(100) < 15;
        line.from = Turn(line.from.0.wrapping_add(turn.0));
        let way = line.from.way();
        // The original shows both sides of the trail in each tick.
        let side = if shot.age.is_multiple_of(2) {
            0.04
        } else {
            -0.04
        };
        let far = f32::from(line.nears) * 0.1;
        self.show_in_water(shot, way.map(|c| c * far), |game, at| {
            if bubbles {
                let mut below = *at;
                below.rise(-0.1);
                game.show_particles(PARTICLE_BUBBLE, &below, [way[0], 0.1, way[1]], 0.0, 1);
            }
            let away = [way[1] * side, 0.01, -way[0] * side];
            game.show_particles(PARTICLE_FISHING, at, away, 1.0, 0);
        });
    }

    /// Shows something on the surface at some distance from a bobber, if there is water.
    fn show_in_water(&mut self, shot: &Shot, away: [f32; 2], show: impl FnOnce(&mut Self, &Spot)) {
        let mut at = shot.spot;
        at.shift(away);
        if self.world.footing(at.cell).is_wet() {
            at.part[1] = 1.0;
            show(self, &at);
        }
    }

    /// A fish bites.
    fn splash_around(&mut self, spot: &Spot) {
        const SPREAD: [f32; 3] = [0.25, 0.0, 0.25];
        let mut part = || self.random.up_to(0.4);
        let pitch = 1.0 + part() - part();
        let at = spot.exact();
        self.play(SOUND_FISHING_BOBBER_SPLASH, NEUTRAL, at, 0.25, pitch);
        let mut above = *spot;
        above.rise(0.5);
        for kind in [PARTICLE_BUBBLE, PARTICLE_FISHING] {
            self.show_particles(kind, &above, SPREAD, 0.2, 6);
        }
    }

    /// Whether there is enough water around a place for treasure.
    #[inline(never)]
    fn is_open_water(&mut self, at: Pos) -> Result<bool, Failed> {
        const AROUND: i32 = 2;
        let corner = Pos {
            x: at.x - AROUND,
            y: at.y - 1,
            z: at.z - AROUND,
        };
        let size = [5, 4, 5];
        let grid = (self.world).survey(corner, size, &|state| Layer::of(state) as u8)?;
        Ok(is_open((0..size[1]).map(|y| {
            let places = (0..size[0] * size[2]).map(|i| Pos {
                x: corner.x + i % size[0],
                y: corner.y + y,
                z: corner.z + i / size[0],
            });
            [Layer::Water, Layer::Above]
                .into_iter()
                .find(|&layer| places.clone().all(|at| grid.get(at) == layer as u8))
                .unwrap_or(Layer::Neither)
        })))
    }
}

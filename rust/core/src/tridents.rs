//! Tridents: how they are thrown and come back, and how players spin through the rain with them.
//!
//! The rules and numbers are those of the original game.

use crate::{
    body::Cause,
    edits::{Failed, Flash},
    enchantments::kind::{CHANNELING, IMPALING, LOYALTY, RIPTIDE},
    fighting::{Foe, PLAYERS, Target, Who},
    game::{Game, Mode, Player},
    generated::{
        feats::ADVENTURE_THROW_TRIDENT,
        ids::{item::TRIDENT, registry::*},
    },
    inventory::{OTHER_HAND, Stack},
    items::Item,
    math::root,
    mobs::NEUTRAL,
    shots::{Keep, Kind, Shot, directions},
    walking::Spot,
};

/// How much one hurts that is thrown.
pub(crate) const HARM: f32 = 8.0;
/// For how many ticks a player spins who uses one in the water or in rain.
const SPINS: u8 = 20;

impl Kind {
    /// One without enchantments.
    pub(crate) const TRIDENT: Self = Self::Trident {
        extra: 0,
        worn: 0,
        loyalty: 0,
        returns: false,
    };

    fn of_trident(stack: Stack, loyalty: u8) -> Self {
        Self::Trident {
            extra: stack.extra,
            worn: stack.damage,
            loyalty,
            returns: false,
        }
    }
}

impl Shot {
    /// The same trident as an item.
    fn trident(&self) -> Stack {
        match self.kind {
            Kind::Trident { extra, worn, .. } => Stack {
                extra,
                damage: worn,
                ..Stack::one(TRIDENT)
            },
            _ => Stack::default(),
        }
    }

    /// Whether it is a trident on its way back to whoever threw it.
    pub(crate) fn returns(&self) -> bool {
        matches!(self.kind, Kind::Trident { returns: true, .. })
    }

    /// Whether it stays until someone takes it, no matter how long that takes.
    pub(crate) fn is_loyal(&self) -> bool {
        let is_loyal = matches!(self.kind, Kind::Trident { loyalty: 1.., .. });
        is_loyal && self.keep == Keep::Everyone
    }

    /// The item that players get who pick it up.
    pub(crate) fn item(&self) -> Stack {
        match self.kind {
            Kind::Trident { .. } => self.trident(),
            _ => self.tip.item(),
        }
    }
}

impl Player {
    /// Whether the player spins with a trident at the moment.
    pub(crate) fn spins(&self) -> bool {
        self.spin > 0
    }
}

/// Whether something would break the next time it is used.
pub(crate) fn is_almost_broken(stack: Stack) -> bool {
    stack.damage + 1 >= Item::of(stack.item).durability
}

impl<F: Flash> Game<'_, F> {
    /// Whether a player is in the water or in the rain.
    pub(crate) fn is_soaked(&mut self, slot: usize) -> bool {
        const TALL: f32 = 1.8;
        let Some(player) = self.players[slot].as_ref() else {
            return false;
        };
        if player.seat.is_some() {
            return false; // it takes space to spin
        }
        let feet = Spot::new(player.at);
        let mut head = feet;
        head.rise(TALL);
        let mut rains = |spot: Spot| self.rains_on(spot.cell).unwrap_or(false);
        rains(feet) || rains(head) || self.world.footing(feet.cell).is_wet()
    }

    /// Whether a player can hold up the trident in a hand now, to throw it or to spin with it.
    pub(crate) fn can_raise(&mut self, slot: usize, hand: usize) -> bool {
        let stack = self.players[slot].as_ref();
        let stack = stack.map_or(Stack::default(), |player| player.inventory.get(hand));
        let spins = self.charms_of(stack).level(RIPTIDE) > 0;
        !is_almost_broken(stack) && (!spins || self.is_soaked(slot))
    }

    /// Lets go of a trident that a player has held up since some tick.
    #[inline(never)]
    pub(crate) fn let_fly(&mut self, slot: usize, hand: usize, since: u32) {
        const LEAST: u32 = 10;
        const SPEED: f32 = 2.5;
        let magic = self.charms_in(slot, hand);
        let riptide = magic.level(RIPTIDE);
        let Some(player) = self.players[slot].as_ref() else {
            return;
        };
        let (at, creative) = (player.at, player.mode == Mode::Creative);
        let is_ready = self.ticks.wrapping_sub(since) >= LEAST;
        if !is_ready || is_almost_broken(player.inventory.get(hand)) {
            return;
        }
        let wears = u8::from(!creative);
        if riptide > 0 {
            if !self.is_soaked(slot) {
                return;
            }
            self.wear(slot, hand, wears);
            if let Some(player) = &mut self.players[slot] {
                player.spin = SPINS;
            }
            let sound = match riptide {
                1 => SOUND_TRIDENT_RIPTIDE_1,
                2 => SOUND_TRIDENT_RIPTIDE_2,
                _ => SOUND_TRIDENT_RIPTIDE_3,
            };
            self.play(sound, PLAYERS, at, 1.0, 1.0);
            return;
        }
        self.wear(slot, hand, wears);
        let stack = self.players[slot].as_ref();
        let stack = stack.map_or(Stack::default(), |player| player.inventory.get(hand));
        let kind = Kind::of_trident(stack, magic.level(LOYALTY));
        let Some(mut shot) = self.thrown(slot, kind, SPEED) else {
            return;
        };
        shot.keep = if creative {
            Keep::Creative
        } else {
            Keep::Everyone
        };
        self.shoot(shot);
        self.consume(slot, hand, 0);
        self.play(SOUND_TRIDENT_THROW, PLAYERS, at, 1.0, 1.0);
    }

    /// Lets a trident hit someone. It can't hurt anyone else afterwards.
    #[inline(never)]
    pub(crate) fn impale(&mut self, shot: &mut Shot, target: Target) -> Result<(), Failed> {
        let magic = self.charms_of(shot.trident());
        let amount = shot.harm + self.impaling(magic.level(IMPALING), target);
        shot.harm = 0.0;
        let place = self.place_of(target).map(|(spot, _)| spot);
        let foe = self.foe_behind(shot);
        let felt = self.wound_target(target, amount, &foe, Cause::Trident)?;
        self.play(SOUND_TRIDENT_HIT, NEUTRAL, shot.spot.exact(), 1.0, 1.0);
        if !felt {
            return Ok(());
        }
        let mut players = self.players.iter_mut().flatten();
        if let Some(player) = players.find(|player| player.id == i32::from(shot.by)) {
            player.achieve(ADVENTURE_THROW_TRIDENT);
            player.stance.has_hit |= matches!(target, Target::Player(_));
        }
        if magic.level(CHANNELING) > 0
            && let Some(spot) = place.filter(|_| self.clock.weather.is_thundering())
            && self.world.sees_sky(spot.cell)?
        {
            const LOUD: f32 = 5.0;
            self.play(SOUND_TRIDENT_THUNDER, NEUTRAL, spot.exact(), LOUD, 1.0);
            self.strike_at(spot.cell)?;
        }
        Ok(())
    }

    /// How much more the enchantment hurts those who live in the water.
    pub(crate) fn impaling(&self, level: u8, target: Target) -> f32 {
        let Target::Mob(i) = target else { return 0.0 };
        let mob = self.mobs.list()[i].as_ref();
        match mob.is_some_and(|mob| mob.species.is_swimmer()) {
            true => 2.5 * f32::from(level),
            false => 0.0,
        }
    }

    /// Lets a loyal trident fly back to whoever threw it, through everything. Returns whether it is
    /// still there afterwards, or `None` if it isn't on its way back.
    #[inline(never)]
    pub(crate) fn come_back(&mut self, shot: &mut Shot) -> Option<bool> {
        const LINGERS: u16 = 4;
        /// How often clients are told where it is.
        const TOLD: u16 = 10;
        const DRAG: f32 = 0.99;
        let Kind::Trident {
            loyalty, returns, ..
        } = &mut shot.kind
        else {
            return None;
        };
        if shot.stuck && shot.age > LINGERS {
            shot.harm = 0.0;
        }
        if *loyalty == 0 || shot.harm > 0.0 {
            return None;
        }
        let mut players = self.players.iter().flatten();
        let Some(owner) = players.find(|player| player.id == i32::from(shot.by)) else {
            *returns = false;
            return None;
        };
        if owner.death.is_some() {
            if shot.keep == Keep::Everyone {
                self.toss(&shot.spot, shot.trident());
            }
            return Some(false);
        }
        let [x, y, z] = shot.spot.to(&Spot::new(owner.eyes()));
        let pull = f32::from(*loyalty);
        if !*returns {
            const LOUD: f32 = 10.0;
            *returns = true;
            (shot.stuck, shot.age) = (false, 0);
            self.play(SOUND_TRIDENT_RETURN, NEUTRAL, shot.spot.exact(), LOUD, 1.0);
        }
        let far = root(x * x + y * y + z * z).max(0.01);
        shot.spot.rise(y * 0.015 * pull);
        for ((speed, part), way) in (shot.speed.iter_mut().zip(&mut shot.spot.part)).zip([x, y, z])
        {
            *speed = *speed * 0.95 + way / far * 0.05 * pull;
            *part += *speed;
            *speed *= DRAG;
        }
        shot.spot.settle();
        // It flies backwards.
        (shot.yaw, shot.pitch) = directions(shot.speed.map(|speed| -speed));
        if shot.age.is_multiple_of(TOLD) {
            shot.revision = shot.revision.wrapping_add(1);
        }
        Some(true)
    }

    /// Lets a player who spins with a trident hit the first one in their way.
    pub(crate) fn whirl(&mut self, slot: usize) -> Result<(), Failed> {
        let ticks = self.ticks;
        let Some(player) = self.players[slot].as_mut().filter(|player| player.spins()) else {
            return Ok(());
        };
        player.spin -= 1;
        let inventory = &player.inventory;
        let main = inventory.hand(false);
        let hand = match inventory.get(main).item {
            TRIDENT => main,
            _ => OTHER_HAND,
        };
        let (way, survival) = (player.pace(ticks), player.mode == Mode::Survival);
        let foe = Foe {
            id: player.id,
            who: Who::Player(player.name),
            at: Spot::new(player.at),
            disarms: false,
        };
        let touches = |target: &Target| {
            const HALF: f32 = 0.3;
            const TALL: f32 = 1.8;
            let Some((spot, size)) = self.place_of(*target) else {
                return false;
            };
            // Everywhere it was in this tick.
            let [x, y, z] = foe.at.to(&spot);
            let is_within = |c: f32, way: f32, below: f32, above: f32| {
                c < above + (-way).max(0.0) && c > below - way.max(0.0)
            };
            let wide = HALF + size.half;
            *target != Target::Player(slot)
                && is_within(x, way[0], -wide, wide)
                && is_within(z, way[2], -wide, wide)
                && is_within(y, way[1], -size.height, TALL)
        };
        let Some(target) = Target::all().find(touches) else {
            return Ok(());
        };
        let magic = self.charms_in(slot, hand);
        let amount = HARM + self.sharpness(&magic, target);
        if let Some(player) = &mut self.players[slot] {
            player.spin = 0;
            player.safe_until = None; // whoever fights doesn't need it
        }
        if self.wound_target(target, amount, &foe, Cause::Player)? && survival {
            self.wear(slot, hand, 1);
        }
        Ok(())
    }
}

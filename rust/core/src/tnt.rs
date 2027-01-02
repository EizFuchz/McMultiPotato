//! TNT: what lights it, how it falls, and when it explodes. [Signals](crate::signals) do that too.

use crate::{
    blocks::Pos,
    edits::{Failed, Flash},
    experience::MAX_ORBS,
    fighting::{Foe, Who},
    game::Game,
    generated::ids::{
        block::{AIR, TNT},
        registry::SOUND_TNT_PRIMED,
    },
    loose::MAX_LOOSE,
    math::{Turn, root},
    shots::{Kind, MAX_SHOTS, Shot},
    terrain::MIN_Y,
    walking::{Motion, Size, Spot},
};

/// Ticks until lit TNT explodes.
pub const FUSE: u8 = 80;
/// The strength of its explosion.
pub(crate) const STRENGTH: f32 = 4.0;
const SIZE: Size = Size {
    half: 0.49,
    height: 0.98,
};
/// How much space other things take that fly.
const SMALL: Size = Size {
    half: 0.125,
    height: 0.25,
};

pub(crate) fn is_tnt(state: u16) -> bool {
    // The state before explodes when someone breaks it, but only commands make it.
    (TNT - 1..=TNT).contains(&state)
}

impl<F: Flash> Game<'_, F> {
    /// Lights TNT in the next tick if something gives it a signal.
    #[inline(never)]
    pub(crate) fn check_signal(&mut self, tnt: Pos) {
        if !self.later.is_waiting(tnt) && self.has_signal(tnt) {
            self.later.wait(tnt, self.ticks);
        }
    }

    /// Lights TNT. Returns false if too much of it burns already.
    pub(crate) fn light_tnt(&mut self, at: Pos, by: u16) -> Result<bool, Failed> {
        if !self.free_tnt(at, by, FUSE) {
            return Ok(false);
        }
        self.sound(None, SOUND_TNT_PRIMED, at, 1.0, 1.0);
        self.change(at, AIR)?;
        Ok(true)
    }

    /// Lights TNT that got a signal, or that waits since an explosion.
    #[inline(never)]
    pub(crate) fn light_waiting(&mut self, at: Pos) -> Result<(), Failed> {
        const PAUSE: u32 = 5;
        let is_lit = if self.has_signal(at) {
            self.light_tnt(at, 0)?
        } else {
            let is_lit = self.kindle(at);
            if is_lit {
                self.change(at, AIR)?;
            }
            is_lit
        };
        if !is_lit {
            self.later.wait(at, self.ticks + PAUSE);
        }
        Ok(())
    }

    /// Lets an explosion light TNT, which explodes soon after.
    pub(crate) fn kindle(&mut self, at: Pos) -> bool {
        let fuse = FUSE / 8 + self.random.below(u32::from(FUSE) / 4) as u8;
        self.free_tnt(at, self.blast.by, fuse)
    }

    /// Makes something that moves of TNT, if there is space for more. Then the block has to
    /// disappear.
    fn free_tnt(&mut self, at: Pos, by: u16, fuse: u8) -> bool {
        const HOP: f32 = 0.2;
        const DRIFT: f32 = 0.02;
        let [x, z] = Turn(self.random.below(1 << 16) as u16).way();
        let speed = [x * DRIFT, HOP, z * DRIFT];
        let mut shot = Shot::new(Kind::Tnt(fuse), by, Spot::on(at), speed);
        (shot.yaw, shot.pitch) = (Turn(0), Turn(0));
        let has_space = self.shots.has_space_for_tnt();
        if has_space {
            self.shoot(shot);
        }
        has_space
    }

    /// Lets one tick pass for lit TNT. Returns whether it is still there.
    #[inline(never)]
    pub(crate) fn burn_tnt(&mut self, tnt: &mut Shot, fuse: u8) -> Result<bool, Failed> {
        /// A little above its lower side.
        const MIDDLE: f32 = SIZE.height / 16.0;
        let mut motion = Motion::new(tnt.spot);
        motion.speed = tnt.speed;
        motion.tumble(&mut self.world, SIZE);
        (tnt.spot, tnt.speed) = (motion.spot, motion.speed);
        // If something else explodes, it waits.
        if tnt.age < fuse.into() || !self.blast.is_over() {
            return Ok(tnt.spot.cell.y > MIN_Y - 64);
        }
        let by = i32::from(tnt.by);
        let mut players = self.players.iter().flatten();
        let (id, who) = match players.find(|player| player.id == by) {
            Some(player) => (by, Who::Player(player.name)),
            None => (tnt.id.into(), Who::Tnt),
        };
        let mut at = tnt.spot;
        at.rise(MIDDLE);
        self.explode(STRENGTH, &Foe::new(id, who, at))
            .map(|()| false)
    }

    /// Lets an explosion throw everything that flies or burns, and destroy what lies around.
    #[inline(never)]
    pub(crate) fn blow_things(&mut self, from: &Spot, strength: f32) {
        let reach = 2.0 * strength;
        for place in 0..MAX_SHOTS {
            let Some(shot) = self.shots.list()[place].filter(|shot| !shot.stuck) else {
                continue;
            };
            let way = from.to(&shot.spot);
            let long = root(way.iter().map(|c| c * c).sum());
            if long >= reach {
                continue;
            }
            let size = match shot.kind {
                Kind::Tnt(_) => SIZE,
                _ => SMALL,
            };
            let force = (1.0 - long / reach) * self.share_in_sight(from, &shot.spot, size);
            self.shots
                .push(place, way.map(|c| c / long.max(0.01) * force));
        }
        for place in 0..MAX_LOOSE {
            if let Some(item) = &self.pile.items()[place]
                && self.destroys(from, reach, item.spot)
            {
                self.pile.remove(place);
            }
        }
        for place in 0..MAX_ORBS {
            if let Some(orb) = &self.orbs.list()[place]
                && self.destroys(from, reach, orb.spot)
            {
                self.orbs.remove(place);
            }
        }
    }

    /// Whether something small that lies somewhere doesn't survive an explosion.
    fn destroys(&mut self, from: &Spot, reach: f32, mut at: Spot) -> bool {
        // Further away, it doesn't harm them enough.
        const SHARE: f32 = 0.85;
        at.rise(SMALL.height / 2.0);
        let way = from.to(&at);
        let square: f32 = way.iter().map(|c| c * c).sum();
        square < (reach * SHARE) * (reach * SHARE)
            && crate::sight::first_block(&mut self.world, from, way).is_none()
    }
}

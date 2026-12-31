//! Arrows in the air, and those that are stuck somewhere.

use crate::{
    blocks::Pos,
    body::Cause,
    edits::{Failed, Flash},
    fighting::{Foe, Target, Who},
    game::Game,
    generated::ids::registry::{DAMAGE_ARROW, SOUND_ARROW_HIT},
    herds::Species,
    math::{Turn, floor, root},
    mobs::{Mob, NEUTRAL},
    sight,
    terrain::MIN_Y,
    walking::Spot,
};

/// When there are more, the oldest ones disappear.
pub const MAX_ARROWS: usize = 12;

#[derive(Clone, Copy, Debug)]
pub struct Arrow {
    /// The number of the entity.
    pub id: u16,
    /// The number of whoever shot it.
    pub by: u16,
    pub spot: Spot,
    /// Blocks per tick.
    pub speed: [f32; 3],
    pub yaw: Turn,
    pub pitch: Turn,
    /// How much it hurts for each block per tick.
    harm: f32,
    /// Ticks since it was shot or got stuck.
    age: u16,
    pub stuck: bool,
    /// Counts up when something happens to it that clients can't foresee.
    pub revision: u8,
}

pub struct Arrows([Option<Arrow>; MAX_ARROWS]);

impl Arrows {
    pub const fn new() -> Self {
        Self([None; _])
    }

    pub fn list(&self) -> &[Option<Arrow>; MAX_ARROWS] {
        &self.0
    }

    fn add(&mut self, arrow: Arrow) {
        let value = |arrow: &Option<Arrow>| match arrow {
            None => 0,
            Some(arrow) if arrow.stuck => 1 + u32::from(u16::MAX - arrow.age),
            Some(arrow) => 1 << 16 | u32::from(u16::MAX - arrow.age),
        };
        if let Some(place) = self.0.iter_mut().min_by_key(|arrow| value(arrow)) {
            *place = Some(arrow);
        }
    }
}

impl Default for Arrows {
    fn default() -> Self {
        Self::new()
    }
}

/// Which way an arrow points that goes this fast.
fn directions([x, y, z]: [f32; 3]) -> (Turn, Turn) {
    // Unlike everything else, they turn to the left.
    let pitch = Turn::along(-y, root(x * x + z * z));
    (Turn::along(-x, z), pitch)
}

impl<F: Flash> Game<'_, F> {
    /// Lets someone shoot an arrow.
    pub(crate) fn shoot(&mut self, by: u16, spot: Spot, speed: [f32; 3], harm: f32) {
        let (yaw, pitch) = directions(speed);
        let id = self.new_id() as u16;
        self.arrows.add(Arrow {
            id,
            by,
            spot,
            speed,
            yaw,
            pitch,
            harm,
            age: 0,
            stuck: false,
            revision: 0,
        });
    }

    /// Lets one tick pass for all arrows.
    #[inline(never)]
    pub(crate) fn fly_arrows(&mut self) -> Result<(), Failed> {
        let mut result = Ok(());
        for place in 0..MAX_ARROWS {
            let Some(mut arrow) = self.arrows.0[place] else {
                continue;
            };
            let stays = self.fly(&mut arrow);
            self.arrows.0[place] = stays.unwrap_or(true).then_some(arrow);
            result = result.and(stays.map(|_| ()));
        }
        result
    }

    /// Returns whether the arrow is still there afterwards.
    fn fly(&mut self, arrow: &mut Arrow) -> Result<bool, Failed> {
        const LIFETIME: u16 = 1200;
        const DRAG: f32 = 0.99;
        const WATER_DRAG: f32 = 0.6;
        const GRAVITY: f32 = 0.05;
        const CHECKED: u16 = 10;
        /// How far it stays outside of a block.
        const OUT: f32 = 0.05;
        arrow.age += 1;
        if arrow.stuck {
            if arrow.age.is_multiple_of(CHECKED) && !self.is_held(&arrow.spot) {
                arrow.stuck = false;
                arrow.revision = arrow.revision.wrapping_add(1);
            }
            return Ok(arrow.age < LIFETIME);
        }
        let way = arrow.speed;
        let block = sight::first_block(&mut self.world, &arrow.spot, way);
        let free = block.map_or(1.0, |(free, _)| free);
        if let Some(target) = self.first_in_way(arrow, free) {
            return self.pierce(arrow, target);
        }
        if block.is_some() {
            for (i, way) in way.into_iter().enumerate() {
                let out = if way == 0.0 { 0.0 } else { OUT.copysign(way) };
                arrow.spot.part[i] += way * free - out;
            }
            arrow.spot.settle();
            arrow.speed = [0.0; 3];
            (arrow.stuck, arrow.age) = (true, 0);
            arrow.revision = arrow.revision.wrapping_add(1);
            self.hear_arrow(arrow);
            return Ok(true);
        }
        for (part, way) in arrow.spot.part.iter_mut().zip(way) {
            *part += way;
        }
        arrow.spot.settle();
        let is_wet = self.world.footing(arrow.spot.cell).is_wet();
        let drag = if is_wet { WATER_DRAG } else { DRAG };
        arrow.speed = way.map(|speed| speed * drag);
        arrow.speed[1] -= GRAVITY;
        Ok(arrow.spot.cell.y > MIN_Y - 64)
    }

    /// Whether something is still around an arrow that is stuck.
    fn is_held(&mut self, spot: &Spot) -> bool {
        const CLOSE: f32 = 0.06;
        let part = spot.part;
        let mut corners = (0..8).map(|i| {
            let side = |axis: usize| if i >> axis & 1 == 0 { -CLOSE } else { CLOSE };
            [0, 1, 2].map(|axis| part[axis] + side(axis))
        });
        corners.any(|corner| {
            let [x, y, z] = corner.map(floor);
            let at = Pos {
                x: spot.cell.x + x,
                y: spot.cell.y + y,
                z: spot.cell.z + z,
            };
            let height = f32::from(self.world.footing(at).height()) / 16.0;
            height > corner[1] - y as f32
        })
    }

    fn hear_arrow(&mut self, arrow: &Arrow) {
        let pitch = 1.2 / (0.9 + self.random.below(200) as f32 / 1000.0);
        let at = arrow.spot.exact();
        self.play(SOUND_ARROW_HIT, NEUTRAL, at, 1.0, pitch);
    }

    /// The first one that an arrow hits on some part of its way.
    fn first_in_way(&self, arrow: &Arrow, free: f32) -> Option<Target> {
        const NEAR: u32 = 5;
        // At first, it needs a good aim.
        let margin = (f32::from(arrow.age) - 2.0).max(0.0) / 20.0;
        let margin = margin.min(0.3);
        let way = arrow.speed.map(|speed| speed * free);
        let from = &arrow.spot;
        let hits = Target::all().filter_map(|target| {
            let (spot, size) = self.place_of(target)?;
            // Most are far away, and whole numbers are faster.
            if spot.cell.x.abs_diff(from.cell.x) > NEAR || spot.cell.z.abs_diff(from.cell.z) > NEAR
            {
                return None;
            }
            let share = sight::enters(way, from.to(&spot), size, margin)?;
            (self.id_of(target) != Some(arrow.by.into())).then_some((share, target))
        });
        let first = hits.min_by(|a, b| a.0.total_cmp(&b.0));
        first.map(|(_, target)| target)
    }

    /// Lets an arrow hit someone. Returns whether it is still there.
    fn pierce(&mut self, arrow: &mut Arrow, target: Target) -> Result<bool, Failed> {
        /// How fast it is after it could not hurt anyone.
        const BOUNCE: f32 = -0.1;
        let speed = root(arrow.speed.iter().map(|c| c * c).sum());
        let amount = speed * arrow.harm;
        let whole = amount as i32 as f32;
        let amount = if whole < amount { whole + 1.0 } else { whole };
        let foe = Foe {
            id: arrow.by.into(),
            who: Who::Monster(Species::Skeleton),
            at: arrow.spot,
            disarms: false,
        };
        let felt = match target {
            Target::Player(slot) => self.hurt(slot, Cause::Arrow, amount, Some(&foe)),
            Target::Mob(i) => {
                let act = |game: &mut Self, mob: &mut Mob| {
                    game.wound(mob, amount, DAMAGE_ARROW, Some(&foe))
                };
                self.with_mob(i, act).unwrap_or(Ok(false))?
            }
        };
        if felt {
            self.hear_arrow(arrow);
            return Ok(false);
        }
        arrow.speed = arrow.speed.map(|speed| speed * BOUNCE);
        arrow.revision = arrow.revision.wrapping_add(1);
        Ok(true)
    }
}

//! Arrows, snowballs, eggs and ender pearls: how they fly, what they hit, and what happens then.
//! TNT that burns is with them, see [`tnt`](crate::tnt), and the bobbers of those who
//! [fish](crate::fishing).

use crate::{
    blocks::{Blocks, Pos, is_fire},
    body::Cause,
    bytes::Put,
    edits::{Failed, Flash},
    fighting::{Foe, PLAYERS, Target, Who},
    game::{Game, MAX_PLAYERS, Mode, Player},
    generated::feats::ADVENTURE_SHOOT_ARROW,
    generated::ids::{
        effect::{GLOWING, SLOWNESS, WEAKNESS},
        item::{ARROW, SPECTRAL_ARROW, TIPPED_ARROW},
        packet::play::clientbound,
        registry::{
            DAMAGE_ARROW, DAMAGE_THROWN, SOUND_ARROW_HIT, SOUND_CROSSBOW_HIT,
            SOUND_PLAYER_TELEPORT, SOUND_TRIDENT_HIT_GROUND,
        },
    },
    herds::{Climate, Species},
    inventory::Stack,
    mark::Mark,
    math::{Turn, floor, root},
    mobs::{MAX_MOBS, Mob, NEUTRAL},
    potions::Potion,
    sight,
    terrain::MIN_Y,
    tnt::is_tnt,
    tridents,
    walking::{Matter, Spot},
};

/// When there are more, the oldest ones disappear.
pub const MAX_SHOTS: usize = 16 + MAX_PLAYERS;
/// More TNT doesn't start to burn until some of it has exploded.
const MAX_TNT: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Arrow,
    Snowball,
    /// The chickens in it look like those of this climate.
    Egg(Climate),
    Pearl,
    /// A bottle full of experience.
    Bottle,
    /// A splash potion, with the number of what is in it plus one, or 0.
    Potion(u8),
    /// The same with a potion that leaves a cloud.
    Lingering(u8),
    /// Such a cloud, see [`clouds`](crate::clouds).
    Cloud {
        /// The number of the potion plus one.
        potion: u8,
        /// How often someone has felt it.
        used: u8,
    },
    /// TNT that explodes after this many ticks.
    Tnt(u8),
    Bobber {
        /// The number of the entity that hangs on it, or 0.
        holds: u16,
        /// Whether a fish does.
        bites: bool,
    },
    /// See [`tridents`](crate::tridents).
    Trident {
        /// What is special about it, as in a [`Stack`].
        extra: u16,
        /// How much it is worn out.
        worn: u16,
        /// The level of this enchantment.
        loyalty: u8,
        /// Whether it is on its way back.
        returns: bool,
    },
}

impl Kind {
    pub(crate) const BOBBER: Self = Self::Bobber {
        holds: 0,
        bites: false,
    };
}

/// Who can pick up an arrow that is stuck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Nobody,
    Creative,
    Everyone,
}

/// What an arrow does besides hurting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    Plain,
    /// Players get this effect from the arrows of some monsters.
    Effect(u8),
    /// The number of a potion plus one, or 0.
    Potion(u8),
    /// It lets everyone see whoever it hits.
    Spectral,
}

impl Tip {
    pub(crate) fn of(arrow: Stack) -> Self {
        match arrow.item {
            TIPPED_ARROW => Self::Potion(arrow.damage as u8),
            SPECTRAL_ARROW => Self::Spectral,
            _ => Self::Plain,
        }
    }

    /// What a crossbow remembers of an arrow in it. This is never 0.
    pub(crate) fn load(self) -> u8 {
        match self {
            Self::Plain | Self::Effect(_) => 1,
            Self::Spectral => 2,
            Self::Potion(number) => 3 + number,
        }
    }

    /// The opposite.
    pub(crate) fn loaded(number: u8) -> Self {
        match number {
            0 | 1 => Self::Plain,
            2 => Self::Spectral,
            _ => Self::Potion(number - 3),
        }
    }

    /// The arrow as an item.
    pub(crate) fn item(self) -> Stack {
        match self {
            Self::Potion(number) => Stack {
                damage: number.into(),
                ..Stack::one(TIPPED_ARROW)
            },
            Self::Spectral => Stack::one(SPECTRAL_ARROW),
            Self::Plain | Self::Effect(_) => Stack::one(ARROW),
        }
    }
}

pub fn is_arrow(item: u16) -> bool {
    matches!(item, ARROW | TIPPED_ARROW | SPECTRAL_ARROW)
}

#[derive(Clone, Copy, Debug)]
pub struct Shot {
    _mark: Mark,
    pub kind: Kind,
    /// The number of the entity.
    pub id: u16,
    /// The number of whoever shot it.
    pub by: u16,
    pub spot: Spot,
    /// Blocks per tick.
    pub speed: [f32; 3],
    pub yaw: Turn,
    pub pitch: Turn,
    /// How much it hurts for each block per tick. A trident hurts this much at any speed, and only
    /// once: then this is 0.
    pub(crate) harm: f32,
    /// Whether it hurts more, and leaves a trail of stars.
    pub critical: bool,
    pub(crate) keep: Keep,
    pub tip: Tip,
    /// For how many ticks an arrow still burns.
    pub fire: u8,
    /// How much further it throws whoever it hits.
    pub(crate) punch: u8,
    /// Whether it comes from a crossbow.
    pub(crate) is_bolt: bool,
    /// If it goes through those it hits, 2 more than how many there can be until the last one.
    pub(crate) passes: u8,
    /// Whether it is far enough away from whoever shot it to hit them too.
    pub(crate) has_left: bool,
    /// Ticks since it was shot or got stuck.
    pub(crate) age: u16,
    pub stuck: bool,
    /// Counts up when something happens to it that clients can't foresee.
    pub revision: u8,
}

impl Shot {
    /// Whether it stays where it hits something.
    pub(crate) fn is_arrow(&self) -> bool {
        matches!(self.kind, Kind::Arrow | Kind::Trident { .. })
    }

    pub fn new(kind: Kind, by: u16, spot: Spot, speed: [f32; 3]) -> Self {
        let (yaw, pitch) = directions(speed);
        let harm = match kind {
            Kind::Trident { .. } => tridents::HARM,
            _ => 2.0,
        };
        Self {
            _mark: Mark::Used,
            kind,
            id: 0,
            by,
            spot,
            speed,
            yaw,
            pitch,
            harm,
            critical: false,
            keep: Keep::Nobody,
            tip: Tip::Plain,
            fire: 0,
            punch: 0,
            is_bolt: false,
            passes: 0,
            has_left: false,
            age: 0,
            stuck: false,
            revision: 0,
        }
    }

    /// The potion on a tipped arrow.
    pub(crate) fn potion(&self) -> Option<&'static Potion> {
        match self.tip {
            Tip::Potion(_) => self.tip.item().potion(),
            _ => None,
        }
    }

    /// Whether a player who stands somewhere can pick it up.
    fn is_in_reach(&self, player: &Spot) -> bool {
        /// It shakes for a moment when it hits something.
        const SHAKES: u16 = 7;
        const HALF: f32 = 0.25;
        let [x, y, z] = player.to(&self.spot);
        (self.stuck && self.age >= SHAKES || self.returns())
            && x.abs().max(z.abs()) < 1.3 + HALF
            && (-0.5 - 2.0 * HALF..1.8 + 0.5).contains(&y)
    }
}

pub struct Shots {
    list: [Option<Shot>; MAX_SHOTS],
    /// When each player and mob last felt a cloud: the lower half of the tick, with the highest bit
    /// turned over. So 0 is long ago for the first half an hour.
    pub(crate) felt: [u16; MAX_PLAYERS + MAX_MOBS],
}

impl Shots {
    pub const fn new() -> Self {
        Self {
            list: [None; _],
            felt: [0; _],
        }
    }

    pub fn list(&self) -> &[Option<Shot>; MAX_SHOTS] {
        &self.list
    }

    /// How much TNT burns.
    fn tnt(&self) -> usize {
        let shots = self.list.iter().flatten();
        let tnt = shots.filter(|shot| matches!(shot.kind, Kind::Tnt(_)));
        tnt.count()
    }

    pub(crate) fn has_tnt(&self) -> bool {
        self.tnt() > 0
    }

    pub(crate) fn has_space_for_tnt(&self) -> bool {
        self.tnt() < MAX_TNT
    }

    /// Makes one faster.
    pub(crate) fn push(&mut self, place: usize, by: [f32; 3]) {
        if let Some(shot) = &mut self.list[place] {
            for (speed, by) in shot.speed.iter_mut().zip(by) {
                *speed += by;
            }
            shot.revision = shot.revision.wrapping_add(1);
        }
    }

    /// Takes one away, by the number of the entity.
    pub(crate) fn take(&mut self, id: u16) -> Option<Shot> {
        let is_it = |shot: &&mut Option<Shot>| shot.is_some_and(|shot| shot.id == id);
        self.list.iter_mut().find(is_it)?.take()
    }

    fn add(&mut self, shot: Shot) {
        const { assert!(MAX_TNT + MAX_PLAYERS < MAX_SHOTS) };
        let value = |shot: &Option<Shot>| match shot {
            None => 0,
            Some(shot) if matches!(shot.kind, Kind::Tnt(_) | Kind::Bobber { .. }) => u32::MAX,
            // Someone wants to have it back.
            Some(shot)
                if matches!(shot.kind, Kind::Trident { .. }) && shot.keep == Keep::Everyone =>
            {
                u32::MAX - 1
            }
            Some(shot) if shot.stuck => 1 + u32::from(u16::MAX - shot.age),
            Some(shot) => 1 << 16 | u32::from(u16::MAX - shot.age),
        };
        if let Some(place) = self.list.iter_mut().min_by_key(|shot| value(shot)) {
            *place = Some(shot);
        }
    }
}

impl Default for Shots {
    fn default() -> Self {
        Self::new()
    }
}

/// Which way a shot points that goes this fast.
pub(crate) fn directions([x, y, z]: [f32; 3]) -> (Turn, Turn) {
    // Unlike everything else, they turn to the left.
    let pitch = Turn::along(-y, root(x * x + z * z));
    (Turn::along(-x, z), pitch)
}

/// What something hits that is thrown.
#[derive(Clone, Copy, Debug)]
enum Hit {
    Target(Target),
    Block(Pos),
}

/// What becomes of an arrow or a trident that may hit someone on its way.
enum Flight {
    Free,
    Gone,
    /// It bounced off after some part of its way.
    Bounced(f32),
}

/// The direction in which the side of a block looks that something has just reached.
pub(crate) fn side_hit(end: &Spot, speed: [f32; 3], block: Pos, height: f32) -> [f32; 3] {
    let corner = Spot {
        cell: block,
        part: [0.0; 3],
    };
    let inside = corner.to(end);
    let far = |axis: usize| {
        let side = match (speed[axis] > 0.0, axis) {
            (true, _) => 0.0,
            (false, 1) => height,
            (false, _) => 1.0,
        };
        (inside[axis] - side).abs()
    };
    let axes = (0..3).filter(|&axis| speed[axis] != 0.0);
    let mut way = [0.0; 3];
    if let Some(axis) = axes.min_by(|&a, &b| far(a).total_cmp(&far(b))) {
        way[axis] = -1f32.copysign(speed[axis]);
    }
    way
}

impl<F: Flash> Game<'_, F> {
    /// Lets something fly. Returns the number of the entity.
    pub fn shoot(&mut self, shot: Shot) -> u16 {
        let id = self.new_id() as u16;
        self.shots.add(Shot { id, ..shot });
        id
    }

    /// Lets a player pick up the arrows around them.
    pub(crate) fn collect_arrows(&mut self, slot: usize) {
        let all = self.players.each_ref();
        let all = all.map(|player| player.as_ref().map(|player| player.id));
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let spot = Spot::new(player.at);
        for place in &mut self.shots.list {
            let Some(shot) = place.filter(|shot| shot.is_in_reach(&spot)) else {
                continue;
            };
            // Nobody else can take a trident while its owner is around.
            let by = Some(i32::from(shot.by));
            let is_trident = matches!(shot.kind, Kind::Trident { .. });
            if is_trident && by != Some(player.id) && all.contains(&by) {
                continue;
            }
            let is_taken = match shot.keep {
                Keep::Nobody => false,
                Keep::Creative if player.mode == Mode::Creative => true,
                Keep::Creative if !shot.returns() => false,
                _ => player.inventory.add(&mut shot.item()),
            };
            if is_taken {
                *place = None;
                self.news.publish(None, |p| {
                    p.varint(clientbound::TAKE_ITEM_ENTITY);
                    p.varint(shot.id.into());
                    p.varint(player.id);
                    p.varint(1);
                });
            }
        }
    }

    /// Lets one tick pass for all shots.
    #[inline(never)]
    pub(crate) fn fly_shots(&mut self) -> Result<(), Failed> {
        let mut result = Ok(());
        for place in 0..MAX_SHOTS {
            let Some(mut shot) = self.shots.list[place] else {
                continue;
            };
            let stays = self.fly(&mut shot);
            // TNT that it lit may have taken its place.
            let now = &mut self.shots.list[place];
            if now.is_some_and(|now| now.id == shot.id) {
                *now = stays.unwrap_or(true).then_some(shot);
            }
            result = result.and(stays.map(|_| ()));
        }
        result
    }

    /// Returns whether it is still there afterwards.
    fn fly(&mut self, shot: &mut Shot) -> Result<bool, Failed> {
        const LIFETIME: u16 = 1200;
        const DRAG: f32 = 0.99;
        const WATER_DRAG: f32 = 0.6;
        const GRAVITY: f32 = 0.05;
        const THROWN_WATER_DRAG: f32 = 0.8;
        const THROWN_GRAVITY: f32 = 0.03;
        const BOTTLE_GRAVITY: f32 = 0.07;
        const POTION_GRAVITY: f32 = 0.05;
        const CHECKED: u16 = 10;
        /// After this time, there is no potion left on an arrow.
        const FADES: u16 = 600;
        /// How far it stays outside of a block.
        const OUT: f32 = 0.05;
        shot.age = shot.age.wrapping_add(1);
        match shot.kind {
            Kind::Tnt(fuse) => return self.burn_tnt(shot, fuse),
            Kind::Bobber { .. } => return self.float(shot),
            Kind::Cloud { potion, used } => return self.hang(shot, potion, used),
            _ => {}
        }
        if shot.fire > 0 {
            self.smoulder(shot)?;
        }
        if let Some(stays) = self.come_back(shot) {
            return Ok(stays);
        }
        if shot.stuck {
            if shot.age == FADES && matches!(shot.tip, Tip::Potion(_)) {
                const FADED: u8 = 0;
                shot.tip = Tip::Plain;
                self.tell(shot.id, FADED);
            }
            if shot.age.is_multiple_of(CHECKED) && !self.is_held(&shot.spot) {
                shot.stuck = false;
                shot.revision = shot.revision.wrapping_add(1);
            }
            return Ok(shot.age < LIFETIME || shot.is_loyal());
        }
        shot.has_left = shot.has_left || self.has_left(shot);
        let is_trident = matches!(shot.kind, Kind::Trident { .. });
        let is_thrown = shot.kind != Kind::Arrow && !is_trident;
        if is_thrown {
            shot.speed[1] -= match shot.kind {
                Kind::Bottle => BOTTLE_GRAVITY,
                Kind::Potion(_) | Kind::Lingering(_) => POTION_GRAVITY,
                _ => THROWN_GRAVITY,
            };
            let is_wet = self.world.footing(shot.spot.cell).is_wet();
            let drag = if is_wet { THROWN_WATER_DRAG } else { DRAG };
            shot.speed = shot.speed.map(|speed| speed * drag);
        }
        let way = shot.speed;
        let block = sight::first_block(&mut self.world, &shot.spot, way);
        let free = block.map_or(1.0, |(free, _)| free);
        if shot.kind == Kind::Arrow {
            self.pass_fire(shot, free);
        }
        let mut flight = Flight::Free;
        if is_thrown {
            if let Some((_, target)) = self.first_in_way(shot, free, &[]) {
                self.splash(shot, free, Hit::Target(target))?;
                return Ok(false);
            }
        } else if shot.harm > 0.0 {
            flight = self.meet(shot, free)?;
        }
        if let Flight::Gone = flight {
            return Ok(false);
        }
        if let Flight::Bounced(share) = flight {
            // It bounces off, and falls down from there.
            const INTO: f32 = 0.001;
            const BOUNCE: f32 = -0.1;
            const ASIDE: f32 = -0.01;
            let bounce = match is_trident {
                true => [ASIDE, BOUNCE, ASIDE],
                false => [BOUNCE; 3],
            };
            for (part, way) in shot.spot.part.iter_mut().zip(way) {
                *part += way * free * share + INTO.copysign(way);
            }
            shot.spot.settle();
            shot.speed = [0, 1, 2].map(|i| way[i] * bounce[i]);
            shot.speed[1] -= GRAVITY;
            shot.revision = shot.revision.wrapping_add(1);
            return Ok(true);
        }
        if let Some((free, at)) = block {
            let state = self.world.block(at);
            self.note_hit(shot, way.map(|c| c * free), state);
            self.shatter(shot, at)?;
            self.set_off(shot, at, way.map(|c| c * free));
        }
        if self.shoot_down(shot, block)? && !is_trident {
            return Ok(false);
        }
        if let (true, Some((_, at))) = (is_thrown, block) {
            return self.splash(shot, free, Hit::Block(at)).map(|_| false);
        }
        if let Some((_, hit)) = block {
            for (i, way) in way.into_iter().enumerate() {
                let out = if way == 0.0 { 0.0 } else { OUT.copysign(way) };
                shot.spot.part[i] += way * free - out;
            }
            shot.spot.settle();
            shot.speed = [0.0; 3];
            (shot.stuck, shot.age, shot.critical) = (true, 0, false);
            shot.passes = 0;
            shot.revision = shot.revision.wrapping_add(1);
            self.hear_shot(shot);
            self.press_with(shot);
            if shot.fire > 0 {
                self.light_with(shot, hit)?;
            }
            return Ok(true);
        }
        for (part, way) in shot.spot.part.iter_mut().zip(way) {
            *part += way;
        }
        shot.spot.settle();
        if !is_thrown {
            let is_wet = self.world.footing(shot.spot.cell).is_wet();
            let drag = match is_wet && !is_trident {
                true => WATER_DRAG,
                false => DRAG,
            };
            shot.speed = way.map(|speed| speed * drag);
            shot.speed[1] -= GRAVITY;
        }
        Ok(shot.spot.cell.y > MIN_Y - 64)
    }

    /// Lets an arrow or a trident hit those who are in its way.
    fn meet(&mut self, shot: &mut Shot, free: f32) -> Result<Flight, Failed> {
        /// So many at most can it go through in one tick.
        const CROWD: usize = 6;
        const LAST: u8 = 1;
        let mut hit = [None; CROWD];
        for i in 0..CROWD {
            let Some((share, target)) = self.first_in_way(shot, free, &hit) else {
                break;
            };
            if let Kind::Trident { .. } = shot.kind {
                self.impale(shot, target)?;
                return Ok(Flight::Bounced(share));
            }
            if shot.passes == LAST {
                return Ok(Flight::Gone);
            }
            if !self.pierce(shot, target)? {
                return Ok(Flight::Bounced(share));
            }
            if shot.passes == 0 {
                return Ok(Flight::Gone);
            }
            shot.passes -= 1;
            hit[i] = Some(target);
        }
        Ok(Flight::Free)
    }

    /// Whether something that flies may break what it hits, such as pots and frames. What monsters
    /// shoot only does that if they may change the world at all.
    pub(crate) fn may_break(&self, shot: &Shot) -> bool {
        let is_hard = matches!(
            shot.kind,
            Kind::Arrow | Kind::Trident { .. } | Kind::Snowball | Kind::Egg(_)
        );
        let mut players = self.players.iter().flatten();
        is_hard && (self.clock.mob_griefing || players.any(|player| player.id == shot.by.into()))
    }

    /// Whether something is still around a shot that is stuck.
    pub(crate) fn is_held(&mut self, spot: &Spot) -> bool {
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

    fn hear_shot(&mut self, shot: &Shot) {
        let pitch = 1.2 / (0.9 + self.random.up_to(0.2));
        let at = shot.spot.exact();
        let sound = match shot.kind {
            Kind::Trident { .. } => SOUND_TRIDENT_HIT_GROUND,
            _ if shot.is_bolt => SOUND_CROSSBOW_HIT,
            _ => SOUND_ARROW_HIT,
        };
        self.play(sound, NEUTRAL, at, 1.0, pitch);
    }

    /// Whether something is so far away from whoever shot it that it can hit them too.
    pub(crate) fn has_left(&self, shot: &Shot) -> bool {
        const CLOSE: f32 = 1.25;
        let is_owner = |target: &Target| self.id_of(*target) == Some(shot.by.into());
        let owner = Target::all().find(is_owner);
        let place = owner.and_then(|owner| self.place_of(owner));
        place.is_none_or(|(spot, size)| {
            sight::enters(shot.speed, shot.spot.to(&spot), size, CLOSE).is_none()
        })
    }

    /// The first one that something hits on some part of its way, and after how much of that
    /// part. It has to come from outside: what bounced off someone doesn't hit them again. Those in
    /// `hit` don't count.
    pub(crate) fn first_in_way(
        &self,
        shot: &Shot,
        free: f32,
        hit: &[Option<Target>],
    ) -> Option<(f32, Target)> {
        const NEAR: u32 = 5;
        // At first, it needs a good aim.
        let margin = (f32::from(shot.age) - 2.0).max(0.0) / 20.0;
        let margin = margin.min(0.3);
        let way = shot.speed.map(|speed| speed * free);
        let from = &shot.spot;
        let mut players = self.players.iter().flatten();
        let by = players.find(|player| player.id == shot.by.into());
        let horse = by.and_then(|player| Some(i32::from(player.seat?.id)));
        let others = Target::all().filter(|target| !hit.contains(&Some(*target)));
        let hits = others.filter_map(|target| {
            let (spot, size) = self.place_of(target)?;
            // Most are far away, and whole numbers are faster.
            if spot.cell.x.abs_diff(from.cell.x) > NEAR || spot.cell.z.abs_diff(from.cell.z) > NEAR
            {
                return None;
            }
            let share = sight::enters(way, from.to(&spot), size, margin)?;
            let id = self.id_of(target);
            let is_own = !shot.has_left && (id == Some(shot.by.into()) || id == horse);
            (!is_own && share > 0.0).then_some((share, target))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// How long the effects of monsters' arrows last, in ticks.
    const LASTS: u16 = 600;
    /// The same for being seen by everyone.
    const GLOWS: u16 = 200;
    /// The effects of a potion on an arrow last for a part of the time.
    const PART: u16 = 8;

    /// Lets an arrow hit someone. Returns whether they felt it.
    fn pierce(&mut self, shot: &mut Shot, target: Target) -> Result<bool, Failed> {
        /// Those who are hit by a burning arrow burn for this many ticks.
        const BURNS: u16 = 100;
        let speed = root(shot.speed.iter().map(|c| c * c).sum());
        let amount = speed * shot.harm;
        let whole = amount as i32 as f32;
        let mut amount = if whole < amount { whole + 1.0 } else { whole };
        if shot.critical {
            amount += self.random.below(amount as u32 / 2 + 2) as f32;
        }
        let foe = self.foe_behind(shot);
        let felt = match target {
            Target::Player(slot) => self.hurt(slot, Cause::Arrow, amount, Some(&foe)),
            Target::Mob(i) => {
                let act = |game: &mut Self, mob: &mut Mob| {
                    let felt = game.wound(mob, amount, DAMAGE_ARROW, Some(&foe))?;
                    if felt && mob.dying == 0 {
                        if shot.fire > 0 {
                            mob.set_fire(BURNS);
                        }
                        match shot.tip {
                            Tip::Effect(kind) => mob.feel(kind, 1, Self::LASTS),
                            Tip::Spectral => mob.feel(GLOWING, 1, Self::GLOWS),
                            _ => {}
                        }
                        for given in shot.potion().map_or(&[][..], |potion| potion.effects) {
                            let ticks = (given.ticks / Self::PART).max(1);
                            game.mob_feels(mob, shot, given, 1.0, ticks);
                        }
                    }
                    Ok(felt)
                };
                self.with_mob(i, act).unwrap_or(Ok(false))?
            }
        };
        if felt {
            if shot.punch > 0 {
                self.punch(target, shot);
            }
            if let Target::Player(slot) = target {
                self.feel_arrow(slot, shot);
                if let Some(player) = self.players[slot].as_mut().filter(|_| shot.fire > 0) {
                    player.body.ignite(BURNS);
                }
            }
            self.hear_shot(shot);
            let own = self.players.iter_mut().flatten();
            let mut own = own.filter(|player| player.id == i32::from(shot.by));
            if let Some(player) = own.next() {
                player.achieve(ADVENTURE_SHOOT_ARROW);
                player.stance.has_hit |= matches!(target, Target::Player(_));
            }
        }
        Ok(felt)
    }

    /// Throws someone further in the direction of an arrow.
    #[inline(never)]
    fn punch(&mut self, target: Target, shot: &Shot) {
        const UP: f32 = 0.1;
        let [x, _, z] = shot.speed;
        let strength = 0.6 * f32::from(shot.punch);
        let share = strength / root(x * x + z * z).max(1e-5);
        self.shove(target, [x * share, UP, z * share]);
    }

    /// Makes someone faster. Steady players don't move as far aside.
    pub(crate) fn shove(&mut self, target: Target, push: [f32; 3]) {
        match target {
            Target::Player(slot) => {
                let ticks = self.ticks;
                if let Some(player) = &mut self.players[slot] {
                    let share = player.shaken(1.0);
                    let impact = player.drift_or_impact(ticks);
                    let more = [push[0] * share, push[1], push[2] * share];
                    (impact.speed.iter_mut().zip(more)).for_each(|(speed, more)| *speed += more);
                }
            }
            Target::Mob(i) => {
                self.with_mob(i, |_, mob| {
                    (mob.motion.speed.iter_mut().zip(push))
                        .for_each(|(speed, more)| *speed += more);
                    mob.motion.on_ground = false;
                });
            }
        }
    }

    /// Everything that an arrow does to a player besides hurting.
    fn feel_arrow(&mut self, slot: usize, shot: &Shot) {
        match shot.tip {
            Tip::Plain => {}
            Tip::Effect(kind) => self.give_effect(slot, kind, 1, Self::LASTS),
            Tip::Spectral => self.give_effect(slot, GLOWING, 1, Self::GLOWS),
            Tip::Potion(_) => {
                if let Some(potion) = shot.potion() {
                    self.feel_part(slot, potion, 1.0, Self::PART, None);
                }
            }
        }
    }

    /// Lets an arrow catch fire on the part of its way that is free, or go out in water.
    #[inline(never)]
    fn pass_fire(&mut self, shot: &mut Shot, free: f32) {
        const LASTS: u8 = 160;
        let long = root(shot.speed.iter().map(|c| c * c).sum()) * free;
        let steps = (long * 2.0) as u8 + 1;
        let before = shot.fire > 0;
        let mut last = None;
        for i in 0..=steps {
            let mut spot = shot.spot;
            for (part, way) in spot.part.iter_mut().zip(shot.speed) {
                *part += way * free * f32::from(i) / f32::from(steps);
            }
            spot.settle();
            if last.replace(spot.cell) == Some(spot.cell) {
                continue;
            }
            match self.world.footing(spot.cell).matter() {
                Matter::Water => shot.fire = 0,
                Matter::Lava => shot.fire = LASTS,
                Matter::Harmful if is_fire(self.world.block(spot.cell)) => shot.fire = LASTS,
                _ => {}
            }
        }
        if (shot.fire > 0) != before {
            shot.revision = shot.revision.wrapping_add(1);
        }
    }

    /// Lets a burning arrow go out after some time, or in the rain.
    #[inline(never)]
    fn smoulder(&mut self, shot: &mut Shot) -> Result<(), Failed> {
        const CHECKED: u8 = 4;
        shot.fire -= 1;
        if shot.fire.is_multiple_of(CHECKED) && self.rains_on(shot.spot.cell)? {
            shot.fire = 0;
        }
        if shot.fire == 0 {
            shot.revision = shot.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Lets a burning arrow light the block that it hit.
    #[inline(never)]
    fn light_with(&mut self, shot: &Shot, hit: Pos) -> Result<(), Failed> {
        match is_tnt(self.world.block(hit)) {
            true => self.light_tnt(hit, shot.by).map(drop),
            false => self.light_up(hit).map(drop),
        }
    }

    /// Who is to blame for what a shot does.
    pub(crate) fn foe_behind(&self, shot: &Shot) -> Foe {
        let by = i32::from(shot.by);
        let mut players = self.players.iter().flatten();
        let who = match players.find(|player| player.id == by) {
            Some(player) => Who::Player(player.name),
            None if shot.keep == Keep::Nobody => match self.mobs.index(shot.by) {
                Some(i) => self.mobs.list()[i].as_ref().map_or(Who::Arrow, Who::of),
                None => Who::Monster(Self::archer(shot), 0),
            },
            None => Who::Arrow,
        };
        Foe {
            pierces: shot.passes > 0,
            ..Foe::new(by, who, shot.spot)
        }
    }

    /// What kind of monster has shot something, if that one is gone already.
    fn archer(shot: &Shot) -> Species {
        match shot.tip {
            _ if matches!(shot.kind, Kind::Potion(_)) => Species::Witch,
            _ if matches!(shot.kind, Kind::Trident { .. }) => Species::Drowned,
            _ if shot.kind == Kind::Snowball => Species::SnowGolem,
            Tip::Effect(SLOWNESS) => Species::Stray,
            Tip::Effect(WEAKNESS) => Species::Parched,
            _ => Species::Skeleton,
        }
    }

    /// Lets something hit the ground or someone that breaks then.
    #[inline(never)]
    fn splash(&mut self, shot: &Shot, free: f32, hit: Hit) -> Result<(), Failed> {
        /// Clients show its pieces.
        const BREAKS: u8 = 3;
        let mut result = Ok(());
        let mut end = shot.spot;
        for (part, way) in end.part.iter_mut().zip(shot.speed) {
            *part += way * free;
        }
        end.settle();
        if let Hit::Target(target) = hit {
            // It doesn't hurt anyone, but animals and monsters are thrown back.
            let foe = self.foe_behind(shot);
            if let Target::Mob(i) = target {
                let act = |game: &mut Self, mob: &mut Mob| {
                    game.wound(mob, 0.0, DAMAGE_THROWN, Some(&foe))
                };
                result = self.with_mob(i, act).unwrap_or(Ok(false)).map(|_| ());
            }
        }
        match shot.kind {
            Kind::Arrow
            | Kind::Tnt(_)
            | Kind::Bobber { .. }
            | Kind::Cloud { .. }
            | Kind::Trident { .. } => {}
            Kind::Pearl => self.follow(shot),
            Kind::Potion(number) | Kind::Lingering(number) => {
                if let (Kind::Lingering(_), Hit::Target(target)) = (shot.kind, hit) {
                    // The cloud is at their feet.
                    end = self.place_of(target).map_or(end, |(spot, _)| spot);
                }
                let beside = match hit {
                    Hit::Target(_) => None,
                    Hit::Block(at) => {
                        let height = f32::from(self.world.footing(at).height()) / 16.0;
                        let [x, y, z] = side_hit(&end, shot.speed, at, height).map(|c| c as i32);
                        let (x, y, z) = (at.x + x, at.y + y, at.z + z);
                        Some((Pos { x, y, z }, at))
                    }
                };
                result = result.and(self.burst(shot, &end, number, beside));
            }
            Kind::Snowball => self.tell(shot.id, BREAKS),
            Kind::Egg(climate) => {
                let count = match self.random.below(8) {
                    0 if self.random.below(32) == 0 => 4,
                    0 => 1,
                    _ => 0,
                };
                for _ in 0..count {
                    result = result.and(self.hatch_chick(climate, [end, shot.spot]));
                }
                self.tell(shot.id, BREAKS);
            }
            Kind::Bottle => {
                const SPLASH: i32 = 2002;
                const COLOUR: i32 = -13_083_194;
                const SPLASH_SOUND: i32 = 1053;
                self.event(None, SPLASH, shot.spot.cell, COLOUR);
                self.event(None, SPLASH_SOUND, shot.spot.cell, 0);
                let away = match hit {
                    Hit::Target(_) => shot.speed.map(|c| -c),
                    Hit::Block(at) => {
                        let height = f32::from(self.world.footing(at).height()) / 16.0;
                        side_hit(&end, shot.speed, at, height)
                    }
                };
                let points = 3 + self.random.below(5) + self.random.below(5);
                self.award_away(end.exact(), away, points);
            }
        }
        result
    }

    /// Takes whoever threw an ender pearl to where it was just before it hit something.
    fn follow(&mut self, shot: &Shot) {
        const HARM: f32 = 5.0;
        let by = i32::from(shot.by);
        let is_it = |player: &Option<Player>| {
            let player = player.as_ref();
            player.is_some_and(|p| p.id == by && p.death.is_none() && p.sleeping.is_none())
        };
        let Some(slot) = self.players.iter().position(is_it) else {
            return;
        };
        let at = shot.spot.exact();
        if let Some(player) = &mut self.players[slot] {
            player.put_at(at);
        }
        self.hurt(slot, Cause::Fall, HARM, None);
        self.play(SOUND_PLAYER_TELEPORT, PLAYERS, at, 1.0, 1.0);
    }
}

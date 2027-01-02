//! Health, hunger, and what hurts players in survival mode.

use crate::{
    blocks::{Block, Blocks, Pos, flags, is_wet},
    difficulty::Difficulty,
    generated::ids::{
        block::{
            BLACK_STAINED_GLASS, CACTUS, CAMPFIRE, CARVED_PUMPKIN, DIRT_PATH, FARMLAND, FIRE,
            GLASS, JACK_O_LANTERN, LAVA, MAGMA_BLOCK, MELON, PUMPKIN, SOUL_CAMPFIRE, SOUL_FIRE,
            TINTED_GLASS, WHITE_STAINED_GLASS,
        },
        registry::*,
    },
    items::Food,
};

pub const MAX_HEALTH: f32 = 20.0;
const MAX_FOOD: u8 = 20;
/// Enough air for 15 seconds, in ticks.
pub const MAX_AIR: i16 = 300;
/// How often the surroundings are checked, in ticks. Nobody can be hurt more often than this either.
pub(crate) const CHECK: u32 = 10;

/// What can hurt a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Anvil,
    Arrow,
    Burning,
    Cactus,
    Campfire,
    /// Too many in one place.
    Crowd,
    Drowning,
    Explosion,
    Fall,
    Fire,
    HotFloor,
    Hunger,
    Lava,
    Lightning,
    /// A blow at the end of a fall.
    Mace,
    Magic,
    Monster,
    /// The player wanted it.
    Own,
    /// Another player.
    Player,
    Spear,
    /// The potion of someone else.
    Spell,
    /// The armour of someone who was hit.
    Thorns,
    /// One that was thrown.
    Trident,
    Void,
    Wall,
    Wither,
}

impl Cause {
    /// The number of the kind of damage, which decides the sound.
    pub fn number(self) -> i32 {
        match self {
            Self::Anvil => DAMAGE_FALLING_ANVIL,
            Self::Arrow => DAMAGE_ARROW,
            Self::Burning => DAMAGE_ON_FIRE,
            Self::Cactus => DAMAGE_CACTUS,
            Self::Campfire => DAMAGE_CAMPFIRE,
            Self::Crowd => DAMAGE_CRAMMING,
            Self::Drowning => DAMAGE_DROWN,
            Self::Explosion => DAMAGE_PLAYER_EXPLOSION,
            Self::Fall => DAMAGE_FALL,
            Self::Fire => DAMAGE_IN_FIRE,
            Self::HotFloor => DAMAGE_HOT_FLOOR,
            Self::Hunger => DAMAGE_STARVE,
            Self::Lava => DAMAGE_LAVA,
            Self::Lightning => DAMAGE_LIGHTNING_BOLT,
            Self::Mace => DAMAGE_MACE_SMASH,
            Self::Magic => DAMAGE_MAGIC,
            Self::Monster => DAMAGE_MOB_ATTACK,
            Self::Own | Self::Void => DAMAGE_OUT_OF_WORLD,
            Self::Player => DAMAGE_PLAYER_ATTACK,
            Self::Spear => DAMAGE_SPEAR,
            Self::Spell => DAMAGE_INDIRECT_MAGIC,
            Self::Thorns => DAMAGE_THORNS,
            Self::Trident => DAMAGE_TRIDENT,
            Self::Wall => DAMAGE_IN_WALL,
            Self::Wither => DAMAGE_WITHER,
        }
    }

    /// The one with this number. Nothing else kills a pet.
    pub(crate) fn from_number(number: i32) -> Self {
        const ALL: [Cause; 22] = [
            Cause::Anvil,
            Cause::Arrow,
            Cause::Burning,
            Cause::Cactus,
            Cause::Campfire,
            Cause::Crowd,
            Cause::Drowning,
            Cause::Explosion,
            Cause::Fall,
            Cause::Fire,
            Cause::HotFloor,
            Cause::Lava,
            Cause::Lightning,
            Cause::Mace,
            Cause::Magic,
            Cause::Monster,
            Cause::Player,
            Cause::Spear,
            Cause::Spell,
            Cause::Trident,
            Cause::Wall,
            Cause::Wither,
        ];
        let found = ALL.into_iter().find(|cause| cause.number() == number);
        found.unwrap_or(Cause::Void)
    }

    /// What a block does to everyone who touches it: how much it hurts, and for how many ticks they
    /// burn afterwards.
    pub fn of_block(state: u16) -> Option<(Self, f32, u16)> {
        Some(match Block::of(state).default {
            LAVA => (Self::Lava, 4.0, 300),
            FIRE => (Self::Fire, 1.0, 160),
            SOUL_FIRE => (Self::Fire, 2.0, 160),
            CAMPFIRE => (Self::Campfire, 1.0, 0),
            SOUL_CAMPFIRE => (Self::Campfire, 2.0, 0),
            CACTUS => (Self::Cactus, 1.0, 0),
            _ => return None,
        })
    }

    /// The name of the client's text about a player who died of it.
    pub fn story(self) -> &'static str {
        match self {
            Self::Anvil => "anvil",
            Self::Arrow => "arrow",
            Self::Burning => "onFire",
            Self::Cactus => "cactus",
            Self::Campfire | Self::Fire => "inFire",
            Self::Crowd => "cramming",
            Self::Drowning => "drown",
            Self::Explosion => "explosion",
            Self::Fall => "fall",
            Self::HotFloor => "hotFloor",
            Self::Hunger => "starve",
            Self::Lava => "lava",
            Self::Lightning => "lightningBolt",
            Self::Mace => "mace_smash",
            Self::Magic => "magic",
            Self::Monster => "mob",
            Self::Own => "genericKill",
            Self::Player => "player",
            Self::Spear => "spear",
            Self::Spell => "indirectMagic",
            Self::Thorns => "thorns",
            Self::Trident => "trident",
            Self::Void => "outOfWorld",
            Self::Wall => "inWall",
            Self::Wither => "wither",
        }
    }

    /// Whether armour is no help against it.
    pub fn ignores_armour(self) -> bool {
        matches!(
            self,
            Self::Burning
                | Self::Crowd
                | Self::Drowning
                | Self::Fall
                | Self::Hunger
                | Self::Magic
                | Self::Own
                | Self::Spell
                | Self::Void
                | Self::Wall
                | Self::Wither
        )
    }

    pub fn is_fire(self) -> bool {
        matches!(
            self,
            Self::Burning | Self::Campfire | Self::Fire | Self::HotFloor | Self::Lava
        )
    }
}

/// What the keys say about how a player moves.
#[derive(Clone, Copy, Debug)]
pub struct Posture {
    pub sneaking: bool,
    pub sprinting: bool,
    pub sleeping: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub health: f32,
    pub food: u8,
    /// Is used up before the food.
    pub saturation: f32,
    /// How much was done since the last loss of saturation or food.
    exhaustion: f32,
    /// Ticks until the next change by healing or hunger.
    timer: u8,
    /// In ticks. Below zero, the player drowns.
    pub air: i16,
    /// Whether the eyes were in water when that was last checked.
    pub under_water: bool,
    /// Whether the player needs no air.
    pub breathes: bool,
    /// The levels of the enchantments Respiration and Fire Protection.
    pub(crate) lungs: u8,
    pub(crate) fireproof: u8,
    /// Golden hearts, in halves. They are lost before the others, and don't come back.
    pub gold: f32,
    /// How long the player still burns, in ticks.
    pub fire: u16,
    /// Where the current fall began, or the feet if there is none.
    pub peak: f64,
    /// Falls don't hurt more than from here, until the player is on the ground again.
    soft: Option<f64>,
    pub on_ground: bool,
    /// Ticks until everything can hurt the player again, and what they were hurt by last.
    pub guard: u8,
    pub last_harm: f32,
}

impl Body {
    pub fn new(y: f64) -> Self {
        Self {
            health: MAX_HEALTH,
            food: MAX_FOOD,
            saturation: 5.0,
            exhaustion: 0.0,
            timer: 0,
            air: MAX_AIR,
            under_water: false,
            breathes: false,
            lungs: 0,
            fireproof: 0,
            gold: 0.0,
            fire: 0,
            peak: y,
            soft: None,
            on_ground: true,
            guard: 0,
            last_harm: 0.0,
        }
    }

    pub fn is_dead(&self) -> bool {
        self.health <= 0.0
    }

    pub fn exhaust(&mut self, amount: f32) {
        self.exhaustion = (self.exhaustion + amount).min(40.0);
    }

    pub fn eat(&mut self, food: &Food) {
        self.fill_up(food.nutrition, food.saturation);
    }

    pub fn fill_up(&mut self, food: u8, saturation: f32) {
        self.food = self.food.saturating_add(food).min(MAX_FOOD);
        self.saturation = (self.saturation + saturation).min(self.food.into());
    }

    pub fn wants(&self, food: &Food) -> bool {
        food.always || self.food < MAX_FOOD
    }

    fn heal(&mut self, amount: f32) {
        self.health = (self.health + amount).min(MAX_HEALTH);
    }

    /// Lets one tick of hunger and healing pass. Returns what hurts, and how much.
    pub fn digest(&mut self, difficulty: Difficulty) -> Option<(Cause, f32)> {
        const ROUND: f32 = 4.0;
        if self.exhaustion > ROUND {
            self.exhaustion -= ROUND;
            if self.saturation > 0.0 {
                self.saturation = (self.saturation - 1.0).max(0.0);
            } else {
                self.food = self.food.saturating_sub(1);
            }
        }
        let is_hurt = self.health < MAX_HEALTH;
        self.timer += 1;
        if is_hurt && self.food >= MAX_FOOD && self.saturation > 0.0 {
            if self.timer >= 10 {
                let used = self.saturation.min(6.0);
                self.heal(used / 6.0);
                self.exhaust(used);
                self.timer = 0;
            }
        } else if is_hurt && self.food >= 18 {
            if self.timer >= 80 {
                self.heal(1.0);
                self.exhaust(6.0);
                self.timer = 0;
            }
        } else if self.food == 0 {
            if self.timer >= 80 {
                self.timer = 0;
                if self.health > difficulty.least_health() {
                    return Some((Cause::Hunger, 1.0));
                }
            }
        } else {
            self.timer = 0;
        }
        None
    }

    /// Heals and feeds a player in a peaceful world.
    pub fn recover(&mut self, ticks: u32) {
        if ticks.is_multiple_of(10) {
            self.food = (self.food + 1).min(MAX_FOOD);
        }
        if ticks.is_multiple_of(20) && !self.is_dead() {
            self.heal(1.0);
        }
    }

    /// Finds the block that the eyes are in, and notes whether it is water. Also returns how tall
    /// the player is now.
    pub fn look_around(
        &mut self,
        at: &[f64; 3],
        posture: Posture,
        world: &mut impl Blocks,
    ) -> (u16, f64) {
        const UPRIGHT: (f64, f64) = (1.62, 1.8);
        const BENT: (f64, f64) = (1.27, 1.5);
        const FLAT: (f64, f64) = (0.4, 0.6);
        const LYING: (f64, f64) = (0.2, 0.2);
        let mut block = |height: f64| world.block(pos([at[0], at[1] + height, at[2]]));
        // Players bend down, or even crawl, where there is no space to stand.
        let sizes: &[(f64, f64)] = match posture {
            Posture {
                sprinting: true, ..
            } if is_wet(block(0.0)) => &[],
            Posture { sleeping: true, .. } => &[LYING],
            Posture { sneaking: true, .. } => &[BENT],
            _ => &[UPRIGHT, BENT],
        };
        let mut upright = sizes.iter().map(|&(eyes, height)| (block(eyes), height));
        let is_free =
            |state| !Block::of(state).has(flags::SOLID) || !Block::of(state).has(flags::FULL);
        let found = upright.find(|&(state, _)| is_free(state));
        let (eyes, height) = found.unwrap_or_else(|| (block(FLAT.0), FLAT.1));
        self.under_water = is_wet(eyes);
        (eyes, height)
    }

    /// Checks what surrounds the player, now and then. Returns the worst that hurts.
    pub fn check(
        &mut self,
        ticks: u32,
        at: &[f64; 3],
        posture: Posture,
        world: &mut impl Blocks,
    ) -> Option<(Cause, f32)> {
        if !ticks.is_multiple_of(CHECK) {
            return None;
        }
        if at[1] < f64::from(crate::terrain::MIN_Y - 64) {
            return Some((Cause::Void, 4.0));
        }
        let (eyes, height) = self.look_around(at, posture, world);
        let feet = world.block(pos(*at));

        let mut worst: Option<(Cause, f32)> = None;
        let mut hurt = |cause, amount| {
            if worst.is_none_or(|(_, other)| other < amount) {
                worst = Some((cause, amount));
            }
        };

        if self.under_water {
            if !self.breathes {
                // Each level makes the air last once more as long.
                let part = u32::from(self.lungs) + 1;
                let used = |checks: u32| checks * CHECK / part;
                let checks = ticks / CHECK % part;
                self.air -= (used(checks + 1) - used(checks)) as i16;
            }
            if self.air <= -20 {
                self.air = 0;
                hurt(Cause::Drowning, 2.0);
            }
        } else {
            self.air = (self.air + 4 * CHECK as i16).min(MAX_AIR);
            if is_wall(eyes) {
                hurt(Cause::Wall, 1.0);
            }
        }

        for_each_touched(at, height, |at| {
            if let Some((cause, amount, fire)) = Cause::of_block(world.block(at)) {
                self.ignite(fire);
                hurt(cause, amount);
            }
        });
        if is_wet(feet) {
            self.fire = 0;
        }
        if self.fire > 0 {
            self.fire = self.fire.saturating_sub(CHECK as u16);
            if ticks.is_multiple_of(2 * CHECK) {
                hurt(Cause::Burning, 1.0);
            }
        }

        if self.on_ground && !posture.sneaking {
            let below = world.block(pos([at[0], at[1] - 0.2, at[2]]));
            if below == MAGMA_BLOCK {
                hurt(Cause::HotFloor, 1.0);
            }
        }
        worst
    }

    /// Notes where the player is now. Returns the height of a fall that has just ended.
    pub fn move_to(&mut self, y: f64, on_ground: bool) -> f64 {
        let from = self.soft.map_or(self.peak, |soft| soft.min(self.peak));
        let height = from - y;
        let landed = on_ground && height > 0.0;
        if on_ground {
            self.soft = None;
        }
        self.peak = if on_ground { y } else { self.peak.max(y) };
        self.on_ground = on_ground;
        if landed { height } else { 0.0 }
    }
}

impl Body {
    /// Ends a fall without harm. What follows until the player lands only counts from here.
    pub(crate) fn land_softly(&mut self, y: f64) {
        self.peak = y;
        self.soft = Some(self.soft.map_or(y, |soft| soft.min(y)));
    }
}

/// Calls `touch` with every place that a player's body reaches into.
///
/// Cacti and a few others are a bit smaller than a whole block, so walking against them is enough.
fn for_each_touched(at: &[f64; 3], height: f64, mut touch: impl FnMut(Pos)) {
    const HALF_WIDTH: f64 = 0.3;
    const EDGE: f64 = 1e-5;
    let (side, [x, y, z]) = (HALF_WIDTH - EDGE, *at);
    let from = pos([x - side, y + EDGE, z - side]);
    let to = pos([x + side, y + height - EDGE, z + side]);
    for y in from.y..=to.y {
        for x in from.x..=to.x {
            (from.z..=to.z).for_each(|z| touch(Pos { x, y, z }));
        }
    }
}

/// Whether nobody can breathe in a block.
pub(crate) fn is_wall(state: u16) -> bool {
    let block = Block::of(state);
    match block.default {
        GLASS | TINTED_GLASS | WHITE_STAINED_GLASS..=BLACK_STAINED_GLASS => false,
        // Fences don't connect to these, so they don't count as full.
        DIRT_PATH | FARMLAND | MELON | PUMPKIN | CARVED_PUMPKIN | JACK_O_LANTERN => true,
        _ => block.has(flags::SOLID) && block.has(flags::FULL),
    }
}

/// The block that contains a position.
pub fn pos(at: [f64; 3]) -> Pos {
    let [x, y, z] = at.map(|c| {
        let whole = c as i32;
        whole - i32::from(f64::from(whole) > c) // rounds down, also below zero
    });
    Pos { x, y, z }
}

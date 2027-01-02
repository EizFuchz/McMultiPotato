//! Animals: what they do, and what players do with them. Also everything that monsters have in
//! common with them.
//!
//! The rules and numbers are those of the original game. [`crate::walking`] moves the animals,
//! [`crate::herds`] knows where they live, and [`crate::monsters`] has the rest about monsters.

use crate::{
    blocks::{Block, Blocks, Direction, Pos, item_for},
    body::{Cause, is_wall},
    bytes::Put,
    charms::Spoils,
    difficulty::Difficulty,
    drowned::SOAKS,
    edits::{Chunk, Failed, Flash},
    effects::{Effects, MOST_OF_MOB},
    fighting::{Foe, GUARD, KNOCK, PLAYERS, Target, Who, away_from, soften},
    foxes::{self, pose},
    game::{Game, MAX_PLAYERS, Mode, write_sound},
    gear::{self, Gear},
    generated::ids::{
        block,
        effect::{FIRE_RESISTANCE, RESISTANCE},
        item::*,
        packet::play::clientbound,
        registry::*,
    },
    goats::{Deed, Plan},
    herds::{
        self, Climate, Home, NEW_BORN, Near, Record, Region, Species, lives_on, new_animal,
        region_of, species_in,
    },
    horses::{Build, is_led},
    inventory::{HELMET, Stack},
    items::Item,
    leads::Tag,
    loose::{Loose, is_beside},
    mark::Mark,
    math::{Turn, root},
    monsters::{HOSTILE, Hunt, LIT, MAX_MONSTERS, Pack},
    pets::{Bond, fit_together, mark, most_health, owner_of},
    potions,
    swimming::BREATH,
    walking::{Drive, Footing, Matter, Motion, Progress, Route, Search, Size, Spot, floor},
};

/// The most that can be around all players together. Each one takes about 190 bytes.
pub const MAX_ANIMALS: usize = 32;
/// The same with monsters.
pub const MAX_MOBS: usize = MAX_ANIMALS + MAX_MONSTERS;
/// How much work one tick may spend on looking for ways, in units of
/// [`World::effort`](crate::world::World::effort).
const SEARCH_EFFORT: u32 = 160;

/// What sets a species apart.
pub struct Traits {
    /// The number of the kind of entity.
    pub kind: i32,
    pub health: f32,
    pub(crate) size: Size,
    /// Where the eyes are.
    eyes: f32,
    /// The original's number for how fast it is.
    pub(crate) pace: f32,
    /// How much faster it flees, comes closer for food, and follows its parents.
    flees: f32,
    comes: f32,
    follows: f32,
    food: &'static [u16],
    /// What it says now and then, or 0.
    pub(crate) voice: i32,
    loudness: f32,
    /// How much it hurts players.
    pub(crate) harm: f32,
    /// How far away it notices them, in blocks.
    pub(crate) sight: f32,
}

/// What animals have in common.
const ANIMAL: Traits = Traits {
    kind: 0,
    health: 10.0,
    size: size(0.9, 0.9),
    eyes: 0.0,
    pace: 0.25,
    flees: 1.25,
    comes: 1.1,
    follows: 1.1,
    food: &[],
    voice: 0,
    loudness: 1.0,
    harm: 0.0,
    sight: 0.0,
};

/// The same for monsters. None of them knows any food.
const MONSTER: Traits = Traits {
    health: 20.0,
    size: size(0.6, 1.95),
    eyes: 1.74,
    sight: 16.0,
    ..ANIMAL
};

const fn size(width: f32, height: f32) -> Size {
    Size {
        half: width / 2.0,
        height,
    }
}

static CHICKEN_TRAITS: Traits = Traits {
    kind: ENTITY_CHICKEN,
    health: 4.0,
    size: size(0.4, 0.7),
    eyes: 0.644,
    pace: 0.25,
    flees: 1.4,
    comes: 1.0,
    follows: 1.1,
    food: &[
        WHEAT_SEEDS,
        MELON_SEEDS,
        PUMPKIN_SEEDS,
        BEETROOT_SEEDS,
        TORCHFLOWER_SEEDS,
        PITCHER_POD,
    ],
    voice: SOUND_CHICKEN_AMBIENT,
    ..ANIMAL
};

static COW_TRAITS: Traits = Traits {
    kind: ENTITY_COW,
    health: 10.0,
    size: size(0.9, 1.4),
    eyes: 1.3,
    pace: 0.2,
    flees: 2.0,
    comes: 1.25,
    follows: 1.25,
    food: &[WHEAT],
    voice: SOUND_COW_AMBIENT,
    loudness: 0.4,
    ..ANIMAL
};

static PIG_TRAITS: Traits = Traits {
    kind: ENTITY_PIG,
    health: 10.0,
    size: size(0.9, 0.9),
    eyes: 0.765,
    pace: 0.25,
    flees: 1.25,
    comes: 1.2,
    follows: 1.1,
    food: &[CARROT, POTATO, BEETROOT],
    voice: SOUND_PIG_AMBIENT,
    ..ANIMAL
};

static SHEEP_TRAITS: Traits = Traits {
    kind: ENTITY_SHEEP,
    health: 8.0,
    size: size(0.9, 1.3),
    eyes: 1.235,
    pace: 0.23,
    flees: 1.25,
    comes: 1.1,
    follows: 1.1,
    food: &[WHEAT],
    voice: SOUND_SHEEP_AMBIENT,
    ..ANIMAL
};

static WOLF_TRAITS: Traits = Traits {
    kind: ENTITY_WOLF,
    health: 8.0,
    size: size(0.6, 0.85),
    eyes: 0.68,
    pace: 0.3,
    flees: 1.5,
    food: &[
        BEEF,
        CHICKEN,
        COOKED_BEEF,
        COOKED_CHICKEN,
        COOKED_MUTTON,
        COOKED_PORKCHOP,
        COOKED_RABBIT,
        MUTTON,
        PORKCHOP,
        RABBIT,
        ROTTEN_FLESH,
        COD,
        COOKED_COD,
        SALMON,
        COOKED_SALMON,
        TROPICAL_FISH,
        PUFFERFISH,
        RABBIT_STEW,
    ],
    voice: SOUND_WOLF_AMBIENT,
    loudness: 0.4,
    harm: 4.0,
    sight: 16.0,
    ..ANIMAL
};

static CAT_TRAITS: Traits = Traits {
    kind: ENTITY_CAT,
    size: size(0.6, 0.7),
    eyes: 0.35,
    pace: 0.3,
    flees: 1.5,
    comes: 0.6,
    food: &[COD, SALMON],
    voice: SOUND_CAT_AMBIENT,
    harm: 3.0,
    sight: 16.0,
    ..ANIMAL
};

static IRON_GOLEM_TRAITS: Traits = Traits {
    kind: ENTITY_IRON_GOLEM,
    health: 100.0,
    size: size(1.4, 2.7),
    eyes: 2.295,
    harm: 15.0,
    sight: 16.0,
    ..ANIMAL
};

static SNOW_GOLEM_TRAITS: Traits = Traits {
    kind: ENTITY_SNOW_GOLEM,
    health: 4.0,
    size: size(0.7, 1.9),
    eyes: 1.7,
    pace: 0.2,
    voice: SOUND_SNOW_GOLEM_AMBIENT,
    sight: 16.0,
    ..ANIMAL
};

/// How healthy a horse is and how fast it goes is different for each one. See
/// [`Build`](crate::horses::Build).
static HORSE_TRAITS: Traits = Traits {
    kind: ENTITY_HORSE,
    size: size(1.396_484_4, 1.6),
    eyes: 1.52,
    flees: 1.2,
    comes: 1.25,
    follows: 1.0,
    // What it follows players for. It also eats other things.
    food: &[GOLDEN_CARROT, GOLDEN_APPLE, ENCHANTED_GOLDEN_APPLE],
    voice: SOUND_HORSE_AMBIENT,
    loudness: 0.8,
    ..ANIMAL
};

static RABBIT_TRAITS: Traits = Traits {
    kind: ENTITY_RABBIT,
    health: 3.0,
    size: size(0.49, 0.6),
    eyes: 0.59,
    pace: 0.3,
    flees: Mob::RABBIT_RUSH,
    comes: 1.0,
    food: &[CARROT, GOLDEN_CARROT, DANDELION],
    voice: SOUND_RABBIT_AMBIENT,
    ..ANIMAL
};

static FOX_TRAITS: Traits = Traits {
    kind: ENTITY_FOX,
    size: size(0.6, 0.7),
    eyes: 0.4,
    pace: 0.3,
    flees: 2.2,
    follows: 1.25,
    food: &[SWEET_BERRIES, GLOW_BERRIES],
    voice: SOUND_FOX_AMBIENT,
    harm: 2.0,
    sight: 32.0,
    ..ANIMAL
};

static GOAT_TRAITS: Traits = Traits {
    kind: ENTITY_GOAT,
    size: size(0.9, 1.3),
    eyes: 1.105,
    pace: 0.2,
    flees: 2.0,
    comes: 1.25,
    follows: 1.25,
    food: &[WHEAT],
    voice: SOUND_GOAT_AMBIENT,
    harm: 2.0,
    ..ANIMAL
};

static POLAR_BEAR_TRAITS: Traits = Traits {
    kind: ENTITY_POLAR_BEAR,
    health: 30.0,
    size: size(1.4, 1.4),
    eyes: 1.19,
    pace: 0.25,
    flees: 2.0,
    follows: 1.25,
    voice: SOUND_POLAR_BEAR_AMBIENT,
    harm: 6.0,
    sight: 20.0,
    ..ANIMAL
};

static ZOMBIE_TRAITS: Traits = Traits {
    kind: ENTITY_ZOMBIE,
    pace: 0.23,
    voice: SOUND_ZOMBIE_AMBIENT,
    harm: 3.0,
    sight: 35.0,
    ..MONSTER
};

static SKELETON_TRAITS: Traits = Traits {
    kind: ENTITY_SKELETON,
    size: size(0.6, 1.99),
    voice: SOUND_SKELETON_AMBIENT,
    ..MONSTER
};

static HUSK_TRAITS: Traits = Traits {
    kind: ENTITY_HUSK,
    voice: SOUND_HUSK_AMBIENT,
    ..ZOMBIE_TRAITS
};

static STRAY_TRAITS: Traits = Traits {
    kind: ENTITY_STRAY,
    voice: SOUND_STRAY_AMBIENT,
    ..SKELETON_TRAITS
};

static PARCHED_TRAITS: Traits = Traits {
    kind: ENTITY_PARCHED,
    health: 16.0,
    voice: SOUND_PARCHED_AMBIENT,
    ..SKELETON_TRAITS
};

static CREEPER_TRAITS: Traits = Traits {
    kind: ENTITY_CREEPER,
    size: size(0.6, 1.7),
    eyes: 1.445,
    ..MONSTER
};

static SPIDER_TRAITS: Traits = Traits {
    kind: ENTITY_SPIDER,
    health: 16.0,
    size: size(1.4, 0.9),
    eyes: 0.65,
    pace: 0.3,
    voice: SOUND_SPIDER_AMBIENT,
    harm: 2.0,
    ..MONSTER
};

static ENDERMAN_TRAITS: Traits = Traits {
    kind: ENTITY_ENDERMAN,
    health: 40.0,
    size: size(0.6, 2.9),
    eyes: 2.55,
    pace: 0.3,
    voice: SOUND_ENDERMAN_AMBIENT,
    harm: 7.0,
    sight: 64.0,
    ..MONSTER
};

static WITCH_TRAITS: Traits = Traits {
    kind: ENTITY_WITCH,
    health: 26.0,
    size: size(0.6, 1.95),
    eyes: 1.62,
    pace: 0.25,
    voice: SOUND_WITCH_AMBIENT,
    harm: 2.0,
    sight: 16.0,
    ..MONSTER
};

static DROWNED_TRAITS: Traits = Traits {
    kind: ENTITY_DROWNED,
    voice: SOUND_DROWNED_AMBIENT,
    ..ZOMBIE_TRAITS
};

static COD_TRAITS: Traits = Traits {
    kind: ENTITY_COD,
    health: 3.0,
    size: size(0.5, 0.3),
    eyes: 0.195,
    voice: SOUND_COD_AMBIENT,
    ..ANIMAL
};

static SALMON_TRAITS: Traits = Traits {
    kind: ENTITY_SALMON,
    size: size(0.7, 0.4),
    eyes: 0.26,
    voice: SOUND_SALMON_AMBIENT,
    ..COD_TRAITS
};

static SQUID_TRAITS: Traits = Traits {
    kind: ENTITY_SQUID,
    health: 10.0,
    size: size(0.8, 0.8),
    eyes: 0.4,
    voice: SOUND_SQUID_AMBIENT,
    loudness: 0.4,
    ..ANIMAL
};

impl Species {
    /// What hurts others heals these, and the other way round.
    pub(crate) fn is_undead(self) -> bool {
        use Species::*;
        self.is_zombie() || matches!(self, Skeleton | Stray | Parched)
    }

    pub fn traits(self) -> &'static Traits {
        match self {
            Self::Chicken => &CHICKEN_TRAITS,
            Self::Cow => &COW_TRAITS,
            Self::Pig => &PIG_TRAITS,
            Self::Sheep => &SHEEP_TRAITS,
            Self::Wolf => &WOLF_TRAITS,
            Self::Cat => &CAT_TRAITS,
            Self::IronGolem => &IRON_GOLEM_TRAITS,
            Self::SnowGolem => &SNOW_GOLEM_TRAITS,
            Self::Horse => &HORSE_TRAITS,
            Self::Rabbit => &RABBIT_TRAITS,
            Self::Fox => &FOX_TRAITS,
            Self::Goat => &GOAT_TRAITS,
            Self::PolarBear => &POLAR_BEAR_TRAITS,
            Self::Zombie => &ZOMBIE_TRAITS,
            Self::Skeleton => &SKELETON_TRAITS,
            Self::Creeper => &CREEPER_TRAITS,
            Self::Spider => &SPIDER_TRAITS,
            Self::Husk => &HUSK_TRAITS,
            Self::Stray => &STRAY_TRAITS,
            Self::Parched => &PARCHED_TRAITS,
            Self::Enderman => &ENDERMAN_TRAITS,
            Self::Witch => &WITCH_TRAITS,
            Self::Drowned => &DROWNED_TRAITS,
            Self::Cod => &COD_TRAITS,
            Self::Salmon => &SALMON_TRAITS,
            Self::Squid => &SQUID_TRAITS,
        }
    }

    /// What the game's own files call it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Chicken => "chicken",
            Self::Cow => "cow",
            Self::Pig => "pig",
            Self::Sheep => "sheep",
            Self::Wolf => "wolf",
            Self::Cat => "cat",
            Self::IronGolem => "iron_golem",
            Self::SnowGolem => "snow_golem",
            Self::Horse => "horse",
            Self::Rabbit => "rabbit",
            Self::Fox => "fox",
            Self::Goat => "goat",
            Self::PolarBear => "polar_bear",
            Self::Zombie => "zombie",
            Self::Skeleton => "skeleton",
            Self::Creeper => "creeper",
            Self::Spider => "spider",
            Self::Husk => "husk",
            Self::Stray => "stray",
            Self::Parched => "parched",
            Self::Enderman => "enderman",
            Self::Witch => "witch",
            Self::Drowned => "drowned",
            Self::Cod => "cod",
            Self::Salmon => "salmon",
            Self::Squid => "squid",
        }
    }

    /// The spawn egg for it.
    pub fn egg(self) -> u16 {
        match self {
            Self::Chicken => CHICKEN_SPAWN_EGG,
            Self::Cow => COW_SPAWN_EGG,
            Self::Pig => PIG_SPAWN_EGG,
            Self::Sheep => SHEEP_SPAWN_EGG,
            Self::Wolf => WOLF_SPAWN_EGG,
            Self::Cat => CAT_SPAWN_EGG,
            Self::IronGolem => IRON_GOLEM_SPAWN_EGG,
            Self::SnowGolem => SNOW_GOLEM_SPAWN_EGG,
            Self::Horse => HORSE_SPAWN_EGG,
            Self::Rabbit => RABBIT_SPAWN_EGG,
            Self::Fox => FOX_SPAWN_EGG,
            Self::Goat => GOAT_SPAWN_EGG,
            Self::PolarBear => POLAR_BEAR_SPAWN_EGG,
            Self::Zombie => ZOMBIE_SPAWN_EGG,
            Self::Skeleton => SKELETON_SPAWN_EGG,
            Self::Creeper => CREEPER_SPAWN_EGG,
            Self::Spider => SPIDER_SPAWN_EGG,
            Self::Husk => HUSK_SPAWN_EGG,
            Self::Stray => STRAY_SPAWN_EGG,
            Self::Parched => PARCHED_SPAWN_EGG,
            Self::Enderman => ENDERMAN_SPAWN_EGG,
            Self::Witch => WITCH_SPAWN_EGG,
            Self::Drowned => DROWNED_SPAWN_EGG,
            Self::Cod => COD_SPAWN_EGG,
            Self::Salmon => SALMON_SPAWN_EGG,
            Self::Squid => SQUID_SPAWN_EGG,
        }
    }

    /// What comes out of a spawn egg.
    pub fn from_egg(item: u16) -> Option<Self> {
        let all = Self::ANIMALS.into_iter().chain(Self::MONSTERS);
        let mut all = all.chain(Self::SWIMMERS);
        all.find(|species| species.egg() == item)
    }
}

/// A place close to an animal, or none. That takes less memory than a [`Pos`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nearby(u32);

impl Nearby {
    pub(crate) const NONE: Self = Self(0);
    const SOME: u32 = 1 << 31;
    /// Bits for each coordinate.
    const BITS: u32 = 10;

    pub(crate) fn new(at: Option<Pos>) -> Self {
        let part = |c: i32, i: u32| (c as u32 & ((1 << Self::BITS) - 1)) << (i * Self::BITS);
        at.map_or(Self::NONE, |Pos { x, y, z }| {
            Self(Self::SOME | part(x, 0) | part(y, 1) | part(z, 2))
        })
    }

    /// The place, as seen from another one that is less than 512 blocks away.
    pub(crate) fn to(self, from: &Spot) -> Option<Pos> {
        let Pos { x, y, z } = from.cell;
        let near = |from: i32, i: u32| {
            const UNUSED: u32 = 32 - Nearby::BITS;
            let away = (self.0 >> (i * Self::BITS)).wrapping_sub(from as u32);
            from.wrapping_add((away << UNUSED) as i32 >> UNUSED)
        };
        (self != Self::NONE).then(|| Pos {
            x: near(x, 0),
            y: near(y, 1),
            z: near(z, 2),
        })
    }
}

/// What an animal or a monster is about to do. The first ones are more important.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Task {
    /// Attacks a player, an animal or a monster.
    Hunt(Hunt),
    Flee,
    /// Runs away from someone it is afraid of.
    Avoid {
        hurries: bool,
    },
    /// Goes to its owner.
    Heel,
    /// Goes to another animal to have a young one.
    Court {
        partner: u16,
        time: u8,
    },
    /// Follows a player who holds food.
    Come {
        slot: u8,
    },
    /// Follows a grown-up animal.
    Follow {
        parent: u16,
    },
    Graze {
        time: u8,
    },
    Stroll,
    LookAround {
        way: Turn,
        time: u8,
    },
    /// What squid do: how fast they rise, in 1/100 blocks per tick, and how long the stroke has
    /// taken so far.
    Swim {
        rise: i8,
        time: u8,
    },
    Nothing,
}

impl Task {
    fn rank(&self) -> u8 {
        match self {
            Self::Hunt(_) | Self::Flee => 0,
            Self::Heel | Self::Avoid { .. } => 1,
            Self::Court { .. } => 2,
            Self::Come { .. } => 3,
            Self::Follow { .. } => 4,
            Self::Graze { .. } => 5,
            Self::Stroll => 6,
            Self::LookAround { .. } => 7,
            Self::Nothing | Self::Swim { .. } => 8,
        }
    }

    pub(crate) fn is_below(&self, other: &Self) -> bool {
        self.rank() > other.rank()
    }
}

/// What clients were told about an animal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// The lowest bits of the position, in 1/4096 of a block.
    at: [i32; 3],
    /// How far it moved since the revision before.
    pub step: [i16; 3],
    /// In 1/256 of a full turn.
    pub yaw: u8,
    pub pitch: u8,
    pub head: u8,
    pub on_ground: bool,
    /// Counts up with each move.
    pub revision: u8,
    /// Counts up when it looks different.
    pub looks: u8,
}

/// Steps per block for positions in the protocol.
pub const STEPS: f32 = 4096.0;

/// The lowest bits of a position in the protocol's steps.
fn steps(spot: &Spot) -> [i32; 3] {
    let Pos { x, y, z } = spot.cell;
    let steps =
        |cell: i32, i: usize| cell.wrapping_mul(STEPS as i32) + (spot.part[i] * STEPS) as i32;
    [steps(x, 0), steps(y, 1), steps(z, 2)]
}

#[derive(Clone, Copy, Debug)]
pub struct Mob {
    _mark: Mark,
    /// The number of the entity.
    pub id: u16,
    pub species: Species,
    pub coat: herds::Coat,
    pub bond: Bond,
    pub build: Build,
    pub motion: Motion,
    pub shown: Shown,
    yaw: Turn,
    pub(crate) head: Turn,
    pub(crate) pitch: Turn,
    /// What a monster shows about its plans. See [`mood`](crate::monsters::mood).
    pub(crate) mood: u8,
    /// How close a creeper is to exploding, in ticks, and [`LIT`](crate::monsters::LIT) if a player
    /// lit it. For a zombie, for how many ticks it has hit a door. For an enderman, for how many
    /// ticks someone has looked at it, or its prey has been far away. For a witch, for how many
    /// more ticks it drinks. For a horse, how much it likes players. For a fox, half the ticks
    /// until it wakes up, gets up or may fall asleep. For a goat, the time until it jumps far.
    pub swell: u8,
    /// Whether lightning has hit a creeper. It explodes twice as strongly then.
    pub is_charged: bool,
    pub effects: Effects<MOST_OF_MOB>,
    /// What a monster wears and holds.
    pub gear: Gear,
    /// The block that an enderman carries, or the number of the potion that a witch drinks.
    pub carries: u16,
    /// How likely it is that a zombie gets help when it is hurt, in half percents.
    pub friends: u8,
    /// How far a zombie is on its way to become a drowned. See [`Game::drown`]. For a horse, for how
    /// many more ticks it does what its mood says. For a fox, what it does, see
    /// [`pose`](crate::foxes::pose).
    pub soaked: u8,
    pub health: f32,
    /// In ticks. See [`Record::age`].
    pub age: i16,
    pub tag: Tag,
    home: Home,
    /// Ticks since it died, or 0.
    pub dying: u8,
    /// Ticks until it can be hurt again, and how much it was hurt the last time.
    guard: u8,
    pub(crate) last_harm: f32,
    /// Ticks until it calms down after it was hurt.
    pub(crate) fright: u8,
    /// For how many ticks a player still gets something for its death.
    pub(crate) credit: u8,
    /// The [`mark`] of the last player who hit or fed it, or whose pet did.
    pub(crate) fan: u16,
    /// How long it still burns, in ticks.
    pub(crate) fire: u16,
    /// How long it still wants to have a young one, in ticks.
    love: u16,
    /// Ticks until a chicken lays the next egg, or until a fish on land has no breath left. For a
    /// monster, how much the sun has worn out its helmet. For an enderman, ticks until daylight
    /// makes it forget its prey. For a horse, how far it has galloped. For a fox, ticks since it has
    /// taken something into its mouth. For a goat, ticks until it rams someone.
    pub pause: u16,
    /// How long no player has been near, in ticks.
    pub(crate) idle: u16,
    /// Whether nothing around it hurts it. That stays so until it moves, or something changes.
    is_safe: bool,
    /// Ticks since it was heard, or until it can be heard again.
    silence: i16,
    pub(crate) task: Task,
    /// The player it looks at, and for how long.
    pub(crate) gaze: Option<(u8, u8)>,
    /// Until it follows someone with food again.
    calm: u8,
    /// Where it wants to go, if the way there is still unknown.
    wish: Nearby,
    /// The way it goes, the next place on it, and for how long it has tried to get there.
    route: Route,
    pub(crate) next: Nearby,
    pub(crate) tried: u8,
    pub(crate) jump_pause: u8,
    /// How many walks a rabbit still takes to get to the carrots that it has seen.
    pub(crate) hunger: u8,
    /// Only for goats.
    pub plan: Plan,
}

impl Mob {
    /// For how many ticks after a blow a player gets something for its death.
    pub(crate) const CREDIT: u8 = 100;

    fn new(id: u16, record: &Record, home: Home) -> Self {
        let mut mob = Self {
            _mark: Mark::Used,
            id,
            species: record.species,
            coat: record.coat,
            bond: record.bond,
            build: record.build,
            motion: Motion::new(record.spot),
            shown: Shown::default(),
            yaw: record.yaw,
            head: record.yaw,
            pitch: Turn(0),
            mood: 0,
            swell: 0,
            is_charged: false,
            effects: Effects::default(),
            gear: Gear::default(),
            carries: AIR,
            friends: 0,
            soaked: 0,
            health: record.health,
            age: record.age,
            tag: record.tag,
            home,
            dying: 0,
            guard: 0,
            last_harm: 0.0,
            fright: 0,
            credit: 0,
            fan: 0,
            fire: 0,
            love: 0,
            pause: 0,
            idle: 0,
            is_safe: false,
            silence: 0,
            task: Task::Nothing,
            gaze: None,
            calm: 0,
            wish: Nearby::NONE,
            route: Route::none(),
            next: Nearby::NONE,
            tried: 0,
            jump_pause: 0,
            hunger: 0,
            plan: Plan::NONE,
        };
        mob.shown.at = steps(&record.spot);
        mob.show();
        mob
    }

    fn record(&self) -> Record {
        Record {
            species: self.species,
            coat: self.coat,
            bond: self.bond,
            build: self.build,
            spot: self.motion.spot,
            yaw: self.yaw,
            health: self.health,
            age: self.age,
            tag: self.tag,
        }
    }

    pub(crate) fn home(&self) -> Home {
        self.home
    }

    pub fn is_young(&self) -> bool {
        self.age < 0
    }

    pub fn burns(&self) -> bool {
        self.fire > 0
    }

    pub(crate) fn charge(&mut self) {
        self.is_charged = true;
        self.change_looks();
    }

    pub(crate) fn heal(&mut self, amount: f32) {
        // The leaders of zombies have more than others.
        let most = most_health(self.species, &self.bond, &self.build).max(self.health);
        let old = self.health;
        self.health = (self.health + amount).min(most);
        if self.species == Species::Horse && self.health != old {
            self.change_looks(); // its rider sees that
        }
    }

    pub fn size(&self) -> Size {
        let size = self.species.traits().size;
        let size = match self.is_young() {
            true if self.species.is_zombie() => self::size(0.49, 0.98),
            true if self.species == Species::Rabbit => self::size(0.24, 0.4),
            true if self.species == Species::Fox => self::size(0.36, 0.42),
            true if self.species == Species::Goat => self::size(0.45, 0.65),
            true => Size {
                half: size.half / 2.0,
                height: size.height / 2.0,
            },
            false => size,
        };
        if self.is_flying() {
            Plan::curl_up(size)
        } else {
            size
        }
    }

    pub(crate) fn eyes(&self) -> f32 {
        let eyes = self.species.traits().eyes;
        if self.is_young() { eyes / 2.0 } else { eyes }
    }

    /// The position that clients know, exactly.
    pub fn shown_at(&self) -> [f64; 3] {
        let now = steps(&self.motion.spot);
        let mut at = self.motion.spot.exact();
        for (i, c) in at.iter_mut().enumerate() {
            let behind = self.shown.at[i].wrapping_sub(now[i]);
            // Cuts off what is smaller than a step.
            let part = (self.motion.spot.part[i] * STEPS) as i32;
            let whole = *c - f64::from(self.motion.spot.part[i]);
            *c = whole + f64::from(part + behind) / f64::from(STEPS);
        }
        at
    }

    /// Notes for the clients where it is now.
    fn show(&mut self) {
        let old = self.shown;
        let at = steps(&self.motion.spot);
        let new = Shown {
            at,
            yaw: self.yaw.byte(),
            pitch: self.pitch.byte(),
            head: self.head.byte(),
            on_ground: self.motion.on_ground,
            ..old
        };
        if new == old {
            return;
        }
        let step = |i: usize| i16::try_from(at[i].wrapping_sub(old.at[i])).ok();
        let (steps, revisions) = match (step(0), step(1), step(2)) {
            (Some(x), Some(y), Some(z)) => ([x, y, z], 1),
            _ => ([0; 3], 2), // too far, so that everyone needs the whole position
        };
        self.shown = Shown {
            step: steps,
            revision: old.revision.wrapping_add(revisions),
            ..new
        };
    }

    pub(crate) fn change_looks(&mut self) {
        self.shown.looks = self.shown.looks.wrapping_add(1);
    }

    /// Whether the way to where it wants to go isn't known yet.
    pub(crate) fn is_searching(&self) -> bool {
        self.wish != Nearby::NONE
    }

    pub(crate) fn is_going(&self) -> bool {
        self.next != Nearby::NONE || self.wish != Nearby::NONE
    }

    pub(crate) fn stop(&mut self) {
        (self.next, self.wish) = (Nearby::NONE, Nearby::NONE);
        self.route = Route::none();
    }

    /// Goes somewhere as soon as the way there is found.
    pub(crate) fn head_for(&mut self, goal: Pos) {
        self.wish = Nearby::new(Some(goal));
    }

    /// Goes somewhere without looking for a way.
    pub(crate) fn go_straight_to(&mut self, goal: Pos) {
        self.next = Nearby::new(Some(goal));
        self.route = Route::none();
        self.tried = 0;
    }

    /// Where the way ends that it goes at the moment.
    pub(crate) fn destination(&self) -> Option<Pos> {
        let (mut route, mut at) = (self.route, self.next.to(&self.motion.spot)?);
        while let Some(next) = route.next(at) {
            at = next;
        }
        Some(at)
    }

    /// Lets a blow throw it back. Iron golems are too heavy.
    pub(crate) fn knock(&mut self, strength: f32, way: [f32; 2]) {
        if self.species != Species::IronGolem {
            self.motion.knock(strength, way);
        }
    }

    /// The direction that its body points in.
    pub(crate) fn facing(&self) -> [f32; 2] {
        self.yaw.way()
    }

    pub(crate) fn heading(&self) -> Turn {
        self.yaw
    }

    pub(crate) fn turn_to(&mut self, way: Turn, most: f32) {
        self.yaw.turn_to(way, most);
    }

    /// How much faster than normal it goes.
    pub(crate) fn hurry(&self) -> f32 {
        let traits = self.species.traits();
        if let Task::Avoid { hurries } = self.task {
            return match (self.species, hurries) {
                (Species::Cat, false) => 0.8,
                (Species::Cat, true) => 1.33,
                (Species::Rabbit, _) => Self::RABBIT_RUSH,
                (Species::Fox, false) => 1.6,
                (Species::Fox, true) => 1.4,
                (_, false) => 1.0,
                (_, true) => 1.2,
            };
        }
        if self.species.is_monster() {
            let is_slow = matches!(self.species, Species::Creeper | Species::Spider);
            return match self.is_young() {
                true => 1.5,
                false if self.drinks() => 0.0,
                false if self.is_enderman() && matches!(self.task, Task::Hunt(_)) => 1.5,
                false if is_slow && !matches!(self.task, Task::Hunt(_)) => 0.8,
                false => 1.0,
            };
        }
        match self.task {
            _ if self.is_posing() => 0.0,
            _ if let Some(haste) = self.haste() => haste,
            Task::Flee => traits.flees,
            Task::Come { .. } => traits.comes,
            Task::Follow { .. } => traits.follows,
            Task::Stroll | Task::Court { .. } if self.species == Species::Cat => 0.8,
            Task::Court { .. } if self.species == Species::Rabbit => 0.8,
            Task::Stroll if self.species == Species::Rabbit && self.hunger > 0 => 0.7,
            Task::Stroll if self.species == Species::Rabbit => 0.6,
            Task::Stroll if self.species == Species::Fox && self.hunger > 0 => 1.2,
            // Cats creep up until they are close.
            Task::Hunt(hunt) if self.species == Species::Cat => match hunt.watched {
                0 => 0.6,
                _ => 1.33,
            },
            Task::Stroll if self.species == Species::IronGolem => 0.6,
            Task::Stroll if self.species == Species::Horse => 0.7,
            Task::Hunt(_) if matches!(self.species, Species::SnowGolem | Species::PolarBear) => {
                1.25
            }
            Task::Hunt(hunt) if self.species == Species::Fox => match hunt.watched {
                0 => 1.2,
                _ => 1.5,
            },
            _ => 1.0,
        }
    }

    fn take(&mut self, mut route: Route) {
        self.next = Nearby::new(route.next(self.motion.spot.cell));
        self.route = route;
        self.tried = 0;
    }

    fn set_age(&mut self, age: i16) {
        let was_young = self.is_young();
        self.age = age;
        if was_young != self.is_young() {
            self.change_looks();
        }
    }

    /// Grows up faster by some seconds.
    pub(crate) fn grow(&mut self, seconds: i16) {
        if self.is_young() {
            self.set_age(self.age.saturating_add(20 * seconds).min(0));
        }
    }

    pub(crate) fn eats(&self, item: u16) -> bool {
        self.species.traits().food.contains(&item)
    }

    /// Whether food changes something: it grows faster, or wants to have a young one.
    pub(crate) fn wants_food(&self) -> bool {
        self.is_young() || self.age == 0 && self.love == 0
    }

    pub(crate) fn is_in_love(&self) -> bool {
        self.love > 0
    }

    /// Lets it want to have a young one, because of a player.
    pub(crate) fn fall_in_love(&mut self, fan: u16) {
        const LOVE: u16 = 600;
        (self.love, self.fan) = (LOVE, fan);
    }

    /// Lets it check again what is around it.
    pub(crate) fn wake(&mut self) {
        self.motion.on_ground = false;
        self.disturb();
    }

    /// The same if it knows whether it stands on something.
    pub(crate) fn disturb(&mut self) {
        self.is_safe = false;
    }

    /// How fast it goes now, with the original's number.
    pub(crate) fn walking_pace(&self) -> f32 {
        let pace = match self.species {
            Species::Horse => self.build.pace(),
            species => species.traits().pace,
        };
        pace * self.hurry() * self.pace()
    }

    /// Goes on for one tick: along its way or `aside`, and to where it is pushed.
    pub(crate) fn travel<F: Flash>(
        &mut self,
        world: &mut crate::world::World<F>,
        paddles: bool,
        aside: Option<[f32; 2]>,
    ) -> Option<f32> {
        /// Ticks until it gives up to reach the next place.
        const PATIENCE: u8 = 100;
        const MOST_TURN: f32 = 90.0;
        const JUMP_PAUSE: u8 = 10;
        let size = self.size();
        let mut drive = Drive {
            swims: paddles && self.motion.depth > 0.4,
            flutters: self.species == Species::Chicken,
            climbs: self.species == Species::Spider,
            glides: self.is_flying(),
            is_sleek: self.species == Species::PolarBear,
            ..Drive::default()
        };
        if let Some(way) = aside {
            const SIDESTEP: f32 = 0.21;
            (drive.way, drive.speed) = (way, SIDESTEP);
        }
        self.jump_pause = self.jump_pause.saturating_sub(1);
        while let Some(next) = self.next.to(&self.motion.spot) {
            let near = match size.half * 2.0 > 0.75 {
                true => size.half,
                false => 0.75 - size.half,
            };
            let mut goal = Spot::on(next);
            goal.part[1] = floor(world, next);
            let [x, y, z] = self.motion.spot.to(&goal);
            if x.abs() < near && z.abs() < near && y.abs() < 1.0 {
                self.next = Nearby::new(self.route.next(next));
                self.tried = 0;
                continue;
            }
            self.tried += 1;
            if self.tried > PATIENCE || self.dying > 0 {
                self.stop();
                break;
            }
            let away = root(x * x + z * z);
            let to = Turn::along(x, z);
            let is_ahead = self.yaw.to(to).abs() <= MOST_TURN;
            self.yaw.turn_to(to, MOST_TURN);
            drive.way = match is_ahead && away > 0.0 {
                true => [x / away, z / away],
                false => self.yaw.way(),
            };
            drive.speed = self.walking_pace();
            if self.species == Species::Rabbit {
                self.hop(&mut drive, y);
                break;
            }
            const CLIMBS: f32 = 0.6;
            let is_close = away < (2.0 * size.half).max(1.0);
            if y > CLIMBS && is_close && self.jump_pause == 0 {
                drive.jumps = true;
                self.jump_pause = JUMP_PAUSE;
            }
            break;
        }
        if self.motion.rests() && drive.speed == 0.0 {
            return None;
        }
        self.motion.go(world, size, &drive)
    }

    /// Turns the head to a place that is this far away from the eyes, or back to the front.
    fn look(&mut self, way: Option<[f32; 3]>, most: f32) {
        const MOST_PITCH: f32 = 40.0;
        const NECK: f32 = 75.0;
        if let Some([x, y, z]) = way {
            self.head.turn_to(Turn::along(x, z), most);
            let up = Turn::along(y, root(x * x + z * z));
            self.pitch.turn_to(up, MOST_PITCH);
        } else {
            self.head.turn_to(self.yaw, most);
            self.pitch = Turn(0);
        }
        if self.next != Nearby::NONE {
            let turn = self.yaw.to(self.head);
            if turn.abs() > NECK {
                self.head = self.yaw;
                self.head
                    .turn_to(Turn::degrees(self.yaw.in_degrees() + turn), NECK);
            }
        }
    }
}

/// All animals and monsters, and what is needed to look after them.
pub struct Mobs {
    /// The first [`MAX_ANIMALS`] places are for animals.
    list: [Option<Mob>; MAX_MOBS],
    /// How many animals there may be. Tests can turn it down.
    pub limit: usize,
    /// The same for monsters.
    pub monster_limit: usize,
    pub(crate) pack: Pack,
    near: Near,
    /// The region whose animals come now.
    visit: Visit,
    /// Ticks until the next try to bring more animals.
    pause: u8,
    search: Search,
    /// The animal that looks for a way, or 0.
    seeker: u16,
    /// Where to continue to look for the next one, and for the next one to store.
    turn: usize,
    stored: usize,
    /// The place of an animal that is not in the list at the moment because it has its turn.
    pub(crate) away: Option<usize>,
}

/// How far it is with bringing the animals of a region.
struct Visit {
    region: Chunk,
    /// The number of the next one.
    next: u8,
    /// Whether there was no space for some of them.
    is_full: bool,
}

impl Mobs {
    pub const fn new() -> Self {
        Self {
            list: [None; _],
            limit: 0,
            monster_limit: 0,
            pack: Pack::none(),
            near: Near::new(),
            visit: Visit {
                region: (0, 0),
                next: 0,
                is_full: false,
            },
            pause: 0,
            search: Search::new(),
            seeker: 0,
            turn: 0,
            stored: 0,
            away: None,
        }
    }

    /// Lets them appear.
    pub(crate) fn begin(&mut self) {
        (self.limit, self.monster_limit) = (MAX_ANIMALS, MAX_MONSTERS);
    }

    pub fn list(&self) -> &[Option<Mob>; MAX_MOBS] {
        &self.list
    }

    pub fn animals(&self) -> impl Iterator<Item = &Mob> {
        self.list[..MAX_ANIMALS].iter().flatten()
    }

    pub fn monsters(&self) -> impl Iterator<Item = &Mob> {
        self.list[MAX_ANIMALS..].iter().flatten()
    }

    pub fn monsters_mut(&mut self) -> impl Iterator<Item = &mut Mob> {
        self.list[MAX_ANIMALS..].iter_mut().flatten()
    }

    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Mob> {
        self.list.iter_mut().flatten()
    }

    /// What is in this place of the list.
    pub(crate) fn get_mut(&mut self, place: usize) -> Option<&mut Mob> {
        self.list[place].as_mut()
    }

    fn free_in(&self, mut places: core::ops::Range<usize>) -> Option<usize> {
        places.find(|&i| self.list[i].is_none() && self.away != Some(i))
    }

    /// A free place in the list for an animal.
    pub(crate) fn free(&self) -> Option<usize> {
        self.free_in(0..self.limit)
    }

    pub(crate) fn free_for_monster(&self) -> Option<usize> {
        self.free_in(MAX_ANIMALS..MAX_ANIMALS + self.monster_limit)
    }

    pub(crate) fn index(&self, id: u16) -> Option<usize> {
        let is_it = |mob: &Option<Mob>| mob.as_ref().is_some_and(|mob| mob.id == id);
        self.list.iter().position(is_it)
    }

    pub fn get(&self, id: u16) -> Option<&Mob> {
        self.list.iter().flatten().find(|mob| mob.id == id)
    }

    /// Lets animals move again whose surroundings have changed.
    pub fn wake(&mut self, changed: Pos) {
        self.wake_around(changed, [1; 3]);
    }

    /// The same for a box in which many blocks have changed.
    pub(crate) fn wake_around(&mut self, corner: Pos, size: [i32; 3]) {
        for mob in self.list.iter_mut().flatten() {
            if is_beside(mob.motion.spot.cell, corner, size, 2) {
                mob.motion.on_ground = false;
                mob.is_safe = false;
            }
        }
    }
}

impl Default for Mobs {
    fn default() -> Self {
        Self::new()
    }
}

/// What animals and monsters notice about a player, or about another one that they hunt.
#[derive(Clone, Copy)]
pub(crate) struct Person {
    pub slot: usize,
    pub spot: Spot,
    pub size: Size,
    /// The items in the hands.
    pub hands: [u16; 2],
    /// As an owner. See [`mark`].
    pub mark: u16,
    /// Whether monsters can hurt them.
    pub is_prey: bool,
    /// From how far away monsters notice them, as a share of the usual distance.
    pub seen: f32,
    /// What they wear on their head.
    pub head: u16,
    pub sneaks: bool,
    /// The boat or horse that they sit on, or 0.
    pub rides: u16,
}

pub(crate) type People = [Option<Person>; MAX_PLAYERS];

pub(crate) const EYES: f32 = 1.62;
/// The space that a player takes.
pub(crate) const PLAYER: Size = size(0.6, 1.8);
/// This many others in the same place hurt everyone who is there, ...
const MOST_TOGETHER: usize = 24;
/// ... by this much, ...
const CROWD_HARM: f32 = 6.0;
/// ... in one of so many ticks.
const CROWDED: u32 = 4;
/// Animals notice players up to this far away.
const SIGHT: f32 = 6.0;
/// Ticks from the death of an animal until it is gone.
pub(crate) const DEATH: u8 = 20;
/// Without any player this close, nothing much happens.
const LIVELY: f32 = 32.0;
pub(crate) const NEUTRAL: i32 = 6;

/// Events of entities.
mod event {
    pub const DEATH: u8 = 3;
    pub const GRAZES: u8 = 10;
    pub const HEARTS: u8 = 18;
    pub const POOF: u8 = 60;
}

impl<F: Flash> Game<'_, F> {
    pub(crate) fn people(&self) -> People {
        let mut people = [None; MAX_PLAYERS];
        for (slot, (person, player)) in people.iter_mut().zip(self.players.iter()).enumerate() {
            let player = player.as_ref().filter(|player| player.death.is_none());
            *person = player.map(|player| {
                let item = |other| player.inventory.get(player.inventory.hand(other)).item;
                Person {
                    slot,
                    spot: Spot::new(player.at),
                    size: PLAYER,
                    hands: [item(false), item(true)],
                    mark: mark(&player.name),
                    is_prey: player.is_prey(self.ticks),
                    seen: player.is_seen(),
                    head: player.inventory.get(HELMET).item,
                    sneaks: player.sneaking,
                    rides: player.seat.map_or(0, |seat| seat.id),
                }
            });
        }
        people
    }

    /// Someone to hunt: a player, or an animal or monster with [`MAX_PLAYERS`] added to its place in
    /// the list.
    pub(crate) fn hunted(&self, people: &People, slot: u8) -> Option<Person> {
        let slot = usize::from(slot);
        let Some(i) = slot.checked_sub(MAX_PLAYERS) else {
            return people[slot].filter(|person| person.is_prey);
        };
        let mob = self.mobs.list[i].as_ref().filter(|mob| mob.dying == 0)?;
        Some(Person {
            slot,
            spot: mob.motion.spot,
            size: mob.size(),
            hands: [0; 2],
            mark: 0,
            is_prey: true,
            seen: 1.0,
            head: 0,
            sneaks: false,
            rides: 0,
        })
    }

    /// Lets one tick pass for all animals and monsters.
    #[inline(never)]
    pub(crate) fn live_on(&mut self) -> Result<(), Failed> {
        let people = self.people();
        let mut result = self.bring_animals(&people);
        result = result.and(self.bring_monsters(&people));
        self.bring_swimmers(&people);
        self.find_ways();
        for i in 0..MAX_MOBS {
            // It is not in the list meanwhile, so it doesn't meet itself there.
            let Some(mut mob) = self.mobs.list[i].take() else {
                continue;
            };
            self.mobs.away = Some(i);
            let lives = self.live_one(&mut mob, i, &people);
            self.mobs.away = None;
            if mob.dying <= DEATH {
                self.mobs.list[i] = Some(mob);
            }
            result = result.and(lives);
        }
        if self.ticks.is_multiple_of(CROWDED) {
            self.squeeze(&people);
        }
        result
    }

    /// Lets one tick pass for an animal or a monster.
    fn live_one(&mut self, mob: &mut Mob, i: usize, people: &People) -> Result<(), Failed> {
        const SHOWN: u32 = 3;
        const CHECKED: u32 = 10;
        let ticks = self.ticks.wrapping_add(i as u32);
        let is_monster = mob.species.is_monster();
        let is_swimmer = mob.species.is_swimmer();
        let is_led = is_led(mob, people);
        let mut aside = None;
        if mob.dying > DEATH {
            return Ok(()); // someone caught it
        } else if mob.dying > 0 {
            mob.dying += 1;
            if mob.dying > DEATH {
                self.tell(mob.id, event::POOF);
                return Ok(());
            }
        } else {
            let away = |person: &Person| mob.motion.spot.square_to(&person.spot);
            let nearest = people.iter().flatten().map(away).fold(f32::MAX, f32::min);
            mob.idle = match nearest < LIVELY * LIVELY {
                true => 0,
                false => mob.idle.saturating_add(1),
            };
            self.age(mob)?;
            match mob.species {
                Species::Enderman => self.haunt(mob, people)?,
                Species::Witch => self.sip(mob, people),
                Species::SnowGolem => self.thaw(mob)?,
                Species::Horse => self.be_a_horse(mob, people)?,
                Species::Fox => self.be_a_fox(mob)?,
                Species::Goat => self.be_a_goat(mob, people)?,
                _ => {}
            }
            if is_monster || matches!(mob.task, Task::Hunt(_)) {
                aside = self.hunt(mob, people)?;
                if mob.dying > DEATH {
                    return Ok(()); // it exploded
                }
                if mob.gear.breaks_doors {
                    self.break_door(mob)?;
                }
            }
            if !is_swimmer && !is_led {
                if ticks.is_multiple_of(2) && !matches!(mob.task, Task::Hunt(_)) {
                    self.think(mob, people)?;
                }
                self.look(mob, people);
            }
            const HEARD: f32 = 20.0 * 20.0;
            self.speak(mob, nearest < HEARD);
        }
        if mob.is_tied() && mob.dying == 0 {
            self.strain(mob, ticks)?;
        }
        let stood = mob.motion.on_ground;
        let fallen = if is_led {
            None
        } else if is_swimmer {
            self.swim(mob, people)?;
            None
        } else if mob.species == Species::Drowned && mob.motion.depth > 0.0 && !mob.motion.in_lava {
            self.dive(mob, people);
            None
        } else {
            let paddles = self.random.below(10) < 8 && !mob.species.is_golem();
            mob.travel(&mut self.world, paddles, aside)
        };
        if mob.species == Species::Rabbit {
            self.notice_hop(mob, stood);
        }
        mob.is_safe &= mob.motion.rests();
        if !mob.is_safe && mob.dying == 0 {
            self.step_on(&mob.motion.spot, mob.size().half);
        }
        if let Some(fallen) = fallen {
            self.come_down(mob, fallen)?;
        }
        const { assert!(SOAKS == CHECKED) };
        if ticks.is_multiple_of(CHECKED) && mob.dying == 0 {
            self.drown(mob);
            self.check_around(mob)?;
            let stays = match mob.species {
                _ if mob.dying > 0 => true,
                _ if is_monster => self.look_out(mob, people)?,
                _ => !is_swimmer || self.stays_near(mob),
            };
            if !stays {
                mob.dying = DEATH + 1; // without anyone noticing
                return Ok(());
            }
        }
        let rests = mob.motion.rests();
        if !rests || ticks.is_multiple_of(CROWDED) {
            let others = self.keep_apart(mob, people);
            if others >= MOST_TOGETHER && (rests || self.random.below(CROWDED) == 0) {
                self.harm(mob, CROWD_HARM, DAMAGE_CRAMMING)?;
            }
        }
        if ticks.is_multiple_of(SHOWN) {
            mob.show();
        }
        Ok(())
    }

    /// What happens when an animal or a monster has fallen this far.
    pub(crate) fn come_down(&mut self, mob: &mut Mob, fallen: f32) -> Result<(), Failed> {
        let safe = match mob.species {
            Species::Fox => 5.0,
            Species::Goat => 13.0,
            _ => 3.0,
        };
        let is_light = matches!(mob.species, Species::Chicken | Species::Cat);
        if mob.species == Species::Horse {
            self.land_horse(mob, fallen)?;
        } else if fallen >= safe + 1.0 && !is_light && !mob.species.is_golem() {
            self.harm(mob, (fallen - safe) as i32 as f32, DAMAGE_FALL)?;
        }
        // Only big ones damage farmland.
        const BIG: f32 = 0.512;
        let size = mob.size();
        if fallen > 0.5 && 4.0 * size.half * size.half * size.height > BIG {
            let mut below = mob.motion.spot;
            below.rise(-0.2);
            self.trample(below.cell, fallen.into())?;
        }
        Ok(())
    }

    /// Tells everyone about something that happens to an animal.
    pub(crate) fn tell(&mut self, id: u16, event: u8) {
        self.news.publish(None, |p| {
            p.varint(clientbound::ENTITY_EVENT);
            p.i32(id.into());
            p.u8(event);
        });
    }

    /// Plays a sound for everyone who is near enough.
    pub(crate) fn play(&mut self, sound: i32, from: i32, at: [f64; 3], volume: f32, pitch: f32) {
        (self.news).publish(None, |p| write_sound(p, sound, from, at, volume, pitch));
    }

    /// A random number around 1, as the pitch of a sound.
    pub(crate) fn pitch(&mut self) -> f32 {
        let mut part = || self.random.up_to(1.0);
        1.0 + (part() - part()) * 0.2
    }

    fn speak(&mut self, mob: &mut Mob, is_heard: bool) {
        const PAUSE: i16 = -120;
        const SHORT_PAUSE: i16 = -80;
        let is_monster = mob.species.is_monster();
        mob.silence += 1;
        if mob.silence > 0 && self.random.below(1000) < mob.silence as u32 {
            mob.silence = if is_monster { SHORT_PAUSE } else { PAUSE };
            let voice = self.voice(mob);
            if is_heard && voice != 0 {
                let pitch = self.pitch() + if mob.is_young() { 0.5 } else { 0.0 };
                let at = mob.motion.spot.exact();
                let group = if is_monster { HOSTILE } else { NEUTRAL };
                self.play(voice, group, at, mob.species.traits().loudness, pitch);
            }
        }
    }

    /// Everything about an animal that just takes time.
    fn age(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        mob.guard = mob.guard.saturating_sub(1);
        mob.fright = mob.fright.saturating_sub(1);
        mob.credit = mob.credit.saturating_sub(1);
        self.mob_feels_on(mob)?;
        if mob.species.is_monster() {
            return Ok(());
        }
        mob.love = if mob.age == 0 {
            mob.love.saturating_sub(1)
        } else {
            0
        };
        match mob.age {
            ..0 => mob.set_age(mob.age + 1),
            1.. => mob.age -= 1,
            0 => {}
        }
        if mob.species == Species::Chicken && !mob.is_young() {
            if mob.pause == 0 {
                mob.pause = self.next_egg();
            }
            mob.pause -= 1;
            if mob.pause == 0 {
                let egg = match mob.coat.climate {
                    Climate::Cold => BLUE_EGG,
                    Climate::Temperate => EGG,
                    Climate::Warm => BROWN_EGG,
                };
                let pitch = self.pitch();
                let at = mob.motion.spot.exact();
                self.play(SOUND_CHICKEN_EGG, NEUTRAL, at, 1.0, pitch);
                self.toss(&mob.motion.spot, Stack::new(egg.into(), 1));
            }
        }
        Ok(())
    }

    fn next_egg(&mut self) -> u16 {
        6000 + self.random.below(6000) as u16
    }

    /// Lets an item fall out of an animal.
    pub(crate) fn toss(&mut self, spot: &Spot, stack: Stack) {
        const DELAY: u8 = 10;
        let mut side = || self.random.up_to(0.2) - 0.1;
        let speed = [side(), 0.2, side()];
        let id = self.new_id();
        (self.pile).add(Loose::new(id, stack, spot.exact(), speed, DELAY));
    }

    /// Decides what to do next. This happens in every second tick.
    #[inline(never)]
    fn think(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        let is_busy = match mob.species {
            species if species.is_pet() => self.sits(mob, people) || self.scents(mob),
            species if species.is_golem() => self.watch(mob),
            Species::Fox => self.mind(mob, people)?,
            Species::Goat => mob.plan.deed != Deed::Nothing,
            Species::PolarBear => self.guard(mob, people),
            _ => false,
        };
        if !is_busy && !self.comes_along(mob) {
            self.decide(mob, people)?;
        }

        mob.gaze = match mob.gaze {
            Some((slot, time)) if time > 0 => Some((slot, time - 1)),
            _ => None,
        };
        let is_free = matches!(
            mob.task,
            Task::Nothing
                | Task::Stroll
                | Task::Flee
                | Task::Follow { .. }
                | Task::LookAround { .. }
        );
        if mob.gaze.is_none() && is_free && self.random.below(50) == 0 {
            const MONSTER_SIGHT: f32 = 8.0;
            let sight = if mob.species.is_monster() {
                MONSTER_SIGHT
            } else {
                SIGHT
            };
            let near = nearest(mob, people, sight, |_| true);
            let time = 20 + self.random.below(20) as u8;
            mob.gaze = near.map(|person| (person.slot as u8, time));
            if mob.gaze.is_some() && matches!(mob.task, Task::LookAround { .. }) {
                mob.task = Task::Nothing;
            }
        }
        Ok(())
    }

    /// Goes on with what it does, or with something more important.
    fn decide(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        let goes_on = self.goes_on(mob, people);
        if !goes_on && mob.task != Task::Nothing {
            const CALM: u8 = 50;
            if matches!(mob.task, Task::Come { .. }) {
                mob.calm = CALM;
            }
            if !matches!(mob.task, Task::LookAround { .. }) {
                mob.stop();
            }
            mob.task = Task::Nothing;
        }
        if let Some(task) = self.next_task(mob, people) {
            mob.stop();
            mob.task = task;
            self.start(mob, people)?;
        }
        self.work(mob, people)
    }

    /// Whether an animal can go on with what it does.
    fn goes_on(&self, mob: &Mob, people: &People) -> bool {
        match mob.task {
            Task::Hunt(_) => true,
            Task::Flee | Task::Avoid { .. } | Task::Stroll => mob.is_going(),
            Task::Heel => self.heels(mob, people),
            Task::Court { partner, time } => {
                const LONGEST: u8 = 60;
                let other = self.mobs.get(partner);
                mob.love > 0 && time < LONGEST && other.is_some_and(|m| m.love > 0 && m.fright == 0)
            }
            Task::Come { slot } => {
                let other = nearest(mob, people, TEMPTED, |person| holds_food(mob, person));
                other.is_some_and(|person| person.slot == usize::from(slot))
            }
            Task::Follow { parent } => {
                let away = (self.mobs.get(parent)).filter(|parent| parent.dying == 0);
                let away = away.map(|p| p.motion.spot.square_to(&mob.motion.spot));
                mob.is_young() && away.is_some_and(|away| (9.0..256.0).contains(&away))
            }
            Task::Graze { time } | Task::LookAround { time, .. } => time > 0,
            Task::Nothing | Task::Swim { .. } => false,
        }
    }

    /// Something more important than what an animal does now, if there is anything.
    fn next_task(&mut self, mob: &mut Mob, people: &People) -> Option<Task> {
        let current = mob.task;
        let can = |task: &Task| current.is_below(task);
        if mob.fright > 0 && can(&Task::Flee) && !mob.species.is_monster() {
            return Some(Task::Flee);
        }
        let is_pet = mob.species.is_pet();
        if is_pet && let Some(task) = self.task_of_pet(mob, people) {
            return Some(task);
        }
        let court = Task::Court {
            partner: 0,
            time: 0,
        };
        if mob.love > 0
            && can(&court)
            && let Some(partner) = self.partner_for(mob)
        {
            return Some(Task::Court { partner, time: 0 });
        }
        let is_fox = mob.species == Species::Fox;
        let is_tempted = !is_pet && !is_fox || mob.species == Species::Cat && mob.bond.owner == 0;
        if can(&Task::Come { slot: 0 }) && is_tempted && !mob.is_tied() {
            if mob.calm > 0 {
                mob.calm -= 1;
            } else if let Some(person) =
                nearest(mob, people, TEMPTED, |person| holds_food(mob, person))
            {
                let slot = person.slot as u8;
                return Some(Task::Come { slot });
            }
        }
        let avoid = Task::Avoid { hurries: true };
        let is_rabbit = mob.species == Species::Rabbit;
        if (is_rabbit || is_fox)
            && can(&Task::Follow { parent: 0 })
            && self.scare(mob, people).is_some()
        {
            return Some(avoid);
        }
        if mob.is_young()
            && !mob.species.is_monster()
            && !is_pet
            && !mob.is_tied()
            && !is_rabbit
            && can(&Task::Follow { parent: 0 })
            && let Some(parent) = self.parent_for(mob)
        {
            return Some(Task::Follow { parent });
        }
        // Nobody sees it, and it would only wear out the flash memory.
        const FAR: u16 = 50;
        if mob.idle >= FAR {
            return None;
        }
        const BITE: u8 = 20;
        let graze = Task::Graze { time: BITE };
        if mob.species == Species::Sheep && can(&graze) {
            let chance = if mob.is_young() { 25 } else { 500 };
            if self.random.below(chance) == 0 && self.meal_of(mob).is_some() {
                return Some(graze);
            }
        }
        if can(&Task::Stroll)
            && !mob.is_tied()
            && (mob.hunger > 0 || self.random.below(60) == 0 || self.is_out_of_place(mob))
        {
            return Some(Task::Stroll);
        }
        let way = Turn(0);
        if can(&Task::LookAround { way, time: 0 })
            && mob.gaze.is_none()
            && self.random.below(50) == 0
        {
            let way = Turn(self.random.below(1 << 16) as u16);
            let time = 10 + self.random.below(10) as u8;
            return Some(Task::LookAround { way, time });
        }
        None
    }

    /// Does the first step of a new task.
    pub(crate) fn start(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        let cell = mob.motion.spot.cell;
        match mob.task {
            Task::Flee => {
                if let Some(goal) = self.random_place(cell, 5, 4) {
                    mob.head_for(goal);
                }
            }
            Task::Stroll => {
                let reach = if mob.motion.depth > 0.0 { 15 } else { 10 };
                let species = mob.species;
                let goal = match species {
                    Species::Drowned => self.place_for_drowned(mob),
                    Species::Rabbit | Species::Fox if let Some(at) = self.find_garden(mob)? => {
                        Some(at)
                    }
                    _ => self.random_place(cell, reach, 7),
                };
                if let Some(goal) = goal {
                    mob.head_for(goal);
                }
            }
            Task::Avoid { .. } => {
                if let Some(from) = self.scare(mob, people) {
                    self.back_off(mob, &from, 6.0, 6.0);
                }
            }
            Task::Come { .. } => self.adopt(mob)?,
            Task::Graze { .. } => self.tell(mob.id, event::GRAZES),
            _ => {}
        }
        Ok(())
    }

    /// Goes on with the current task.
    fn work(&mut self, mob: &mut Mob, people: &People) -> Result<(), Failed> {
        match &mut mob.task {
            Task::Court { partner, time } => {
                *time += 1;
                let (partner, time) = (*partner, *time);
                let Some(other) = self.mobs.get(partner) else {
                    return Ok(());
                };
                let spot = other.motion.spot;
                self.approach(mob, &spot);
                const LONG: u8 = 30;
                if time >= LONG && mob.motion.spot.square_to(&spot) < 9.0 {
                    return self.breed(mob, partner);
                }
            }
            Task::Come { slot } => {
                const CLOSE: f32 = 2.5 * 2.5;
                let Some(person) = &people[usize::from(*slot)] else {
                    return Ok(());
                };
                if mob.motion.spot.square_to(&person.spot) < CLOSE {
                    mob.stop();
                } else {
                    self.approach(mob, &person.spot);
                }
            }
            Task::Follow { parent } => {
                if let Some(parent) = self.mobs.get(*parent) {
                    let spot = parent.motion.spot;
                    self.approach(mob, &spot);
                }
            }
            Task::Graze { time } => {
                const BITES: u8 = 2;
                *time = time.saturating_sub(1);
                if *time == BITES {
                    return self.graze(mob);
                }
            }
            Task::LookAround { time, .. } => *time = time.saturating_sub(1),
            Task::Stroll if mob.hunger > 0 && mob.species == Species::Fox => {
                return self.pick_berries(mob);
            }
            Task::Stroll if mob.hunger > 0 => return self.raid(mob),
            Task::Heel => self.heel(mob, people),
            Task::Avoid { .. } => {
                const NEAR: f32 = 7.0 * 7.0;
                let from = self.scare(mob, people);
                let hurries = from.is_some_and(|from| mob.motion.spot.square_to(&from) < NEAR);
                mob.task = Task::Avoid { hurries };
            }
            _ => {}
        }
        Ok(())
    }

    /// Goes to something that may move itself.
    pub(crate) fn approach(&mut self, mob: &mut Mob, to: &Spot) {
        /// The way is only looked for again when there is something to gain.
        const EVERY: u32 = 10;
        let is_due = self.ticks.wrapping_add(mob.id.into()) % EVERY < 2;
        if mob.wish == Nearby::NONE && (mob.next == Nearby::NONE || is_due) {
            mob.head_for(to.cell);
        }
    }

    fn look(&mut self, mob: &mut Mob, people: &People) {
        if mob.poses(pose::SLEEPS | pose::STUCK | pose::POUNCES) {
            return;
        }
        const FAST: f32 = 95.0;
        const QUICK: f32 = 30.0;
        const NORMAL: f32 = 10.0;
        let eyes = mob.eyes();
        let to = |spot: &Spot, height: f32| {
            let [x, y, z] = mob.motion.spot.to(spot);
            Some([x, y + height - eyes, z])
        };
        let person = |slot: u8| people[usize::from(slot)].as_ref();
        let (way, most) = match (mob.task, mob.gaze) {
            (Task::Court { partner, .. }, _) => {
                let partner = self.mobs.get(partner);
                let way = partner.and_then(|other| to(&other.motion.spot, other.eyes()));
                (way, NORMAL)
            }
            (Task::Come { slot }, _) => (person(slot).and_then(|p| to(&p.spot, EYES)), FAST),
            (Task::Hunt(hunt), _) => {
                let prey = self.hunted(people, hunt.slot);
                let way = prey.and_then(|p| to(&p.spot, p.size.height * 0.9));
                (way, QUICK)
            }
            (Task::Heel, _) => {
                let owner = owner_of(mob, people);
                (owner.and_then(|p| to(&p.spot, EYES)), NORMAL)
            }
            (_, Some((slot, _))) => (person(slot).and_then(|p| to(&p.spot, EYES)), NORMAL),
            (Task::LookAround { way, .. }, _) => {
                let [x, z] = way.way();
                (Some([x, 0.0, z]), NORMAL)
            }
            _ => (None, NORMAL),
        };
        mob.look(way, most);
        if matches!(mob.task, Task::Hunt(_)) && !mob.is_going() {
            mob.yaw.turn_to(mob.head, NORMAL);
        }
    }

    /// Looks for a way for the next animal that needs one.
    #[inline(never)]
    fn find_ways(&mut self) {
        let mobs = &mut *self.mobs;
        if mobs.seeker == 0 {
            let Some(i) = (1..=MAX_MOBS)
                .map(|i| (mobs.turn + i) % MAX_MOBS)
                .find(|&i| {
                    (mobs.list[i].as_ref()).is_some_and(|m| m.wish != Nearby::NONE && m.dying == 0)
                })
            else {
                return;
            };
            mobs.turn = i;
            if let Some(mob) = &mobs.list[i]
                && let Some(goal) = mob.wish.to(&mob.motion.spot)
            {
                mobs.seeker = mob.id;
                let start = mob.motion.spot.cell;
                let breaks_doors =
                    mob.gear.breaks_doors && self.clock.difficulty == Difficulty::Hard;
                mobs.search.begin(start, goal, mob.size(), breaks_doors);
            }
        }
        let Progress::Found(route) = mobs.search.go_on(&mut self.world, SEARCH_EFFORT) else {
            return;
        };
        let seeker = core::mem::take(&mut mobs.seeker);
        let mob = mobs.list.iter_mut().flatten().find(|m| m.id == seeker);
        if let Some(mob) = mob
            && mob.wish != Nearby::NONE
        {
            mob.wish = Nearby::NONE;
            mob.take(route);
        }
    }

    /// A place that animals like, somewhere around. Grass is best.
    pub(crate) fn random_place(&mut self, from: Pos, reach: i32, height: i32) -> Option<Pos> {
        const TRIES: u32 = 10;
        let mut other = None;
        for _ in 0..TRIES {
            let mut some = |most: i32| self.random.below(2 * most as u32 + 1) as i32 - most;
            let mut at = Pos {
                x: from.x + some(reach),
                y: from.y + some(height),
                z: from.z + some(reach),
            };
            let world = &mut self.world;
            let is_whole = |footing: Footing| footing.height() >= Footing::FULL;
            if world.footing(at).height() == 0 && !is_whole(world.footing(at.next(Direction::Down)))
            {
                continue; // there is nothing to stand on
            }
            let mut up = 0;
            while is_whole(world.footing(at)) && up <= 2 * height {
                at.y += 1;
                up += 1;
            }
            let here = world.footing(at);
            if is_whole(here) || !matches!(here.matter(), Matter::Plain | Matter::Tuft) {
                continue;
            }
            if world.footing(at.next(Direction::Down)).matter() == Matter::Grass {
                return Some(at);
            }
            other = other.or(Some(at));
        }
        other
    }

    fn partner_for(&self, mob: &Mob) -> Option<u16> {
        const REACH: f32 = 8.0 * 8.0;
        let others = self.mobs.list.iter().flatten();
        let away = |other: &Mob| other.motion.spot.square_to(&mob.motion.spot);
        let fits = others.filter(|other| {
            fit_together(mob, other) && other.love > 0 && other.fright == 0 && other.dying == 0
        });
        let near = fits.map(|other| (away(other), other.id));
        let near = near.filter(|(away, _)| *away < REACH);
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, id)| id)
    }

    fn parent_for(&self, mob: &Mob) -> Option<u16> {
        let others = self.mobs.list.iter().flatten();
        let near = others.filter_map(|other| {
            let [x, y, z] = mob.motion.spot.to(&other.motion.spot);
            let is_near = x.abs() < 8.0 && y.abs() < 4.0 && z.abs() < 8.0;
            let fits = other.species == mob.species && !other.is_young() && other.dying == 0;
            (is_near && fits).then_some((x * x + y * y + z * z, other.id))
        });
        let nearest = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        (nearest.0 >= 9.0).then_some(nearest.1)
    }

    /// Two animals have a young one.
    #[inline(never)]
    fn breed(&mut self, mob: &mut Mob, partner: u16) -> Result<(), Failed> {
        const REST: i16 = 6000;
        let place = self.mobs.index(partner);
        let Some(other) = place.and_then(|i| self.mobs.list[i].as_mut()) else {
            return Ok(());
        };
        for parent in [&mut *mob, &mut *other] {
            parent.love = 0;
            parent.age = REST;
            parent.stop();
            parent.task = Task::Nothing;
        }
        let mut child = mob.record();
        let (other, kind, build) = (other.coat, other.bond.variant, other.build);
        let colours = [mob.coat.colour, other.colour];
        child.coat.colour = match mob.species {
            Species::Rabbit => self.looks_of_kitten(colours, &mob.motion.spot),
            Species::Goat => self.looks_of_kid(colours),
            _ => self.mix(colours),
        };
        if self.random.below(2) == 1 {
            child.coat.climate = other.climate;
            child.bond.variant = kind;
        }
        if mob.species == Species::Horse {
            let looks = [[mob.coat.colour, mob.bond.variant], [other.colour, kind]];
            let mixed = self.mix_horses(looks, [mob.build, build]);
            ([child.coat.colour, child.bond.variant], child.build) = mixed;
        }
        child.become_young();
        if mob.species == Species::Fox {
            child.bond.owner = mob.fan;
        }
        self.tell(mob.id, event::HEARTS);
        let value = 1 + self.random.below(7) as u16;
        self.add_orb(mob.motion.spot, [0.0; 3], value);
        self.note_birth(mob);
        self.adopt(mob)?;
        self.settle(&child).map(|_| ())
    }

    /// Adds a new animal, which is remembered from now on. Returns whether there was space. If
    /// necessary, one that nobody sees goes away until there is space again.
    pub(crate) fn settle(&mut self, record: &Record) -> Result<bool, Failed> {
        const UNSEEN: f32 = 32.0;
        if self.mobs.free().is_none() {
            self.make_room(&self.people(), UNSEEN, |_| true)?;
        }
        let Some(place) = self.mobs.free() else {
            return Ok(false);
        };
        let home = herds::store(&mut self.world.edits, Home::New, record)?;
        if home != Home::New {
            self.add(place, record, home);
        }
        Ok(home != Home::New)
    }

    pub(crate) fn add(&mut self, place: usize, record: &Record, home: Home) {
        let mut mob = Mob::new(self.new_id() as u16, record, home);
        mob.silence = -(self.random.below(120) as i16);
        mob.pause = match mob.species {
            species if species.is_swimmer() => BREATH,
            Species::Horse => 0,
            species if species.is_monster() => 0,
            Species::Fox => 0,
            Species::Goat => 0,
            _ => self.next_egg(),
        };
        if mob.species == Species::Goat {
            mob.rest_from_all(&mut self.random);
        }
        self.mobs.list[place] = Some(mob);
    }

    /// Remembers an animal from now on, because a player has something to do with it.
    pub(crate) fn adopt(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        if !matches!(mob.home, Home::Stored { .. }) && !mob.species.is_monster() {
            mob.home = herds::store(&mut self.world.edits, mob.home, &mob.record())?;
        }
        Ok(())
    }

    /// Stores what has changed about the next animal. Call this now and then.
    pub(crate) fn store_next_mob(&mut self) -> Result<(), Failed> {
        self.mobs.stored = (self.mobs.stored + 1) % MAX_ANIMALS;
        if let Some(mob) = &mut self.mobs.list[self.mobs.stored]
            && mob.dying == 0
            && !matches!(mob.home, Home::Herd { .. })
        {
            mob.home = herds::store(&mut self.world.edits, mob.home, &mob.record())?;
        }
        Ok(())
    }

    /// Where the grass is that a sheep can eat, and whether it eats the ground itself.
    fn meal_of(&mut self, mob: &Mob) -> Option<(Pos, bool)> {
        let at = mob.motion.spot.cell;
        if self.world.footing(at).matter() == Matter::Tuft {
            return Some((at, false));
        }
        let below = at.next(Direction::Down);
        (self.world.footing(below).matter() == Matter::Grass).then_some((below, true))
    }

    fn graze(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        let Some((at, is_ground)) = self.meal_of(mob) else {
            return Ok(());
        };
        if self.clock.mob_griefing {
            let old = self.world.block(at);
            const BLOCK_BREAKS: i32 = 2001;
            self.event(None, BLOCK_BREAKS, at, old.into());
            self.change(at, if is_ground { block::DIRT } else { block::AIR })?;
        }
        mob.grow(60);
        if mob.coat.sheared {
            mob.coat.sheared = false;
            mob.change_looks();
        }
        Ok(())
    }

    /// Keeps animals and players from standing in the same place. Returns how many others are where
    /// this one is.
    fn keep_apart(&mut self, mob: &mut Mob, people: &People) -> usize {
        const PUSH: f32 = 0.05;
        let (spot, own) = (mob.motion.spot, mob.size());
        let mut others = 0;
        let mut push = |to: &Spot, other: Size| {
            // Most are far away, and whole numbers are faster.
            if spot.cell.x.abs_diff(to.cell.x) > 2 || spot.cell.z.abs_diff(to.cell.z) > 2 {
                return None;
            }
            let [x, y, z] = spot.to(to);
            let reach = own.half + other.half;
            let touches = x.abs() < reach && z.abs() < reach && y < own.height && -y < other.height;
            others += usize::from(touches);
            let away = x.abs().max(z.abs());
            if !touches || away < 0.01 {
                return None;
            }
            let long = root(away);
            let force = PUSH / long * (1.0 / long).min(1.0);
            Some([x * force, z * force])
        };
        let mut sum = [0.0; 2];
        let others_here = people.iter().flatten();
        for person in others_here.filter(|person| person.rides != mob.id) {
            if let Some([x, z]) = push(&person.spot, PLAYER) {
                sum = [sum[0] - x, sum[1] - z];
            }
        }
        let living = self.mobs.list.iter_mut().flatten();
        for other in living.filter(|mob| mob.dying == 0) {
            if let Some([x, z]) = push(&other.motion.spot, other.size()) {
                sum = [sum[0] - x, sum[1] - z];
                other.motion.speed[0] += x;
                other.motion.speed[2] += z;
            }
        }
        mob.motion.speed[0] += sum[0];
        mob.motion.speed[2] += sum[1];
        others
    }

    /// Hurts players who stand among too many animals or monsters.
    #[inline(never)]
    fn squeeze(&mut self, people: &People) {
        for person in people.iter().flatten() {
            let touches = |mob: &&Mob| {
                let [x, y, z] = person.spot.to(&mob.motion.spot);
                let (size, reach) = (mob.size(), mob.size().half + PLAYER.half);
                let is_beside = x.abs() < reach && z.abs() < reach;
                mob.dying == 0 && is_beside && y < PLAYER.height && -y < size.height
            };
            if self.mobs.list.iter().flatten().filter(touches).count() >= MOST_TOGETHER {
                self.hurt(person.slot, Cause::Crowd, CROWD_HARM, None);
            }
        }
    }

    /// Checks whether something around an animal hurts it.
    fn check_around(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        const EVERY: u16 = 10;
        if mob.is_safe {
            return Ok(());
        }
        let spot = mob.motion.spot;
        if spot.cell.y < crate::terrain::MIN_Y - 64 {
            return self.harm(mob, 4.0, DAMAGE_OUT_OF_WORLD);
        }
        if mob.motion.in_lava {
            mob.set_fire(300);
            self.harm(mob, 4.0, DAMAGE_LAVA)?;
        }
        let mut worst = None;
        if let Some(at) = mob.motion.harmful_near(&mut self.world, mob.size()) {
            let state = self.world.block(at);
            let is_bush = Block::of(state).default == block::SWEET_BERRY_BUSH;
            if !is_bush || mob.species != Species::Fox {
                worst = Cause::of_block(state);
            }
        }
        if let Some((cause, amount, fire)) = worst {
            mob.set_fire(fire);
            self.harm(mob, amount, cause.number())?;
        }
        if mob.fire > 0 {
            let is_in_water = mob.motion.depth > 0.0 && !mob.motion.in_lava;
            if is_in_water || self.rains_on(spot.cell)? {
                mob.fire = 0;
                mob.change_looks();
            }
        }
        if mob.fire > 0 {
            if mob.fire.is_multiple_of(2 * EVERY) {
                self.harm(mob, 1.0, DAMAGE_ON_FIRE)?;
            }
            mob.fire = mob.fire.saturating_sub(EVERY);
            if mob.fire == 0 {
                mob.change_looks();
            }
        }
        let mut eyes = spot;
        eyes.rise(mob.eyes());
        // Looking up the block itself takes longer, and is rarely necessary.
        let is_stuck = self.world.footing(eyes.cell).height() >= Footing::FULL
            && is_wall(self.world.block(eyes.cell));
        if is_stuck {
            self.harm(mob, 1.0, DAMAGE_IN_WALL)?;
        }
        mob.is_safe = mob.motion.rests() && worst.is_none() && mob.fire == 0 && !is_stuck;
        Ok(())
    }

    pub(crate) fn harm(&mut self, mob: &mut Mob, amount: f32, kind: i32) -> Result<(), Failed> {
        self.wound(mob, amount, kind, None)?;
        // What nobody is to blame for is a good reason to be somewhere else.
        if mob.is_enderman() && mob.dying == 0 && self.random.below(10) > 0 {
            self.vanish(mob);
        }
        Ok(())
    }

    /// Hurts an animal, unless it was hurt as much just before. Returns whether it felt it.
    #[inline(never)]
    pub(crate) fn wound(
        &mut self,
        mob: &mut Mob,
        amount: f32,
        kind: i32,
        by: Option<&Foe>,
    ) -> Result<bool, Failed> {
        const FRIGHT: u8 = 40;
        if mob.dying > 0 {
            return Ok(false);
        }
        if mob.is_enderman() && matches!(kind, DAMAGE_ARROW | DAMAGE_THROWN | DAMAGE_TRIDENT) {
            self.dodge(mob);
            return Ok(false);
        }
        let mut armour = mob.gear.armour();
        if mob.species.is_zombie() {
            armour.points += 2;
        }
        if mob.species == Species::Horse {
            armour = mob.build.armour();
        }
        let amount = match kind {
            _ if armour.points == 0 => amount,
            DAMAGE_DROWN
            | DAMAGE_FALL
            | DAMAGE_INDIRECT_MAGIC
            | DAMAGE_IN_WALL
            | DAMAGE_MAGIC
            | DAMAGE_ON_FIRE
            | DAMAGE_OUT_OF_WORLD
            | DAMAGE_WITHER => amount,
            _ => {
                let (points, toughness) = (armour.points.into(), armour.toughness.into());
                soften(amount, points, toughness, by.map_or(0, |foe| foe.breach))
            }
        };
        let is_fire = matches!(
            kind,
            DAMAGE_CAMPFIRE | DAMAGE_HOT_FLOOR | DAMAGE_IN_FIRE | DAMAGE_LAVA | DAMAGE_ON_FIRE
        );
        if is_fire && mob.effects.has(FIRE_RESISTANCE) {
            return Ok(false);
        }
        let held = match kind {
            DAMAGE_OUT_OF_WORLD => 0,
            _ => mob.effects.level(RESISTANCE).min(5),
        };
        let mut amount = amount * (1.0 - 0.2 * f32::from(held));
        if mob.species == Species::Witch && matches!(kind, DAMAGE_INDIRECT_MAGIC | DAMAGE_MAGIC) {
            // Witches know potions, and their own ones best.
            let is_own = by.is_some_and(|foe| foe.id == i32::from(mob.id));
            amount *= if is_own { 0.0 } else { 0.15 };
        }
        let is_guarded = mob.guard > GUARD / 2;
        let more = if is_guarded {
            amount - mob.last_harm
        } else {
            amount
        };
        // Snowballs don't hurt, but are felt.
        if is_guarded && more <= 0.0 {
            return Ok(false);
        }
        mob.last_harm = amount;
        mob.health -= more;
        mob.love = 0;
        let is_monster = mob.species.is_monster();
        let is_wolf = mob.species == Species::Wolf;
        let is_golem = mob.species.is_golem();
        if !is_monster && !is_golem && !(mob.is_brave() && by.is_some()) {
            mob.fright = FRIGHT;
        }
        mob.bond.waits &= !is_wolf;
        if let Some(foe) = by
            && let Who::Player(name) = &foe.who
        {
            self.join_in(name, mob);
            (mob.credit, mob.fan) = (Mob::CREDIT, mark(name));
        }
        mob.idle = 0;
        if !is_guarded {
            mob.guard = GUARD;
            self.tell_harm(mob.id.into(), kind, by);
            if !matches!(kind, DAMAGE_PLAYER_EXPLOSION | DAMAGE_SPEAR)
                && let Some(away) = by.and_then(|foe| away_from(&foe.at, &mob.motion.spot))
            {
                mob.knock(KNOCK, away);
            }
        }
        if mob.friends > 0 && self.clock.difficulty == Difficulty::Hard {
            self.call_friend(mob, by)?;
        }
        if mob.health > 0.0 {
            if mob.species == Species::IronGolem {
                self.crack(mob, more);
            }
            if mob.species == Species::Horse {
                mob.change_looks(); // its rider sees how healthy it is
                if self.random.below(3) == 0 {
                    mob.rear();
                }
            }
            let is_bear = mob.species == Species::PolarBear;
            if (is_monster || is_wolf || is_bear || mob.species == Species::IronGolem)
                && let Some(foe) = by
            {
                self.provoke(mob, foe.id);
            }
            if mob.species == Species::Squid && by.is_some() {
                self.squirt(mob);
            }
            self.adopt(mob)?;
            return Ok(true);
        }
        mob.dying = 1;
        mob.stop();
        mob.task = Task::Nothing;
        self.tell(mob.id, event::DEATH);
        self.mourn(mob, kind, by);
        if mob.species == Species::Creeper
            && by.is_some_and(|foe| matches!(&foe.who, Who::Monster(other, _) if other.is_archer()))
        {
            const DISCS: [u16; 12] = [
                MUSIC_DISC_13,
                MUSIC_DISC_CAT,
                MUSIC_DISC_BLOCKS,
                MUSIC_DISC_CHIRP,
                MUSIC_DISC_FAR,
                MUSIC_DISC_MALL,
                MUSIC_DISC_MELLOHI,
                MUSIC_DISC_STAL,
                MUSIC_DISC_STRAD,
                MUSIC_DISC_WARD,
                MUSIC_DISC_11,
                MUSIC_DISC_WAIT,
            ];
            let disc = DISCS[self.random.below(DISCS.len() as u32) as usize];
            self.toss(&mob.motion.spot, Stack::one(disc));
        }
        let spoils = self.spoils(by, kind);
        self.leave_things(mob, spoils);
        if mob.credit > 0 {
            let points = self.worth(mob);
            self.award(mob.motion.spot.exact(), points);
            self.note_kill(mob, matches!(kind, DAMAGE_ARROW | DAMAGE_TRIDENT));
        }
        if mob.is_tied() {
            self.untie(mob, true)?;
        }
        let home = core::mem::replace(&mut mob.home, Home::New);
        herds::forget(&mut self.world.edits, home)?;
        Ok(true)
    }

    /// Hurts all animals that a block falls on.
    pub(crate) fn hurt_mobs_in(
        &mut self,
        at: Pos,
        amount: f32,
        cause: Cause,
    ) -> Result<(), Failed> {
        let mut result = Ok(());
        for i in 0..self.mobs.list.len() {
            let is_below = self.mobs.list[i].as_ref().is_some_and(|mob| {
                let [x, y, z] = Spot::on(at).to(&mob.motion.spot);
                let size = mob.size();
                x.abs().max(z.abs()) < 0.5 + size.half && y < 1.0 && y > -size.height
            });
            if is_below {
                let harm = |game: &mut Self, mob: &mut Mob| game.harm(mob, amount, cause.number());
                result = result.and(self.with_mob(i, harm).unwrap_or(Ok(())));
            }
        }
        result
    }

    /// The points that a player gets for the death of an animal or a monster.
    fn worth(&mut self, mob: &Mob) -> u32 {
        const MONSTER: u32 = 5;
        /// 2.5 times as much, but rounded down.
        const YOUNG_ZOMBIE: u32 = 12;
        let mut points = match mob.species {
            species if species.is_zombie() && mob.is_young() => YOUNG_ZOMBIE,
            species if species.is_monster() => MONSTER,
            species if species.is_golem() => 0,
            _ if mob.is_young() => 0,
            _ => 1 + self.random.below(3),
        };
        let items = mob.gear.items();
        for _ in (items.iter()).filter(|&&item| item != 0 && item != NAUTILUS_SHELL) {
            points += 1 + self.random.below(3);
        }
        points
    }

    /// Lets everything drop that a dead animal leaves.
    fn leave_things(&mut self, mob: &Mob, spoils: Spoils) {
        let looting = u32::from(spoils.looting);
        if mob.mouthful() != 0 {
            self.toss(&mob.motion.spot, Stack::one(mob.mouthful()));
        }
        if mob.is_young() && !mob.species.is_monster() {
            return;
        }
        let cooked = |raw: u16, cooked: u16| {
            if mob.burns() || spoils.cooks {
                cooked
            } else {
                raw
            }
        };
        let wool = WHITE_WOOL + u16::from(mob.coat.colour);
        // The least and the most of each.
        let things = match mob.species {
            Species::Chicken => [(FEATHER, 0, 2), (cooked(CHICKEN, COOKED_CHICKEN), 1, 1)],
            Species::Cow => [(LEATHER, 0, 2), (cooked(BEEF, COOKED_BEEF), 1, 3)],
            Species::Pig => [(cooked(PORKCHOP, COOKED_PORKCHOP), 1, 3), (0, 0, 0)],
            Species::Sheep => [
                (cooked(MUTTON, COOKED_MUTTON), 1, 2),
                (wool, 1, i32::from(!mob.coat.sheared)),
            ],
            Species::Wolf | Species::Fox | Species::Goat => [(0, 0, 0); 2],
            Species::Cat => [(STRING, 0, 2), (0, 0, 0)],
            Species::IronGolem => [(POPPY, 0, 2), (IRON_INGOT, 3, 5)],
            Species::SnowGolem => [(SNOWBALL, 0, 15), (0, 0, 0)],
            Species::PolarBear => {
                let fish = match self.random.below(4) {
                    0..3 => cooked(COD, COOKED_COD),
                    _ => cooked(SALMON, COOKED_SALMON),
                };
                [(fish, 0, 2), (0, 0, 0)]
            }
            Species::Horse => [(LEATHER, 0, 2), (0, 0, 0)],
            Species::Rabbit => [(RABBIT_HIDE, 0, 1), (cooked(RABBIT, COOKED_RABBIT), 1, 1)],
            Species::Zombie | Species::Husk => {
                // 2.5 % of all leave one of these, or 3.5 % and one more for each further level.
                let all = [120, 86, 67, 55][looting.min(3) as usize];
                let rare = match self.random.below(all) {
                    _ if mob.credit == 0 => 0,
                    0 => IRON_INGOT,
                    1 => CARROT,
                    2 => cooked(POTATO, BAKED_POTATO),
                    _ => 0,
                };
                [(ROTTEN_FLESH, 0, 2), (rare, 1, 1)]
            }
            Species::Drowned => {
                // In percent.
                let likely = [11, 13, 15, 17][looting.min(3) as usize];
                let is_lucky = mob.credit > 0 && self.random.below(100) < likely;
                [(ROTTEN_FLESH, 0, 2), (COPPER_INGOT, 1, i32::from(is_lucky))]
            }
            Species::Skeleton | Species::Stray | Species::Parched => [(ARROW, 0, 2), (BONE, 0, 2)],
            Species::Creeper => [(GUNPOWDER, 0, 2), (0, 0, 0)],
            Species::Enderman => {
                let carries = item_for(mob.carries).unwrap_or(0) as u16;
                [(ENDER_PEARL, 0, 1), (carries, 1, i32::from(carries != 0))]
            }
            Species::Witch => {
                self.empty_pockets(mob, looting);
                [(0, 0, 0); 2]
            }
            Species::Spider if mob.credit == 0 => [(STRING, 0, 2), (0, 0, 0)],
            Species::Spider => [(STRING, 0, 2), (SPIDER_EYE, -1, 1)],
            Species::Squid => [(INK_SAC, 1, 3), (0, 0, 0)],
            Species::Cod | Species::Salmon => {
                let fish = match mob.species {
                    Species::Cod => cooked(COD, COOKED_COD),
                    _ => cooked(SALMON, COOKED_SALMON),
                };
                let is_rare = self.random.below(20) == 0;
                [(fish, 1, 1), (BONE_MEAL, 1, i32::from(is_rare))]
            }
        };
        for item in mob.gear.items() {
            let often = 85 + 10 * looting;
            let is_found = match item {
                0 => false,
                NAUTILUS_SHELL => true,
                _ => mob.credit > 0 && self.random.below(1000) < often,
            };
            if is_found {
                let used = gear::used(item, &mut self.random);
                self.toss(&mob.motion.spot, used);
            }
        }
        for item in mob.build.items().into_iter().filter(|&item| item != 0) {
            self.toss(&mob.motion.spot, Stack::one(item));
        }
        let chance = match mob.species {
            Species::Rabbit if mob.credit > 0 => 10 + 3 * looting,
            _ => 0,
        };
        if chance > 0 && self.random.below(100) < chance {
            self.toss(&mob.motion.spot, Stack::one(RABBIT_FOOT));
        }
        let tipped = match mob.species {
            Species::Stray => potions::SLOWNESS,
            Species::Parched => potions::WEAKNESS,
            _ => 0,
        };
        let has_arrow = tipped != 0 && mob.credit > 0;
        if has_arrow && (self.random.below(2) == 1 || self.bounty(looting) > 0) {
            let mut arrow = Stack::one(TIPPED_ARROW);
            arrow.damage = tipped;
            self.toss(&mob.motion.spot, arrow);
        }
        // What there is more of with the enchantment Looting.
        let has_more = match mob.species {
            Species::Cat | Species::Cod | Species::Salmon | Species::Wolf => [false; 2],
            Species::IronGolem | Species::SnowGolem => [false; 2],
            Species::Chicken | Species::Cow | Species::Rabbit | Species::Spider => [true; 2],
            species => [true, species.is_archer()],
        };
        for ((item, least, most), has_more) in things.into_iter().zip(has_more) {
            let span = (most - least + 1).max(0) as u32;
            let mut count = least + self.random.below(span) as i32;
            if has_more && item != 0 {
                count += self.bounty(looting);
            }
            if span > 0 && count > 0 {
                self.toss(&mob.motion.spot, Stack::new(item.into(), count));
            }
        }
    }

    /// How much more of something there is with the enchantment Looting.
    pub(crate) fn bounty(&mut self, level: u32) -> i32 {
        match level {
            0 => 0,
            level => (self.random.up_to(level as f32) + 0.5) as i32,
        }
    }

    /// Does something with an animal, which is not in the list meanwhile.
    pub(crate) fn with_mob<T>(
        &mut self,
        i: usize,
        act: impl FnOnce(&mut Self, &mut Mob) -> T,
    ) -> Option<T> {
        let mut mob = self.mobs.list[i].take()?;
        let outer = self.mobs.away.replace(i);
        let result = act(self, &mut mob);
        self.mobs.away = outer;
        self.mobs.list[i] = Some(mob);
        Some(result)
    }

    /// Uses the item in a player's hand on an animal, or lets the player get into a boat.
    pub fn interact(&mut self, slot: usize, id: i32, other_hand: bool) -> Result<(), Failed> {
        if let Some(place) = self.boat_within_reach(slot, id) {
            self.board(slot, place);
            return Ok(());
        }
        let Some(Target::Mob(i)) = self.within_reach(slot, id) else {
            return Ok(());
        };
        let treat = |game: &mut Self, mob: &mut Mob| game.treat(slot, other_hand, mob);
        self.with_mob(i, treat).unwrap_or(Ok(()))
    }

    fn treat(&mut self, slot: usize, other_hand: bool, mob: &mut Mob) -> Result<(), Failed> {
        const EATING: f32 = 1.0;
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let hand = player.inventory.hand(other_hand);
        let item = player.inventory.get(hand).item;
        let survival = player.mode == Mode::Survival;
        let fan = mark(&player.name);
        let at = mob.motion.spot.exact();
        let mut leftover = None;
        if self.name_or_tie(slot, other_hand, mob)? {
            return Ok(());
        }
        if mob.species.is_swimmer() {
            self.scoop(slot, hand, mob);
        }
        if mob.species == Species::Creeper && matches!(item, FLINT_AND_STEEL | FIRE_CHARGE) {
            self.hear_lighter(slot, item, mob.motion.spot.cell);
            self.use_lighter(slot, hand, item);
            mob.swell |= LIT;
        }
        if !Species::ANIMALS.contains(&mob.species) {
            return Ok(());
        }
        if mob.species.is_pet() && self.command(slot, other_hand, mob)? {
            return Ok(());
        }
        if mob.species.is_golem() {
            return self.tend(slot, hand, mob);
        }
        if mob.species == Species::Horse && self.groom(slot, other_hand, mob)? {
            return Ok(());
        }
        let gives_milk = matches!(mob.species, Species::Cow | Species::Goat) && !mob.is_young();
        if item == BUCKET && gives_milk {
            let sound = match mob.species {
                Species::Goat => mob.bleat(SOUND_GOAT_MILK),
                _ => SOUND_COW_MILK,
            };
            self.play(sound, PLAYERS, at, 1.0, 1.0);
            if !survival {
                self.with_inventory(slot, |i, _| {
                    i.add(&mut Stack::new(MILK_BUCKET.into(), 1));
                });
            }
            leftover = Some(MILK_BUCKET);
        } else if item == SHEARS && mob.species == Species::Sheep {
            if mob.is_young() || mob.coat.sheared {
                return Ok(());
            }
            self.play(SOUND_SHEEP_SHEAR, PLAYERS, at, 1.0, 1.0);
            mob.coat.sheared = true;
            mob.change_looks();
            let mut from = mob.motion.spot;
            from.rise(1.0);
            let wool = WHITE_WOOL + u16::from(mob.coat.colour);
            for _ in 0..1 + self.random.below(3) {
                self.toss(&from, Stack::new(wool.into(), 1));
            }
            if survival {
                self.wear(slot, hand, 1);
            }
            self.adopt(mob)?;
            return self.remember(mob);
        } else if (WHITE_DYE..=BLACK_DYE).contains(&item) && mob.species == Species::Sheep {
            let colour = (item - WHITE_DYE) as u8;
            if mob.coat.sheared || mob.coat.colour == colour {
                return Ok(());
            }
            mob.coat.colour = colour;
            mob.change_looks();
        } else if Species::from_egg(item) == Some(mob.species) {
            let mut child = mob.record();
            if mob.species == Species::Horse {
                let looks = [[mob.coat.colour, mob.bond.variant]; 2];
                let mixed = self.mix_horses(looks, [mob.build; 2]);
                ([child.coat.colour, child.bond.variant], child.build) = mixed;
            }
            if mob.species == Species::Goat {
                child.coat.colour = self.looks_of_kid([mob.coat.colour; 2]);
            }
            child.become_young();
            if mob.species == Species::Fox {
                child.bond.owner = fan;
            }
            if !self.settle_for(slot, &child)? {
                return Ok(());
            }
        } else if mob.eats(item) {
            if !mob.wants_food() {
                return Ok(());
            } else if mob.is_young() {
                // A tenth of the time that is left.
                mob.grow(-mob.age / 200);
            } else {
                mob.fall_in_love(fan);
                self.tell(mob.id, event::HEARTS);
            }
            match mob.species {
                Species::Pig => self.play(SOUND_PIG_EAT, NEUTRAL, at, EATING, 1.0),
                Species::Fox => self.play(SOUND_FOX_EAT, NEUTRAL, at, 1.0, 1.0),
                Species::Goat => {
                    let pitch = 0.8 + self.random.up_to(0.4);
                    self.play(mob.bleat(SOUND_GOAT_EAT), NEUTRAL, at, 1.0, pitch);
                }
                _ => {}
            }
        } else {
            return Ok(());
        }
        if survival {
            let eaten = Item::of(item).food.as_ref().map_or(0, |food| food.leftover);
            let leftover = Stack::one(leftover.unwrap_or(eaten));
            self.with_inventory(slot, |i, thrown| i.use_up(hand, leftover, thrown));
        }
        if leftover.is_none() {
            self.adopt(mob)?;
            self.remember(mob)?;
        }
        Ok(())
    }

    /// Stores something that has changed about an animal right away.
    pub(crate) fn remember(&mut self, mob: &mut Mob) -> Result<(), Failed> {
        mob.home = herds::store(&mut self.world.edits, mob.home, &mob.record())?;
        Ok(())
    }

    /// Like [`Self::settle`], but tells a player if there was no space.
    fn settle_for(&mut self, slot: usize, record: &Record) -> Result<bool, Failed> {
        let has_space = self.settle(record)?;
        if !has_space && let Some(player) = &mut self.players[slot] {
            player.hint = Some("There are as many animals as the server can handle");
        }
        Ok(has_space)
    }

    /// Lets an animal come out of a player's spawn egg. Returns whether there was space for it.
    pub(crate) fn hatch(&mut self, slot: usize, species: Species, at: Pos) -> Result<bool, Failed> {
        if species.is_monster() {
            let place = self
                .mobs
                .free_for_monster()
                .filter(|_| !self.clock.difficulty.is_peaceful());
            if let Some(place) = place {
                self.add_monster(place, species, at);
            } else if let Some(player) = &mut self.players[slot] {
                player.hint = Some(match self.clock.difficulty.is_peaceful() {
                    true => "Monsters disappear at once in a peaceful world",
                    false => "There are too many monsters around already",
                });
            }
            return Ok(place.is_some());
        }
        if species.is_swimmer() {
            return Ok(self.release_swimmer(slot, species, at));
        }
        let kind = self.world.terrain.column(at.x, at.z).kind;
        let mut animal = new_animal(species, kind, Spot::on(at), &mut self.random);
        animal.age = 0;
        self.settle_for(slot, &animal)
    }

    /// Lets a chick come out of an egg, at the first of two places where there is space for it.
    pub(crate) fn hatch_chick(
        &mut self,
        climate: Climate,
        places: [Spot; 2],
    ) -> Result<(), Failed> {
        const CHICK: Size = size(0.2, 0.35);
        let is_free = |spot: &Spot| Motion::new(*spot).has_space(&mut self.world, CHICK);
        let Some(spot) = places.into_iter().find(is_free) else {
            return Ok(());
        };
        let land = self.world.terrain.column(spot.cell.x, spot.cell.z).kind;
        let mut chick = new_animal(Species::Chicken, land, spot, &mut self.random);
        (chick.age, chick.coat.climate) = (NEW_BORN, climate);
        self.settle(&chick).map(|_| ())
    }

    /// Lets animals come and go where players do.
    #[inline(never)]
    fn bring_animals(&mut self, people: &People) -> Result<(), Failed> {
        /// How often there are new animals in places where many are gone.
        const RENEWED: u32 = 400;
        for (slot, player) in self.players.iter().enumerate() {
            let region = player.as_ref().map(|p| region_of(Spot::new(p.at).cell));
            self.mobs.near.follow(slot, region);
        }
        let turn = self.ticks as usize % MAX_ANIMALS;
        if let Some(mob) = &self.mobs.list[turn]
            && !self.mobs.near.covers(region_of(mob.motion.spot.cell))
            && (mob.bond.waits || owner_of(mob, people).is_none())
        {
            self.let_go(turn)?;
        }
        if self.ticks.is_multiple_of(RENEWED) {
            self.renew(people)?;
        }
        self.mobs.pause = self.mobs.pause.saturating_sub(1);
        if self.mobs.pause > 0 {
            return Ok(());
        }
        let Some(region) = self.mobs.near.missing() else {
            return Ok(());
        };
        let middle = Spot::on(Pos {
            x: region.0 * herds::REGION + herds::REGION / 2,
            y: 64,
            z: region.1 * herds::REGION + herds::REGION / 2,
        });
        let owner = owner(people, &middle);
        if self.mobs.visit.region != region {
            self.mobs.visit = Visit {
                region,
                next: 0,
                is_full: false,
            };
        }
        /// More would take too long.
        const AT_ONCE: usize = 4;
        for _ in 0..AT_ONCE {
            let next = self.mobs.visit.next.into();
            let Some((number, home, mut record)) = self.next_missing(region, next)? else {
                if self.mobs.visit.is_full {
                    // Perhaps there is space later, when the player has gone somewhere else.
                    const PAUSE: u8 = 20;
                    self.mobs.pause = PAUSE;
                } else {
                    self.mobs.near.set(region, true);
                }
                (self.mobs.visit.next, self.mobs.visit.is_full) = (0, false);
                break;
            };
            self.mobs.visit.next = number as u8 + 1;
            if matches!(home, Home::Herd { .. }) {
                self.lift(&mut record.spot);
            }
            self.mobs.visit.is_full |= !self.bring(people, owner, home, &record)?;
        }
        Ok(())
    }

    /// The next animal of a region that isn't there. This is a function of its own, because all that
    /// is known about a region takes a lot of the stack.
    #[inline(never)]
    fn next_missing(
        &mut self,
        region: Chunk,
        from: usize,
    ) -> Result<Option<(usize, Home, Record)>, Failed> {
        let known = Region::load(&mut self.world.edits, region)?;
        let is_there = |home| self.mobs.animals().any(|mob| mob.home == home);
        Ok(known.next_missing(&self.world.terrain, from, is_there))
    }

    /// Adds an animal that lives near a player. Returns whether there was space for it.
    fn bring(
        &mut self,
        people: &People,
        owner: Option<usize>,
        home: Home,
        record: &Record,
    ) -> Result<bool, Failed> {
        let record = &Record {
            tag: herds::tag_of(&mut self.world.edits, home)?,
            ..*record
        };
        // Pets and golems always get a place, and never lose it to others.
        let is_pet = record.is_kept();
        let is_full = self.herd_of(people, owner) >= self.mobs.limit / self.online().max(1);
        if is_full && !is_pet {
            return Ok(false);
        }
        if self.mobs.free().is_none() {
            // Someone else has more than their share.
            self.make_room(people, 0.0, |mob| {
                is_pet || self::owner(people, &mob.motion.spot) != owner
            })?;
        }
        let Some(place) = self.mobs.free() else {
            return Ok(false);
        };
        self.add(place, record, home);
        Ok(true)
    }

    /// Lets the animal go that is furthest away from all players, if it is at least this far away.
    fn make_room(
        &mut self,
        people: &People,
        least: f32,
        may_go: impl Fn(&Mob) -> bool,
    ) -> Result<(), Failed> {
        let away = |mob: &Mob| {
            let away = people.iter().flatten();
            let away = away.map(|person| person.spot.square_to(&mob.motion.spot));
            away.fold(f32::MAX, f32::min)
        };
        let mobs = (0..).zip(&self.mobs.list[..MAX_ANIMALS]);
        let mobs = mobs.filter_map(|(i, mob)| Some((i, mob.as_ref()?)));
        let others = mobs.filter(|(_, mob)| !mob.record().is_kept() && may_go(mob));
        let others = others.map(|(i, mob)| (away(mob), i));
        let furthest = others.max_by(|a, b| a.0.total_cmp(&b.0));
        match furthest.filter(|(away, _)| *away >= least * least) {
            Some((_, i)) => self.let_go(i),
            None => Ok(()),
        }
    }

    /// How many animals a player has around them.
    fn herd_of(&self, people: &People, player: Option<usize>) -> usize {
        let mobs = self.mobs.animals();
        let mobs = mobs.filter(|mob| !mob.species.is_swimmer());
        mobs.filter(|mob| owner(people, &mob.motion.spot) == player)
            .count()
    }

    /// Moves a place up until it is free, if something was built there.
    fn lift(&mut self, spot: &mut Spot) {
        const MOST: i32 = 32;
        for _ in 0..MOST {
            let above = spot.cell.next(Direction::Up);
            if [spot.cell, above].map(|at| self.world.footing(at).height()) == [0, 0] {
                return;
            }
            spot.cell = above;
        }
    }

    /// Stores an animal and takes it out of the list. It comes back when a player is near its home.
    fn let_go(&mut self, i: usize) -> Result<(), Failed> {
        let Some(mob) = self.mobs.list[i].take() else {
            return Ok(());
        };
        let (mut home, mut result) = (mob.home, Ok(()));
        if mob.dying == 0 && !matches!(home, Home::Herd { .. }) {
            match herds::store(&mut self.world.edits, home, &mob.record()) {
                Ok(new) => home = new,
                Err(failed) => result = Err(failed),
            }
        }
        if let Some(region) = home.region() {
            self.mobs.near.set(region, false);
        }
        result
    }

    /// Lets a few new animals appear if there are hardly any left around a player.
    #[inline(never)]
    fn renew(&mut self, people: &People) -> Result<(), Failed> {
        const FEW: usize = 10;
        const NEAREST: f32 = 24.0 * 24.0;
        const REACH: u32 = 80;
        const LIGHT: u8 = 9;
        let Some(person) = people[self.random.below(MAX_PLAYERS as u32) as usize] else {
            return Ok(());
        };
        if self.herd_of(people, Some(person.slot)) >= FEW || self.mobs.free().is_none() {
            return Ok(());
        }
        let mut side = || self.random.below(2 * REACH) as i32 - REACH as i32;
        let (x, z) = (person.spot.cell.x + side(), person.spot.cell.z + side());
        let column = self.world.terrain.column(x, z);
        let Some(species) = species_in(column.kind, &mut self.random) else {
            return Ok(());
        };
        let middle = Pos {
            x,
            y: i32::from(column.ground) + 1,
            z,
        };
        for i in 0..herds::size(species, &mut self.random) {
            let Some(at) = self.random_place(middle, 5, 2) else {
                continue;
            };
            let spot = Spot::on(at);
            let is_far = people
                .iter()
                .flatten()
                .all(|p| p.spot.square_to(&spot) > NEAREST);
            let is_home = lives_on(species, self.world.block(at.next(Direction::Down)));
            if is_far && is_home && self.world.is_lit(at, LIGHT)? {
                let mut animal = new_animal(species, column.kind, spot, &mut self.random);
                foxes::take_place(&mut animal, i);
                if !self.settle(&animal)? {
                    break;
                }
            }
        }
        Ok(())
    }
}

/// The player who is nearest to a place.
pub(crate) fn owner(people: &People, place: &Spot) -> Option<usize> {
    let away = |person: &Person| {
        let [x, _, z] = place.to(&person.spot);
        x * x + z * z
    };
    let people = people.iter().flatten();
    let nearest = people.min_by(|a, b| away(a).total_cmp(&away(b)));
    nearest.map(|person| person.slot)
}

/// How far animals notice food.
const TEMPTED: f32 = 10.0;

pub(crate) fn holds_food(mob: &Mob, person: &Person) -> bool {
    person.hands.iter().any(|&item| mob.eats(item))
}

/// The nearest player of some kind, up to a distance.
pub(crate) fn nearest<'a>(
    mob: &Mob,
    people: &'a People,
    reach: f32,
    is_right: impl Fn(&Person) -> bool,
) -> Option<&'a Person> {
    let away = |person: &Person| mob.motion.spot.square_to(&person.spot);
    let near = people.iter().flatten();
    let near = near.filter(|person| away(person) < reach * reach && is_right(person));
    near.min_by(|a, b| away(a).total_cmp(&away(b)))
}

impl Mob {
    pub(crate) fn set_fire(&mut self, ticks: u16) {
        if ticks > self.fire {
            if self.fire == 0 {
                self.change_looks();
            }
            self.fire = ticks;
            self.is_safe = false;
        }
    }
}

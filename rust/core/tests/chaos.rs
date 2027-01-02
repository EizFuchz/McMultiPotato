//! Four players who do anything at any time: use any item on anything, click around in windows,
//! give commands, die, and join again. Nothing may crash, clients have to see what is there, and
//! everything that is stored has to come back after a restart.
//!
//! `CHAOS_SEED` and `CHAOS_TICKS` in the environment choose a longer or another run.

mod common;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::look,
};
use mc_core::{
    blocks::{Block, FALSE, Pos, Property, flags},
    bytes::{Put, Reader},
    enchantments::{self, Enchantment},
    extras::Extra,
    game::MAX_PLAYERS,
    generated::{
        blocks::ITEMS,
        ids::{
            item::*,
            packet::play::{clientbound, serverbound as sb},
            registry::ENTITY_LIGHTNING_BOLT,
        },
    },
    herds::Species,
    inventory::Stack,
    leads::End,
    mining::Random,
    ornaments::{Kind, MAX_ORNAMENTS, Ornament},
};

type At = (i32, i32, i32);

const START_DIGGING: i32 = 0;
const FINISH: i32 = 3;
const RELEASE: i32 = 6;
const STAB: i32 = 8;

/// Items that do a lot. The others get their turn too, but less often.
const BUSY: &[u16] = &[
    TNT,
    FLINT_AND_STEEL,
    ITEM_FRAME,
    GLOW_ITEM_FRAME,
    PAINTING,
    ARMOR_STAND,
    JUKEBOX,
    MUSIC_DISC_CAT,
    CHISELED_BOOKSHELF,
    BOOK,
    DECORATED_POT,
    LEAD,
    OAK_FENCE,
    WATER_BUCKET,
    LAVA_BUCKET,
    BUCKET,
    BONE_MEAL,
    BOW,
    ARROW,
    SHIELD,
    FISHING_ROD,
    EGG,
    SNOWBALL,
    ENDER_PEARL,
    POTION,
    SPLASH_POTION,
    LINGERING_POTION,
    SAND,
    GRAVEL,
    ANVIL,
    SCAFFOLDING,
    OAK_BOAT,
    OAK_DOOR,
    RED_BED,
    CHEST,
    BARREL,
    FURNACE,
    CRAFTING_TABLE,
    BREWING_STAND,
    STONECUTTER,
    SMITHING_TABLE,
    GRINDSTONE,
    CAMPFIRE,
    OAK_SIGN,
    OAK_HANGING_SIGN,
    OAK_SAPLING,
    WHEAT_SEEDS,
    SUGAR_CANE,
    KELP,
    CACTUS,
    BONE,
    COD,
    WHEAT,
    BEEF,
    MILK_BUCKET,
    SHEARS,
    HONEYCOMB,
    GLOW_INK_SAC,
    RED_DYE,
    NETHERITE_SPEAR,
    IRON_SPEAR,
    NETHERITE_AXE,
    DIAMOND_HOE,
    IRON_SHOVEL,
    DIAMOND_PICKAXE,
    LIGHTNING_ROD,
    COPPER_BLOCK,
    TARGET,
    FIRE_CHARGE,
    EXPERIENCE_BOTTLE,
    GOLDEN_APPLE,
    OAK_LEAVES,
    POINTED_DRIPSTONE,
    LILY_PAD,
    TURTLE_EGG,
    CREEPER_SPAWN_EGG,
    SKELETON_SPAWN_EGG,
    ZOMBIE_SPAWN_EGG,
    SPIDER_SPAWN_EGG,
    WOLF_SPAWN_EGG,
    CAT_SPAWN_EGG,
    COW_SPAWN_EGG,
    SHEEP_SPAWN_EGG,
    CHICKEN_SPAWN_EGG,
    PIG_SPAWN_EGG,
    SQUID_SPAWN_EGG,
    COD_SPAWN_EGG,
    DROWNED_SPAWN_EGG,
    HUSK_SPAWN_EGG,
    ENDERMAN_SPAWN_EGG,
    WITCH_SPAWN_EGG,
    HOPPER,
    STRAY_SPAWN_EGG,
    IRON_GOLEM_SPAWN_EGG,
    SNOW_GOLEM_SPAWN_EGG,
    HORSE_SPAWN_EGG,
    RABBIT_SPAWN_EGG,
    FOX_SPAWN_EGG,
    GOAT_SPAWN_EGG,
    GOAT_HORN,
    SWEET_BERRIES,
    CARROT,
    SADDLE,
    GOLDEN_HORSE_ARMOR,
    SUGAR,
    CARVED_PUMPKIN,
    IRON_INGOT,
    ENCHANTING_TABLE,
    BOOKSHELF,
    LAPIS_LAZULI,
    ENCHANTED_BOOK,
];

const COMMANDS: &[&str] = &[
    "gamemode survival",
    "gamemode survival",
    "gamemode creative",
    "time set day",
    "time set night",
    "time add 1d",
    "weather thunder",
    "weather rain",
    "weather clear",
    "difficulty hard",
    "difficulty easy",
    "difficulty normal",
    "difficulty peaceful",
    "gamerule mob_griefing true",
    "gamerule mob_griefing false",
    "gamerule creeper_confetti true",
    "gamerule creeper_confetti false",
    "gamerule keep_inventory true",
    "gamerule keep_inventory false",
    "gamerule locator_bar false",
    "gamerule locator_bar true",
    "effect give @s speed 10 250",
    "effect give @s wither 5",
    "effect give @s levitation 5 3",
    "effect give @s invisibility",
    "effect give @s instant_damage 1 1",
    "effect clear",
    "xp add @s 1000 levels",
    "xp add @s -30",
    "enchant @s sharpness 3",
    "enchant @s unbreaking 3",
    "enchant @s mending",
    "enchant @s nonsense 300",
    "kill",
    "seed",
    "whitelist list",
    "tp Tester_2",
    "tp ~ ~30 ~",
    "tp ~10 ~ ~-3",
    "tp 29999999 100 -29999999",
    "nonsense \u{1F600}",
    "",
];

struct Player {
    client: TestClient,
    at: [f64; 3],
    /// What the player is about to do.
    plan: VecDeque<Step>,
}

/// A part of something that needs several steps in the right order.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// Takes something into the main hand, which works in every mode.
    Hold(u16),
    /// Goes next to an animal, a monster, a boat or an armour stand.
    GoTo(i32),
    Touch(i32),
    /// The same, at some place between the feet and the head.
    TouchPart(i32),
    Hit(i32),
    /// Uses the item while looking up or down.
    Use(f32),
    UseOn(At),
    /// The same on a side of a block.
    UseSide(At, i32),
    /// One of the other actions, such as letting go of a bow.
    Do(i32),
    Run,
    /// Falls nearly to the ground.
    Fall,
    Steer,
    /// Tells what someone on a horse wants: to jump or to see its window.
    Order(i32),
    Sneak(bool),
    /// Clicks on something in the open window.
    Click,
    /// Takes a name tag with a name.
    Label(&'static str),
    /// Gets many levels, and special things into the hotbar.
    Stock,
    /// Puts on enchanted armour, and takes something enchanted into the hand.
    Arm(u16),
    /// Digs at a place.
    Dig(i32, At),
    /// Clicks with shift on a slot of the open window.
    Move(i16),
    /// Presses a button in the open window.
    Press(i32),
    /// Types a name at an anvil.
    Rename(&'static str),
    /// Types a command.
    Say(&'static str),
    Wait,
}

struct Chaos {
    flash: Ram,
    game: SharedGame,
    players: Vec<Player>,
    random: Random,
    now: u64,
    /// The last things that were done, for whoever looks for the reason of a crash.
    last: VecDeque<String>,
    /// Whether nobody does anything, because everyone compares what they see.
    is_still: bool,
}

impl Drop for Chaos {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("{:#?}", self.last);
        }
    }
}

fn pack((x, y, z): At) -> i64 {
    (i64::from(x) & 0x3FF_FFFF) << 38 | (i64::from(z) & 0x3FF_FFFF) << 12 | i64::from(y) & 0xFFF
}

impl Chaos {
    fn new(seed: u32) -> Self {
        let flash = Ram::new();
        let game = start_with_animals(&flash);
        let mut all = Self {
            flash,
            game,
            players: Vec::new(),
            random: Random::new(seed << 1),
            now: 0,
            last: VecDeque::new(),
            is_still: false,
        };
        (0..MAX_PLAYERS).for_each(|i| all.join(i));
        all
    }

    fn join(&mut self, number: usize) {
        let mut client = TestClient::on(&self.game, &format!("Tester_{}", number + 1));
        client.now = self.now;
        let (_, first) = client.join();
        client.collect_chunks(first);
        let at = self.place_of(number);
        let player = Player {
            client,
            at,
            plan: VecDeque::new(),
        };
        self.players.insert(number, player);
    }

    fn place_of(&self, number: usize) -> [f64; 3] {
        let game = self.game.borrow();
        let name = format!("Tester_{}", number + 1);
        let mut players = game.players.iter().flatten();
        players.find(|p| p.name.as_str() == name).unwrap().at
    }

    fn note(&mut self, what: String) {
        if self.last.len() == 30 {
            self.last.pop_front();
        }
        self.last.push_back(format!("{}: {what}", self.now / 50));
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.random.below(all.len() as u32) as usize]
    }

    fn item(&mut self) -> u16 {
        if self.random.below(3) > 0 {
            self.one_of(BUSY)
        } else {
            1 + self.random.below(ITEMS.len() as u32 - 1) as u16
        }
    }

    /// A block near a player, mostly one that isn't air.
    fn block_near(&mut self, number: usize) -> At {
        let [x, y, z] = self.players[number].at.map(|c| c.floor() as i32);
        let mut at = (x, y, z);
        for _ in 0..8 {
            let mut near =
                |c: i32, far: i32| c - far + self.random.below(2 * far as u32 + 1) as i32;
            at = (near(x, 4), near(y, 3), near(z, 4));
            if look(&self.game, at) != 0 {
                break;
            }
        }
        at
    }

    fn entity(&mut self) -> i32 {
        let ids: Vec<i32> = {
            let game = self.game.borrow();
            let mobs = game.mobs.list().iter().flatten().map(|m| m.id.into());
            let boats = game.boats.list().iter().flatten().map(|b| b.id.into());
            let players = game.players.iter().flatten().map(|p| p.id);
            let places = 0..game.ornaments.list().count() as i32 + 2;
            mobs.chain(boats)
                .chain(players)
                .chain(places.map(|place| i32::from(u16::MAX) - place))
                .chain([0, 70_000])
                .collect()
        };
        self.one_of(&ids)
    }

    /// Something to do that needs several steps.
    fn plan(&mut self, number: usize) -> Vec<Step> {
        use Step::*;
        let creature = self.entity();
        let boat = self
            .game
            .borrow()
            .boats
            .list()
            .iter()
            .flatten()
            .next()
            .map(|b| b.id);
        let boat = boat.map_or(0, i32::from);
        let ground = self.block_near(number);
        let (species, food) = self.one_of(&[
            (Species::Wolf, BONE),
            (Species::Wolf, BEEF),
            (Species::Cat, COD),
            (Species::Cow, WHEAT),
            (Species::Sheep, WHEAT),
            (Species::Pig, CARROT),
            (Species::Chicken, WHEAT_SEEDS),
            (Species::Rabbit, CARROT),
            (Species::Fox, SWEET_BERRIES),
            (Species::Goat, WHEAT),
            (Species::Goat, BUCKET),
        ]);
        let feed: Vec<Step> = {
            let game = self.game.borrow();
            let all = game.mobs.list().iter().flatten();
            let animals = all.filter(|mob| mob.species == species).take(3);
            let feed = animals.map(|mob| [GoTo(mob.id.into()), Touch(mob.id.into())]);
            [Hold(food)].into_iter().chain(feed.flatten()).collect()
        };
        let wait = self.random.below(60) as usize;
        let horse = {
            let game = self.game.borrow();
            let mut all = game.mobs.list().iter().flatten();
            let horse = all.find(|mob| mob.species == Species::Horse);
            horse.map(|mob| mob.id.into())
        };
        match self.random.below(27) {
            26 => {
                // Something that bone meal lets grow or spread, and maybe something in its way.
                let (x, y, z) = ground;
                let (soil, plant) = self.one_of(&[
                    (MOSS_BLOCK, None),
                    (PALE_MOSS_BLOCK, None),
                    (CRIMSON_NYLIUM, None),
                    (WARPED_NYLIUM, None),
                    (CRIMSON_NYLIUM, Some(CRIMSON_FUNGUS)),
                    (WARPED_NYLIUM, Some(WARPED_FUNGUS)),
                    (GRASS_BLOCK, Some(BAMBOO)),
                    (CLAY, Some(SMALL_DRIPLEAF)),
                    (CLAY, Some(BIG_DRIPLEAF)),
                    (NETHERRACK, Some(TWISTING_VINES)),
                    (GRASS_BLOCK, Some(SUNFLOWER)),
                    (GRASS_BLOCK, Some(WILDFLOWERS)),
                    (GRASS_BLOCK, Some(FIREFLY_BUSH)),
                    (SAND, Some(SHORT_DRY_GRASS)),
                    (FARMLAND, Some(PITCHER_POD)),
                    (FARMLAND, Some(TORCHFLOWER_SEEDS)),
                    (OAK_LOG, Some(PALE_HANGING_MOSS)),
                    (MANGROVE_LEAVES, None),
                    (ROOTED_DIRT, None),
                ]);
                let way = self.one_of(&[STONE, WATER_BUCKET, GLASS, TORCH]);
                let fed = match plant {
                    Some(_) => (x, y + 2, z),
                    None => (x, y + 1, z),
                };
                let end = match self.random.below(3) {
                    0 => [Dig(START_DIGGING, fed), Dig(FINISH, fed)],
                    1 => [Dig(START_DIGGING, ground), Dig(FINISH, ground)],
                    _ => [Hold(way), UseOn(fed)],
                };
                [
                    &[Hold(soil), UseOn(ground), Hold(plant.unwrap_or(0))][..],
                    &[UseOn((x, y + 1, z)), Hold(BONE_MEAL)],
                    &[UseOn(fed); 6],
                    &vec![Wait; wait],
                    &end,
                    &[Hold(BONE_MEAL), UseOn(fed), UseOn((x, y + 3, z))],
                ]
                .concat()
            }
            25 => {
                // Something that gives signals, and things around that listen.
                let (x, y, z) = ground;
                let source = self.one_of(&[
                    LEVER,
                    OAK_BUTTON,
                    STONE_BUTTON,
                    OAK_PRESSURE_PLATE,
                    STONE_PRESSURE_PLATE,
                    HEAVY_WEIGHTED_PRESSURE_PLATE,
                    REDSTONE_TORCH,
                    REDSTONE_BLOCK,
                    TARGET,
                ]);
                let [one, other, more] = [(); 3].map(|()| {
                    self.one_of(&[
                        IRON_DOOR,
                        OAK_DOOR,
                        OAK_TRAPDOOR,
                        OAK_FENCE_GATE,
                        REDSTONE_LAMP,
                        COPPER_BULB,
                        BELL,
                        NOTE_BLOCK,
                        HOPPER,
                        TNT,
                    ])
                });
                let at = (x, y + 1, z);
                let egg = self.one_of(&[COW_SPAWN_EGG, CHICKEN_SPAWN_EGG, ZOMBIE_SPAWN_EGG]);
                let press = self.one_of(&[
                    [Hold(0), UseOn(at), Wait],
                    [Hold(egg), UseOn(at), Wait],
                    [Hold(SNOWBALL), Use(40.0), Use(60.0)],
                    [Hold(BOW), Use(50.0), Do(6)],
                ]);
                let end = match self.random.below(4) {
                    0 => [Dig(START_DIGGING, at), Dig(FINISH, at), Wait],
                    1 => [Hold(TNT), UseOn((x + 1, y, z + 1)), Wait],
                    2 => [Dig(START_DIGGING, ground), Dig(FINISH, ground), Wait],
                    _ => [Hold(STONE), UseSide(at, 3), Wait],
                };
                [
                    &[Hold(one), UseOn((x + 1, y, z)), Hold(source), UseOn(ground)][..],
                    &[
                        Hold(other),
                        UseOn((x, y, z + 1)),
                        Hold(more),
                        UseOn((x - 1, y, z)),
                    ],
                    &press,
                    &vec![Wait; wait / 2],
                    &press,
                    &end,
                    &vec![Wait; wait],
                ]
                .concat()
            }
            24 => {
                // Animals on leads, a fence to tie them to, and names for them.
                let (x, y, z) = ground;
                let post = (x, y + 1, z);
                let eggs = [
                    COW_SPAWN_EGG,
                    WOLF_SPAWN_EGG,
                    CAT_SPAWN_EGG,
                    HORSE_SPAWN_EGG,
                    FOX_SPAWN_EGG,
                    RABBIT_SPAWN_EGG,
                    GOAT_SPAWN_EGG,
                    SQUID_SPAWN_EGG,
                    ZOMBIE_SPAWN_EGG,
                ];
                let [egg, more] = [(); 2].map(|()| self.one_of(&eggs));
                let fence = self.one_of(&[OAK_FENCE, NETHER_BRICK_FENCE]);
                let (mobs, count) = {
                    let game = self.game.borrow();
                    let mobs = game.mobs.list().iter().flatten();
                    let mobs: Vec<i32> = mobs.map(|mob| mob.id.into()).collect();
                    (mobs, game.ornaments.list().count() as u32)
                };
                let [one, other] = [(); 2].map(|()| match mobs[..] {
                    [] => creature,
                    _ => self.one_of(&mobs),
                });
                let knot = i32::from(u16::MAX) - self.random.below(count + 2) as i32;
                let name = self.one_of(&["Dinnerbone", "jeb_", "Größe \u{1F404}"]);
                let end = match self.random.below(7) {
                    0 => [Hold(TNT), UseOn((x + 1, y, z)), Hold(FLINT_AND_STEEL)],
                    1 => [Dig(START_DIGGING, post), Wait, Wait],
                    2 => [GoTo(knot), Touch(knot), Use(0.0)],
                    3 => [Hit(knot), Hit(one), Wait],
                    4 => [Hold(SHEARS), Touch(one), Touch(knot)],
                    5 => [Say("tp ~ ~20 ~"), Wait, Wait],
                    _ => [Hit(other), Hit(other), Touch(one)],
                };
                [
                    &[Hold(fence), UseOn(ground), Hold(egg), UseOn((x + 2, y, z))][..],
                    &[Hold(more), UseOn((x, y, z + 2)), Hold(LEAD)],
                    &[GoTo(one), Touch(one), GoTo(other), Touch(other)],
                    &[Label(name), Touch(one), Touch(other), Wait, Wait],
                    &[UseOn(post), Wait, Wait],
                    &vec![Wait; wait / 2],
                    &end,
                    &[UseOn((x + 1, y + 1, z)), Wait, Wait],
                    &vec![Wait; wait],
                ]
                .concat()
            }
            23 => {
                // Something that holds things between two hoppers, and a player who uses it too.
                let (x, y, z) = ground;
                let (holder, item, face) = self.one_of(&[
                    (JUKEBOX, MUSIC_DISC_11, 1),
                    (JUKEBOX, MUSIC_DISC_WAIT, 3),
                    (CHISELED_BOOKSHELF, BOOK, 3),
                    (CHISELED_BOOKSHELF, ENCHANTED_BOOK, 2),
                    (DECORATED_POT, EGG, 4),
                ]);
                let at = (x, y + 2, z);
                let use_it = [UseSide(at, face), Wait, Wait];
                let end = match self.random.below(4) {
                    0 => [Hold(IRON_AXE), Dig(START_DIGGING, at), Dig(FINISH, at)],
                    1 => [Hold(TNT), UseOn((x + 1, y, z)), Hold(FLINT_AND_STEEL)],
                    2 => [Hold(SNOWBALL), Use(20.0), Use(30.0)],
                    _ => [Hold(item), UseOn((x, y + 3, z)), Click],
                };
                [
                    &[Hold(HOPPER), UseOn(ground), Sneak(true), Hold(holder)][..],
                    &[UseOn((x, y + 1, z)), Hold(HOPPER), UseOn(at), Sneak(false)],
                    &[Hold(item)],
                    &[use_it; 3].concat(),
                    &[Say("gamemode survival")],
                    &end,
                    &[UseOn((x + 1, y + 1, z)), Wait, Wait],
                    &vec![Wait; wait],
                ]
                .concat()
            }
            22 => {
                // A post with frames and paintings on it, and a stand that gets dressed.
                let (x, y, z) = ground;
                let count = self.game.borrow().ornaments.list().count() as u32;
                let [one, other] =
                    [(); 2].map(|()| i32::from(u16::MAX) - self.random.below(count + 2) as i32);
                let [face, side] = [(); 2].map(|()| 2 + self.random.below(4) as i32);
                let frame = self.one_of(&[ITEM_FRAME, GLOW_ITEM_FRAME, PAINTING]);
                let [armour, more] = [(); 2].map(|()| {
                    let all = [
                        IRON_BOOTS,
                        CARVED_PUMPKIN,
                        LEATHER_LEGGINGS,
                        GOLDEN_CHESTPLATE,
                    ];
                    self.one_of(&all)
                });
                let end = match self.random.below(4) {
                    0 => [Hold(TNT), UseOn((x + 1, y, z)), Hold(FLINT_AND_STEEL)],
                    1 => [Dig(START_DIGGING, (x, y + 2, z)), Wait, Wait],
                    _ => [Hit(one), Hit(one), Hit(other)],
                };
                [
                    &[Hold(STONE), UseOn(ground), UseOn((x, y + 1, z))][..],
                    &[Hold(frame), UseSide((x, y + 1, z), face), Wait],
                    &[UseSide((x, y + 2, z), side), Hold(PAINTING)],
                    &[UseSide((x, y + 1, z), side), Hold(ARMOR_STAND)],
                    &[UseOn((x + 2, y, z)), UseOn((x, y + 2, z))],
                    &[GoTo(one), Hold(armour), Touch(one), Touch(other)],
                    &[Arm(IRON_HELMET), Touch(one), Touch(other), Hold(more)],
                    &[Touch(one), Hold(0), TouchPart(one), TouchPart(other)],
                    &[Say("gamemode survival"), Wait],
                    &end,
                    &[UseOn((x + 1, y + 1, z)), Wait, Wait],
                ]
                .concat()
            }
            21 => {
                // Bears with their young ones, a fox, and someone to annoy them.
                let (x, y, z) = ground;
                let other = self.one_of(&[FOX_SPAWN_EGG, WOLF_SPAWN_EGG, POLAR_BEAR_SPAWN_EGG]);
                let bear = {
                    let game = self.game.borrow();
                    let all = game.mobs.list().iter().flatten();
                    let bears = all.filter(|mob| mob.species == Species::PolarBear);
                    bears.map(|mob| mob.id.into()).collect::<Vec<i32>>()
                };
                let bear = match bear[..] {
                    [] => creature,
                    _ => self.one_of(&bear),
                };
                [
                    &[Hold(POLAR_BEAR_SPAWN_EGG), UseOn(ground)][..],
                    &[UseOn((x + 3, y, z)), Touch(bear), Hold(other)],
                    &[UseOn((x, y, z + 4)), Say("gamemode survival")],
                    &[GoTo(bear), Hit(bear), Wait, Wait, GoTo(bear), Hit(bear)],
                    &vec![Wait; 4 * wait],
                ]
                .concat()
            }
            20 => {
                // Goats below a ledge, with someone to ram in front of a log.
                let (x, y, z) = ground;
                let target = self.one_of(&[SHEEP_SPAWN_EGG, ZOMBIE_SPAWN_EGG, GOAT_HORN]);
                let ledge =
                    [-1, 0, 1].map(|dz| [1, 2, 3].map(|dy| UseOn((x + 3, y + dy - 1, z + dz))));
                [
                    &[Hold(STONE)],
                    &ledge.concat()[..],
                    &[Hold(OAK_LOG), UseOn((x - 1, y, z)), Hold(GOAT_SPAWN_EGG)],
                    &[UseOn((x + 1, y, z)), UseOn((x, y, z + 5)), Hold(target)],
                    &[UseOn(ground), Say("gamemode survival"), GoTo(creature)],
                    &vec![Wait; 6 * wait],
                ]
                .concat()
            }
            19 => {
                // Foxes with something to hunt, something to eat, or a roof to sleep under.
                let (x, y, z) = ground;
                let prey = self.one_of(&[CHICKEN_SPAWN_EGG, RABBIT_SPAWN_EGG, SWEET_BERRIES]);
                let time = self.one_of(&["time set noon", "time set midnight"]);
                let roof = [-1, 0, 1].map(|dx| [UseOn((x + dx, y + 3, z)), Wait]);
                let pole = [
                    Hold(STONE),
                    UseOn(ground),
                    UseOn((x, y + 1, z)),
                    UseOn((x, y + 2, z)),
                ];
                [
                    &pole[..],
                    &roof.concat(),
                    &[Hold(FOX_SPAWN_EGG), UseOn(ground), UseOn(ground)],
                    &[Hold(prey), UseOn((x + 2, y, z)), Say(time), Hold(0)],
                    &vec![Wait; 4 * wait],
                    &[Say("gamemode survival"), GoTo(creature), Wait, Wait],
                ]
                .concat()
            }
            18 => {
                // Ripe carrots, and rabbits.
                let (x, y, z) = ground;
                let (field, plant) = ((x, y + 1, z), (x, y + 2, z));
                let eggs = [Hold(RABBIT_SPAWN_EGG), UseOn((x + 1, y, z))];
                [
                    &[Hold(FARMLAND), UseOn(ground), Hold(CARROT), UseOn(field)][..],
                    &[Hold(BONE_MEAL)],
                    &[UseOn(plant); 5],
                    &eggs.repeat(2),
                    &[Hold(0)],
                    &vec![Wait; 4 * wait],
                ]
                .concat()
            }
            17 => {
                // Ground, one or four plants on it, and bone meal until a tree grows.
                let plant = self.one_of(&[
                    OAK_SAPLING,
                    SPRUCE_SAPLING,
                    JUNGLE_SAPLING,
                    ACACIA_SAPLING,
                    CHERRY_SAPLING,
                    DARK_OAK_SAPLING,
                    PALE_OAK_SAPLING,
                    POPLAR_SAPLING,
                    AZALEA,
                    RED_MUSHROOM,
                    BROWN_MUSHROOM,
                ]);
                let [x, y, z] = self.players[number].at.map(|c| c.floor() as i32);
                let (x, z) = (x + 2, z + 2);
                let heights = (y - 3..=y + 3).rev();
                let mut stands =
                    heights.filter(|&y| Block::of(look(&self.game, (x, y, z))).has(flags::SOLID));
                let y = stands.next().unwrap_or(y);
                let square = [(0, 0), (1, 0), (0, 1), (1, 1)];
                let above = |up: i32| square.map(|(dx, dz)| UseOn((x + dx, y + up, z + dz)));
                let count = self.one_of(&[1, 4]);
                [
                    &[Hold(MYCELIUM)][..],
                    &above(0),
                    &[Hold(plant)],
                    &above(1)[..count],
                    &[Hold(BONE_MEAL)],
                    &[UseOn((x, y + 2, z)); 15],
                    &vec![Wait; wait],
                ]
                .concat()
            }
            16 if let Some(horse) = horse => {
                // Sugar until it likes the player, and then a ride.
                let armour = self.one_of(&[IRON_HORSE_ARMOR, LEATHER_HORSE_ARMOR, GOLDEN_CARROT]);
                let calm = [Hold(SUGAR), GoTo(horse), Touch(horse), Touch(horse)];
                let get_on = [Hold(0), GoTo(horse), Touch(horse)];
                let dress = [Hold(SADDLE), Touch(horse), Hold(armour), Touch(horse)];
                let moves = [0, 1, 29, 30].map(Move);
                [
                    &[calm; 8].concat()[..],
                    &get_on,
                    &vec![Wait; 2 * wait],
                    &[Sneak(true), Sneak(false), GoTo(horse)],
                    &dress,
                    &get_on,
                    &[Steer; 10],
                    &[Order(3), Steer, Steer, Order(5), Wait, Wait],
                    &moves,
                    &[Steer; 20],
                    &[Sneak(true), Touch(horse), Wait, Wait],
                    &moves,
                    &[Sneak(false)],
                ]
                .concat()
            }
            16 => vec![Hold(HORSE_SPAWN_EGG), UseOn(ground), UseOn(ground)],
            15 => {
                // A golem.
                let (x, y, z) = ground;
                let (feet, body) = ((x, y + 1, z), (x, y + 2, z));
                let head = self.one_of(&[CARVED_PUMPKIN, JACK_O_LANTERN]);
                let (block, arms) = match self.random.below(2) {
                    0 => (SNOW_BLOCK, vec![]),
                    _ => (IRON_BLOCK, vec![UseSide(body, 4), UseSide(body, 5)]),
                };
                let begin = vec![Hold(block), UseOn(ground), UseOn(feet)];
                [begin, arms, vec![Hold(head), UseOn(body), Wait, Wait]].concat()
            }
            12.. => {
                let tool = self.one_of(&[
                    DIAMOND_SWORD,
                    DIAMOND_AXE,
                    DIAMOND_PICKAXE,
                    DIAMOND_SHOVEL,
                    DIAMOND_SPEAR,
                    DIAMOND_SPEAR,
                    BOW,
                    BOW,
                    TRIDENT,
                    TRIDENT,
                    CROSSBOW,
                    CROSSBOW,
                    MACE,
                    MACE,
                    FISHING_ROD,
                ]);
                let mut plan = vec![Arm(tool)];
                for _ in 0..8 {
                    let at = self.block_near(number);
                    plan.extend(match tool {
                        BOW | TRIDENT | FISHING_ROD => {
                            vec![Use(0.0), Wait, Wait, Wait, Wait, Do(RELEASE)]
                        }
                        CROSSBOW => {
                            let load = [[Use(0.0)].as_slice(), &[Wait; 16], &[Do(RELEASE)]];
                            [load.concat(), vec![Use(10.0), Wait]].concat()
                        }
                        MACE => vec![GoTo(creature), Fall, Hit(creature), Wait, Wait, Wait],
                        DIAMOND_SPEAR => vec![GoTo(creature), Wait, Wait, Do(STAB)],
                        DIAMOND_PICKAXE | DIAMOND_SHOVEL => {
                            vec![Dig(START_DIGGING, at), Wait, Wait, Dig(FINISH, at)]
                        }
                        _ => vec![GoTo(creature), Hit(creature), Wait, Wait, Wait, Wait],
                    });
                }
                plan
            }
            10.. => {
                let (x, y, z) = ground;
                let (block, hotbar) =
                    self.one_of(&[(ANVIL, 30), (GRINDSTONE, 30), (ENCHANTING_TABLE, 29)]);
                let mut plan = vec![Hold(block), UseOn(ground), Stock, UseOn((x, y + 1, z))];
                for _ in 0..12 {
                    let name = self.one_of(&["", "Bob", "A name that is a bit longer \u{1F600}"]);
                    let more = [
                        Move(hotbar + self.random.below(5) as i16),
                        Move(hotbar + self.random.below(5) as i16),
                        Rename(name),
                        Press(self.random.below(3) as i32),
                        Move(2),
                        Move(0),
                        Move(1),
                    ];
                    plan.extend(more);
                }
                plan
            }
            9 => {
                let block = self.one_of(&[
                    CHEST,
                    BARREL,
                    FURNACE,
                    CRAFTING_TABLE,
                    BREWING_STAND,
                    STONECUTTER,
                    SMITHING_TABLE,
                    GRINDSTONE,
                    ANVIL,
                    ENDER_CHEST,
                    HOPPER,
                ]);
                let (x, y, z) = ground;
                let open = [Hold(block), UseOn(ground), Hold(0), UseOn((x, y + 1, z))];
                [&open[..], &[Click; 40]].concat()
            }
            0 => feed.repeat(4),
            1 => [
                &feed[..],
                &[Hold(SHEARS), Touch(creature), Hold(0), Touch(creature)],
                &[Hold(IRON_INGOT), Touch(creature)],
            ]
            .concat(),
            2 => {
                let weapon = self.one_of(&[NETHERITE_SWORD, NETHERITE_AXE, WOODEN_SPEAR, BONE]);
                let fight = [
                    GoTo(creature),
                    Hit(creature),
                    Wait,
                    Wait,
                    Wait,
                    Wait,
                    Wait,
                    Wait,
                ];
                [&[Hold(weapon)][..], &fight.repeat(6)].concat()
            }
            3 => {
                let pitch = self.random.up_to(60.0) - 40.0;
                [
                    &[Hold(BOW), Use(pitch)][..],
                    &vec![Wait; wait],
                    &[Do(RELEASE)],
                ]
                .concat()
            }
            4 => {
                let spear = self.one_of(&[WOODEN_SPEAR, IRON_SPEAR, NETHERITE_SPEAR]);
                [
                    &[Hold(spear), Use(20.0)][..],
                    &[Run; 30],
                    &[Do(RELEASE), Do(STAB)],
                ]
                .concat()
            }
            5 => [
                &[Hold(FISHING_ROD), Use(30.0)][..],
                &vec![Wait; 20 * wait],
                &[Use(30.0)],
            ]
            .concat(),
            6 => {
                let begin = [Hold(OAK_BOAT), Use(60.0), Wait, GoTo(boat), Touch(boat)];
                [
                    &begin[..],
                    &[Steer; 40],
                    &[Sneak(true), Sneak(false), Hit(boat), Hit(boat)],
                ]
                .concat()
            }
            7 => {
                let item = self.one_of(&[OAK_SIGN, COPPER_BLOCK, OAK_SAPLING, WHEAT_SEEDS, POTATO]);
                let (x, y, z) = ground;
                let there = UseOn((x, y + 1, z));
                let more =
                    [GLOW_INK_SAC, HONEYCOMB, IRON_AXE, BONE_MEAL].map(|item| [Hold(item), there]);
                [
                    &[Hold(IRON_HOE), UseOn(ground), Hold(item), UseOn(ground)][..],
                    more.as_flattened(),
                ]
                .concat()
            }
            _ => {
                let food = self.one_of(&[GOLDEN_APPLE, BREAD, MILK_BUCKET, POTION, PUFFERFISH]);
                [&[Hold(food), Use(0.0)][..], &[Wait; 35]].concat()
            }
        }
    }

    /// Goes on with the plan.
    fn follow(&mut self, number: usize, step: Step) {
        if let Step::Click = step {
            return self.click_slot(number);
        }
        self.note(format!("{number} goes on with {step:?}"));
        let random = self.random.up_to(360.0);
        let place = match step {
            Step::GoTo(entity) => self.place_of_entity(entity),
            Step::Run => Some(self.players[number].at.map(|c| c + 0.28)),
            _ => None,
        };
        let player = &mut self.players[number];
        let client = &mut player.client;
        let window = client.window;
        match step {
            Step::Hold(item) => {
                let name = client.session.name();
                let mut game = self.game.borrow_mut();
                let mut players = game.players.iter_mut().flatten();
                if let Some(player) = players.find(|p| p.name.as_str() == name) {
                    player.inventory.select(0);
                    player.inventory.put(36, Stack::new(item.into(), 16));
                    player.inventory.put(9, Stack::new(ARROW.into(), 16));
                }
            }
            Step::Arm(tool) => {
                let name = client.session.name();
                let game = &mut *self.game.borrow_mut();
                let mut players = game.players.iter_mut().flatten();
                let Some(player) = players.find(|p| p.name.as_str() == name) else {
                    return;
                };
                player.inventory.select(0);
                player.inventory.put(9, Stack::new(ARROW.into(), 16));
                player.inventory.put(45, Stack::one(TOTEM_OF_UNDYING));
                let things = [
                    (5, DIAMOND_HELMET),
                    (6, DIAMOND_CHESTPLATE),
                    (7, DIAMOND_LEGGINGS),
                    (8, DIAMOND_BOOTS),
                    (36, tool),
                ];
                for (slot, item) in things {
                    let mut extra = Extra::default();
                    for _ in 0..12 {
                        let kind = self.random.below(43) as u8;
                        if enchantments::fits(kind, item) {
                            let most = Enchantment::of(kind).most;
                            extra.enchantments.set(kind, most);
                        }
                    }
                    let stack = game.world.edits.with_extra(Stack::one(item), &extra);
                    player
                        .inventory
                        .put(slot, stack.unwrap().unwrap_or_default());
                }
            }
            Step::Dig(kind, at) => client.act(kind, at),
            Step::Label(text) => {
                let name = client.session.name();
                let game = &mut *self.game.borrow_mut();
                let mut extra = Extra::default();
                extra.set_name(text);
                let tag = Stack::new(NAME_TAG.into(), 2);
                let tag = game.world.edits.with_extra(tag, &extra).unwrap();
                let mut players = game.players.iter_mut().flatten();
                if let Some(player) = players.find(|p| p.name.as_str() == name) {
                    let hand = player.inventory.hand(false);
                    player.inventory.put(hand, tag.unwrap_or_default());
                }
            }
            Step::Stock => {
                let name = client.session.name();
                let game = &mut *self.game.borrow_mut();
                let mut players = game.players.iter_mut().flatten();
                let Some(player) = players.find(|p| p.name.as_str() == name) else {
                    return;
                };
                player.experience.level = 60;
                let lapis = Stack::new(LAPIS_LAZULI.into(), 64);
                player.inventory.put(40, lapis);
                for slot in 36..40 {
                    let all = [DIAMOND_SWORD, DIAMOND_SWORD, ENCHANTED_BOOK, BOOK, BOW];
                    let item = all[self.random.below(all.len() as u32) as usize];
                    let mut extra = Extra::default();
                    for _ in 0..self.random.below(3) {
                        let (kind, level) = (self.random.below(43), self.random.below(5));
                        extra.enchantments.set(kind as u8, 1 + level as u8);
                    }
                    let stack = game.world.edits.with_extra(Stack::one(item), &extra);
                    player
                        .inventory
                        .put(slot, stack.unwrap().unwrap_or_default());
                }
            }
            Step::Move(slot) => client.write(sb::CONTAINER_CLICK, |p| {
                p.varint(window);
                p.varint(0);
                p.i16(slot);
                p.u8(0);
                p.varint(1);
                p.put(&[0, 0]);
            }),
            Step::Press(button) => client.write(sb::CONTAINER_BUTTON_CLICK, |p| {
                p.varint(window);
                p.varint(button);
            }),
            Step::Rename(name) => client.write(sb::RENAME_ITEM, |p| p.string(name)),
            Step::Say(command) => client.command(command),
            Step::Fall => {
                let [x, y, z] = player.at;
                for up in [f64::from(self.random.below(12)), 1.0] {
                    client.write(sb::MOVE_PLAYER_POS, |p| {
                        [x, y + up, z].iter().for_each(|&c| p.f64(c));
                        p.u8(0);
                    });
                }
            }
            Step::GoTo(_) | Step::Run => {
                if let Some([x, y, z]) = place {
                    player.at = [x + 0.2, y, z];
                    client.stand(player.at, -45.0, 10.0);
                }
            }
            Step::Touch(entity) => client.write(sb::INTERACT, |p| {
                p.varint(entity);
                p.put(&[0, 0, 0]);
            }),
            Step::TouchPart(entity) => client.write(sb::INTERACT, |p| {
                // Up to two blocks above its feet.
                let height = 16_383 + (random / 360.0 * 16_383.0) as u64;
                let all = 2 | 16_383 << 3 | height << 18 | 16_383 << 33;
                p.varint(entity);
                p.varint(0);
                p.put(&[all as u8, (all >> 8) as u8]);
                p.i32((all >> 16) as i32);
                p.bool(false);
            }),
            Step::Hit(entity) => client.write(sb::ATTACK, |p| p.varint(entity)),
            Step::Use(pitch) => client.use_item(random, pitch),
            Step::UseOn(at) => _ = client.click(at, 1, [0.5, 1.0, 0.5]),
            Step::UseSide(at, face) => _ = client.click(at, face, [0.5; 3]),
            Step::Do(kind) => client.act(kind, (0, 0, 0)),
            Step::Steer => {
                player.at = [player.at[0] + 0.2, player.at[1], player.at[2] + 0.1];
                let at = player.at;
                client.write(sb::MOVE_VEHICLE, |p| {
                    at.iter().for_each(|&c| p.f64(c));
                    p.f32(random);
                    p.f32(0.0);
                    p.u8(1);
                });
                client.write(sb::PADDLE_BOAT, |p| p.put(&[1, 0]));
            }
            Step::Order(kind) => client.write(sb::PLAYER_COMMAND, |p| {
                p.varint(0);
                p.varint(kind);
                p.varint(50);
            }),
            Step::Sneak(sneaks) => {
                client.write(sb::PLAYER_INPUT, |p| p.u8(if sneaks { 0x20 } else { 0 }));
            }
            Step::Click | Step::Wait => {}
        }
    }

    fn place_of_entity(&self, entity: i32) -> Option<[f64; 3]> {
        let game = self.game.borrow();
        let mut mobs = game.mobs.list().iter().flatten();
        let mut boats = game.boats.list().iter().flatten();
        let mob = mobs.find(|mob| i32::from(mob.id) == entity);
        let boat = boats.find(|boat| i32::from(boat.id) == entity);
        let place = usize::try_from(i32::from(u16::MAX) - entity).ok()?;
        if let Some(one) = game.ornaments.get(place) {
            let Pos { x, y, z } = one.cell();
            return Some([x, y, z].map(f64::from));
        }
        let spot = mob
            .map(|mob| mob.motion.spot)
            .or(boat.map(|boat| boat.spot))?;
        let Pos { x, y, z } = spot.cell;
        let [dx, dy, dz] = spot.part.map(f64::from);
        Some([f64::from(x) + dx, f64::from(y) + dy, f64::from(z) + dz])
    }

    fn act(&mut self, number: usize) {
        // Now and then, something else comes in between.
        if self.random.below(10) > 0
            && let Some(step) = self.players[number].plan.pop_front()
        {
            return self.follow(number, step);
        }
        if self.random.below(40) == 0 {
            self.players[number].plan = self.plan(number).into();
        }
        let what = self.random.below(100);
        let client =
            |all: &mut Self, id: i32, contents: &mut dyn FnMut(&mut mc_core::bytes::Writer)| {
                all.players[number].client.write(id, contents);
            };
        match what {
            // Another item in a random place of the hotbar, which only works in creative mode.
            0..15 => {
                let (slot, item) = (36 + self.random.below(9) as i16, self.item());
                let count = 1 + self.random.below(64) as i32;
                self.note(format!("{number} takes {count} of {item} to {slot}"));
                client(self, sb::SET_CREATIVE_MODE_SLOT, &mut |p| {
                    p.i16(slot);
                    p.varint(count);
                    p.varint(item.into());
                    p.put(&[0, 0]);
                });
            }
            15..22 => {
                let slot = self.random.below(9) as i16;
                client(self, sb::SET_CARRIED_ITEM, &mut |p| p.i16(slot));
            }
            22..45 => {
                let (at, face) = (self.block_near(number), self.random.below(6) as i32);
                let cursor = [(); 3].map(|()| self.random.up_to(1.0));
                let hand = (self.random.below(6) == 0).into();
                self.note(format!(
                    "{number} clicks on {at:?} {face} {cursor:?} with {hand}"
                ));
                let action = self.now as i32;
                client(self, sb::USE_ITEM_ON, &mut |p| {
                    p.varint(hand);
                    p.i64(pack(at));
                    p.varint(face);
                    cursor.iter().for_each(|&c| p.f32(c));
                    p.put(&[0, 0]);
                    p.varint(action);
                });
            }
            45..55 => {
                let (at, kind) = (self.block_near(number), self.one_of(&[0, 0, 0, 2, 3, 3]));
                self.note(format!("{number} digs at {at:?}, {kind}"));
                self.players[number].client.act(kind, at);
            }
            55..58 => {
                let kind = 4 + self.random.below(5) as i32;
                self.note(format!("{number} does {kind}"));
                self.players[number].client.act(kind, (0, 0, 0));
            }
            58..66 => {
                let yaw = self.random.up_to(360.0);
                let pitch = self.random.up_to(180.0) - 90.0;
                self.note(format!("{number} uses an item at {yaw} {pitch}"));
                self.players[number].client.use_item(yaw, pitch);
            }
            66..72 => {
                let entity = self.entity();
                self.note(format!("{number} hits {entity}"));
                client(self, sb::ATTACK, &mut |p| p.varint(entity));
                client(self, sb::PUNCH, &mut |p| p.varint(0));
            }
            72..79 => {
                let entity = self.entity();
                self.note(format!("{number} clicks on entity {entity}"));
                client(self, sb::INTERACT, &mut |p| {
                    p.varint(entity);
                    p.put(&[0, 0, 0]);
                });
            }
            79..80 => {
                let command = self.one_of(COMMANDS);
                // Nobody may lock the others out, or nobody would be left.
                self.note(format!("{number} says /{command}"));
                self.players[number].client.command(command);
            }
            80..85 => {
                let keys = self.random.below(256) as u8;
                client(self, sb::PLAYER_INPUT, &mut |p| p.u8(keys));
                let kind = self.random.below(3) as i32;
                client(self, sb::PLAYER_COMMAND, &mut |p| {
                    p.varint(0);
                    p.varint(kind);
                    p.varint(0);
                });
            }
            85..94 => self.click_slot(number),
            94..95 => {
                client(self, sb::CONTAINER_CLOSE, &mut |p| p.varint(1));
            }
            95..97 => {
                let window = self.window(number);
                let button = self.random.below(12) as i32;
                client(self, sb::CONTAINER_BUTTON_CLICK, &mut |p| {
                    p.varint(window);
                    p.varint(button);
                });
                let recipe = self.random.below(1400) as i32;
                self.note(format!("{number} presses {button}, lays out {recipe}"));
                client(self, sb::PLACE_RECIPE, &mut |p| {
                    p.varint(window);
                    p.varint(recipe);
                    p.u8((recipe & 1) as u8);
                });
            }
            97 => {
                let at = self.block_near(number);
                client(self, sb::SIGN_UPDATE, &mut |p| {
                    p.i64(pack(at));
                    [
                        "Hello",
                        "\u{1F600}\u{E9}",
                        "",
                        "0123456789012345678901234567890",
                    ]
                    .iter()
                    .for_each(|line| p.string(line));
                    p.varint(1);
                });
            }
            98 => {
                let at = self.block_near(number);
                client(self, sb::PICK_ITEM_FROM_BLOCK, &mut |p| {
                    p.i64(pack(at));
                    p.u8(0);
                });
            }
            _ => {
                // Clients only know numbers that the server has given them.
                let entity = self.entity() & 0xFFFF;
                client(self, sb::PICK_ITEM_FROM_ENTITY, &mut |p| {
                    p.varint(entity);
                    p.u8(0);
                });
            }
        }
    }

    fn window(&self, number: usize) -> i32 {
        self.players[number].client.window
    }

    fn click_slot(&mut self, number: usize) {
        let (window, mode) = (self.window(number), self.random.below(7) as i32);
        let slot = self.random.below(95) as i16 - 1;
        let slot = if slot < 0 { -999 } else { slot };
        let button = if mode == 5 {
            self.one_of(&[0, 1, 2, 4, 5, 6, 8, 9, 10])
        } else {
            self.random.below(9) as u8
        };
        self.note(format!(
            "{number} clicks on slot {slot} {button} {mode} of {window}"
        ));
        self.players[number].client.write(sb::CONTAINER_CLICK, |p| {
            p.varint(window);
            p.varint(0);
            p.i16(slot);
            p.u8(button);
            p.varint(mode);
            p.varint(0);
            p.u8(0);
        });
    }

    fn walk(&mut self, number: usize) {
        let mut at = self.players[number].at;
        let fast = self.random.below(40) == 0;
        for (i, c) in at.iter_mut().enumerate() {
            let far = if fast { 6.0 } else { 0.4 };
            *c += f64::from(self.random.up_to(2.0 * far) - far) * if i == 1 { 0.5 } else { 1.0 };
        }
        let yaw = self.random.up_to(360.0);
        self.players[number].client.stand(at, yaw, 30.0);
        self.players[number].at = at;
    }

    /// Lets a tick pass for everyone. Returns what they were told.
    fn tick(&mut self) {
        self.now += 50;
        for number in 0..self.players.len() {
            self.players[number].client.now = self.now;
            let packets = self.players[number].client.read();
            assert!(
                !self.players[number].client.closed,
                "{number} was thrown out"
            );
            self.answer(number, &packets);
        }
    }

    /// Does what real clients do by themselves.
    fn answer(&mut self, number: usize, packets: &[Packet]) {
        for (id, contents) in packets {
            let mut p = Reader(contents);
            match *id {
                clientbound::PLAYER_POSITION => {
                    let teleport = p.varint().unwrap();
                    let player = &mut self.players[number];
                    player
                        .client
                        .write(sb::ACCEPT_TELEPORTATION, |p| p.varint(teleport));
                    player.at = [(); 3].map(|()| f64::from_bits(p.i64().unwrap() as u64));
                }
                clientbound::CHUNK_BATCH_FINISHED => {
                    let client = &mut self.players[number].client;
                    client.write(sb::CHUNK_BATCH_RECEIVED, |p| p.f32(5.0));
                }
                clientbound::OPEN_SCREEN => {
                    self.players[number].client.window = p.varint().unwrap();
                }
                clientbound::CONTAINER_CLOSE => self.players[number].client.window = 0,
                _ => {}
            }
        }
        let client = &mut self.players[number].client;
        if self.now % 5_000 == 0 {
            client.write(sb::KEEP_ALIVE, |p| p.i64(0));
        }
        let slot = (self.game.borrow().players.iter().flatten())
            .any(|p| p.name.as_str() == client.session.name() && p.death.is_some());
        // Nobody would hear of what is around them then, because time stands still at the end.
        if slot && self.random.below(20) == 0 && !self.is_still {
            let client = &mut self.players[number].client;
            client.write(sb::CLIENT_COMMAND, |p| p.varint(0));
            client.write(sb::PLAYER_LOADED, |_| {});
        }
    }

    /// Everyone has to see the blocks around them as they are.
    fn compare(&mut self) {
        self.is_still = true;
        // Buttons that are pressed are not stored, but this is how long the slowest ones take.
        (0..32).for_each(|_| self.tick());
        // Nothing happens meanwhile, but everyone gets the rest of what there is.
        for _ in 0..20 {
            for number in 0..self.players.len() {
                let packets = self.players[number].client.read();
                self.answer(number, &packets);
            }
        }
        self.is_still = false;
        let changes = self.players.iter().flat_map(|p| p.client.changes.keys());
        let mut known: BTreeSet<At> = changes.copied().collect();
        // A barrel looks open as long as someone looks into it, which isn't stored.
        for player in self.game.borrow().players.iter().flatten() {
            let opened = player.opened.iter().flat_map(|opened| opened.blocks());
            opened.for_each(|at| _ = known.remove(&(at.x, at.y, at.z)));
        }
        for (number, player) in self.players.iter().enumerate() {
            for &(x, y, z) in &known {
                if !player.client.loaded.contains(&(x >> 4, z >> 4)) {
                    continue;
                }
                let there = look(&self.game, (x, y, z));
                let seen = (player.client.changes.get(&(x, y, z)).copied())
                    .unwrap_or_else(|| self.game.borrow().world.terrain.block(x, y, z));
                // Nobody can see how far leaves are from their log, so nobody hears of it.
                // And what is pressed right now is not stored.
                let known = |state: u16| match Block::of(state) {
                    block if block.has(flags::SENDS) && !block.has(flags::SWITCH) => {
                        let state = block.with(state, Property::Powered, FALSE);
                        block.with(state, Property::Power, 0)
                    }
                    block if block.knows(Property::Persistent) => {
                        block.with(state, Property::Steps, 0)
                    }
                    _ => state,
                };
                assert_eq!(
                    known(seen),
                    known(there),
                    "what {number} sees at {x} {y} {z}"
                );
            }
        }
    }

    /// Nobody may see something that isn't there, or miss an animal or monster next to them.
    fn compare_entities(&self) {
        let game = self.game.borrow();
        let players = game.players.iter().flatten();
        let all: BTreeSet<i32> = (game.mobs.list().iter().flatten().map(|m| m.id.into()))
            .chain(game.boats.list().iter().flatten().map(|b| b.id.into()))
            .chain(game.shots.list().iter().flatten().map(|s| s.id.into()))
            .chain(game.orbs.list().iter().flatten().map(|o| o.id.into()))
            .chain(game.falling.get().iter().flatten().map(|f| f.id.into()))
            .chain(game.pile.items().iter().flatten().map(|i| i.id))
            .chain(players.clone().map(|p| p.id))
            .chain((0..MAX_ORNAMENTS).filter_map(|place| {
                let id = i32::from(u16::MAX) - place as i32;
                game.ornaments.get(place).map(|_| id)
            }))
            .collect();
        for (number, player) in self.players.iter().enumerate() {
            let entities = &player.client.entities;
            for (id, kind) in entities {
                // Clients remove lightning on their own.
                let is_there = all.contains(id) || *kind == ENTITY_LIGHTNING_BOLT;
                assert!(is_there, "{number} sees {id}, which is {kind}");
            }
            let name = player.client.session.name();
            let own = players.clone().find(|p| p.name.as_str() == name).unwrap();
            let misses = |id: i32, spot: Pos| {
                let far =
                    (f64::from(spot.x) - own.at[0]).abs() + (f64::from(spot.z) - own.at[2]).abs();
                let is_loaded = player.client.loaded.contains(&(spot.x >> 4, spot.z >> 4));
                !entities.contains_key(&id) && far <= 8.0 && is_loaded
            };
            for mob in game.mobs.list().iter().flatten() {
                let id = mob.id.into();
                if entities.contains_key(&id) && mob.dying == 0 {
                    let holder = match mob.held_by() {
                        None => Some(0),
                        Some(End::Player(slot)) => {
                            Some(game.players[slot].as_ref().map_or(0, |p| p.id))
                        }
                        Some(End::Knot(at)) => (0..MAX_ORNAMENTS).find_map(|place| {
                            let knot = game.ornaments.get(place)?;
                            let is_it = knot.kind() == Some(Kind::Knot) && knot.cell() == at;
                            is_it.then(|| i32::from(u16::MAX) - place as i32)
                        }),
                    };
                    let seen = player.client.links.get(&id).copied().unwrap_or(0);
                    assert!(
                        holder.is_none_or(|holder| holder == seen),
                        "{number} sees {seen} instead of {holder:?} holding {mob:?}"
                    );
                    let is_named = player.client.names.contains_key(&id);
                    assert_eq!(is_named, mob.tag.name != 0, "{number} at {mob:?}");
                }
                let is_missing = misses(mob.id.into(), mob.motion.spot.cell);
                assert!(!is_missing, "{number} misses {mob:?}");
            }
            for place in 0..MAX_ORNAMENTS {
                if let Some(one) = game.ornaments.get(place) {
                    let is_missing = misses(i32::from(u16::MAX) - place as i32, one.cell());
                    assert!(!is_missing, "{number} misses {one:?}");
                }
            }
        }
    }

    /// Everything stored has to be there after a restart.
    fn restart(&mut self) {
        self.note("restart".to_owned());
        let mut known = BTreeMap::new();
        for player in &self.players {
            let blocks = player.client.changes.keys();
            known.extend(blocks.map(|&at| (at, look(&self.game, at))));
        }
        let ornaments: Vec<_> = self.game.borrow().ornaments.list().copied().collect();
        for mut player in self.players.drain(..) {
            player.client.session.leave(&mut self.game.borrow_mut());
        }
        // Whoever left may have put something back, such as a door or the half of a bed.
        for (&at, block) in &mut known {
            *block = look(&self.game, at);
        }
        self.game = start_with_animals(&self.flash);
        for (at, block) in known {
            assert_eq!(look(&self.game, at), block, "{at:?}");
        }
        self.now = 0;
        (0..MAX_PLAYERS).for_each(|i| self.join(i));
        // Frames and the like come back as well, unless what held them is gone.
        if ornaments.len() < MAX_ORNAMENTS {
            (0..90).for_each(|_| self.tick());
            let mut game = self.game.borrow_mut();
            for old in ornaments {
                let looks = |one: &Ornament| (one.kind(), one.side(), one.cell(), one.picture());
                let is_there = game.ornaments.list().any(|one| looks(one) == looks(&old));
                // Animals on leads can move away while the others come back.
                let may_fall = matches!(old.kind(), Some(Kind::Stand | Kind::Knot));
                let cell = old.cell();
                let is_near = self.players.iter().any(|player| {
                    let away = |at: f64, cell: i32| (at - f64::from(cell)).abs();
                    away(player.at[0], cell.x) < 24.0 && away(player.at[2], cell.z) < 24.0
                });
                assert!(
                    is_there || may_fall || !is_near || !game.can_hang(&old, None),
                    "{old:?} is gone"
                );
            }
        }
    }

    fn run(&mut self, ticks: u32) {
        for tick in 1..=ticks {
            for number in 0..self.players.len() {
                if self.random.below(3) > 0 {
                    self.act(number);
                }
                if self.random.below(2) == 0 {
                    self.walk(number);
                }
            }
            self.tick();
            if tick % 200 == 0 {
                self.compare();
                self.compare_entities();
            }
            if self.random.below(1_500) == 0 {
                let number = self.random.below(MAX_PLAYERS as u32) as usize;
                self.note(format!("{number} leaves and joins again"));
                let mut player = self.players.remove(number);
                player.client.session.leave(&mut self.game.borrow_mut());
                self.join(number);
            }
            if tick % 2_500 == 0 {
                self.restart();
            }
        }
    }
}

fn number(name: &str) -> Option<u32> {
    std::env::var(name).ok()?.parse().ok()
}

fn run(seed: u32) {
    let seed = number("CHAOS_SEED").map_or(seed, |first| first * 4 + seed);
    println!("seed {seed}");
    Chaos::new(seed).run(number("CHAOS_TICKS").unwrap_or(3_000));
}

#[test]
fn chaos_1() {
    run(1);
}

#[test]
fn chaos_2() {
    run(2);
}

#[test]
fn chaos_3() {
    run(3);
}

#[test]
fn chaos_4() {
    run(4);
}

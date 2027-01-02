//! Crops, trees, farmland and grass.

mod common;

use common::site::{At, Site, above, look, put};
use mc_core::{
    blocks::{Block, Blocks, Draft, Pos, Property},
    generated::ids::{block::*, item, packet::play::clientbound},
    growing::{growth_speed, smothers},
    terrain::Column,
};

/// How often each block has its turn, in ticks.
const TURN: u32 = 1370;
const UP: i32 = 1;
const TOP: [f32; 3] = [0.5, 1.0, 0.5];
/// The place in the inventory that the player holds.
const HAND: usize = 36;

fn with(state: u16, property: Property, value: u8) -> u16 {
    Block::of(state).with(state, property, value)
}

fn get(state: u16, property: Property) -> u8 {
    Block::of(state).get(state, property).unwrap()
}

const WET: u16 = FARMLAND + 7;

impl Site {
    fn put(&self, x: i32, y: i32, z: i32, state: u16) -> At {
        let at = self.beside(x, y, z);
        put(&self.game, at, state);
        at
    }

    fn look(&self, x: i32, y: i32, z: i32) -> u16 {
        look(&self.game, self.beside(x, y, z))
    }

    fn turns(&mut self, count: u32) {
        self.client.skip(TURN * count);
    }

    /// Puts a field with water in the middle on the platform, with this state on top.
    fn field(&self, crop: u16) {
        for x in -4..=4 {
            for z in -4..=4 {
                self.put(x, 0, z, if (x, z) == (0, 0) { WATER } else { WET });
                if (x, z) != (0, 0) {
                    self.put(x, 1, z, crop);
                }
            }
        }
    }

    /// The states one above the platform.
    fn plants(&self) -> Vec<u16> {
        let places = (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z)));
        let plants = places.filter(|&place| place != (0, 0));
        plants.map(|(x, z)| self.look(x, 1, z)).collect()
    }

    fn lying(&self, item: u16) -> i32 {
        let game = self.game.borrow();
        let items = game.pile.items().iter().flatten();
        let stacks = items.map(|item| item.stack);
        stacks
            .filter(|stack| stack.item == item)
            .map(|stack| i32::from(stack.count))
            .sum()
    }
}

#[test]
fn crops_ripen_on_farmland() {
    // How many turns the last stage takes with the same crop on all sides: 1 of 25 / 5 + 1.
    for (crop, ripe, expected) in [(WHEAT, 7, 6.0), (CARROTS, 7, 6.0), (BEETROOTS, 3, 9.0)] {
        let mut site = Site::new();
        site.field(crop);
        let mut waited = 0u32;
        let mut turns = 0;
        while site
            .plants()
            .iter()
            .any(|&state| get(state, Property::Age) < ripe)
        {
            let ages = site.plants();
            waited += ages
                .iter()
                .filter(|&&state| get(state, Property::Age) < ripe)
                .count() as u32;
            site.turns(1);
            turns += 1;
            assert!(turns < 400, "{crop} never gets ripe");
        }
        let stages = 80 * u32::from(ripe);
        let mean = waited as f32 / stages as f32;
        assert!(
            (mean / expected - 1.0).abs() < 0.12,
            "{mean} turns per stage of {crop}"
        );
        site.turns(3);
        assert!(
            site.plants()
                .iter()
                .all(|&state| get(state, Property::Age) == ripe)
        );
    }
}

#[test]
fn harvest_gives_crops_and_seeds() {
    let mut site = Site::new();
    site.field(with(WHEAT, Property::Age, 7));
    let mut seeds = 0;
    for z in 1..=4 {
        let at = site.beside(0, 1, z);
        site.client.stand(above(site.beside(0, 0, z - 1)), 0.0, 0.0);
        site.client.dig(at);
        site.client.wait(2);
        assert_eq!(look(&site.game, at), AIR);
        seeds = site.lying(item::WHEAT_SEEDS) + site.count(item::WHEAT_SEEDS) as i32;
        assert_eq!(site.lying(item::WHEAT) + site.count(item::WHEAT) as i32, z);
    }
    assert!((4..=16).contains(&seeds), "{seeds} seeds");

    // Seeds need farmland.
    site.give(HAND, item::WHEAT_SEEDS, 5);
    site.client.stand(above(site.beside(0, 0, 0)), 0.0, 0.0);
    site.client.click(site.beside(0, 0, 1), UP, TOP);
    site.client.read();
    assert_eq!(site.look(0, 1, 1), WHEAT);
    site.put(0, 0, 2, STONE);
    site.put(0, 1, 2, AIR);
    site.client.click(site.beside(0, 0, 2), UP, TOP);
    site.client.read();
    assert_eq!(site.look(0, 1, 2), AIR);
    assert_eq!(site.slot(HAND).count, 4);
}

#[test]
fn farmland_needs_water() {
    let mut site = Site::new();
    // Far enough from the water: 5 blocks.
    let row: Vec<At> = (1..=5).map(|x| site.put(x, 0, 0, FARMLAND)).collect();
    site.put(0, 0, 0, WATER);
    site.turns(1);
    for at in &row[..4] {
        assert_eq!(look(&site.game, *at), WET);
    }
    assert_eq!(look(&site.game, row[4]), DIRT, "nothing grows there");

    // Without water it dries, and only a crop keeps it.
    site.put(0, 0, 0, STONE);
    site.put(1, 1, 0, WHEAT);
    site.turns(3);
    let states = [look(&site.game, row[0]), look(&site.game, row[1])];
    assert!(
        states.iter().all(|state| (FARMLAND..WET).contains(state)),
        "{states:?}"
    );
    site.turns(8);
    assert_eq!(look(&site.game, row[0]), FARMLAND);
    assert_eq!(look(&site.game, row[1]), DIRT);
    site.put(1, 1, 0, AIR);
    site.turns(1);
    assert_eq!(look(&site.game, row[0]), DIRT);
}

#[test]
fn falling_on_farmland_ruins_it() {
    let mut site = Site::new();
    let field = site.put(2, 0, 0, WET);
    site.put(2, 1, 0, with(WHEAT, Property::Age, 7));
    let [x, y, z] = above(field);
    let y = y - 0.0625;
    let jump = |site: &mut Site, height: f64| {
        for (y, ground) in [(y, true), (y + height, false), (y + 0.3, false), (y, true)] {
            site.client.write(
                mc_core::generated::ids::packet::play::serverbound::MOVE_PLAYER_POS,
                |p| {
                    use mc_core::bytes::Put;
                    [x, y, z].iter().for_each(|&c| p.f64(c));
                    p.u8(ground.into());
                },
            );
        }
        site.client.read();
    };
    for _ in 0..40 {
        jump(&mut site, 0.45);
    }
    assert_eq!(look(&site.game, field), WET, "small steps do no harm");
    jump(&mut site, 1.6);
    assert_eq!(look(&site.game, field), DIRT);
    assert_eq!(site.look(2, 1, 0), AIR, "the crop has nothing to stand on");
    assert_eq!(site.lying(item::WHEAT) + site.count(item::WHEAT) as i32, 1);
}

#[test]
fn crops_need_light() {
    let mut site = Site::new();
    site.field(WHEAT);
    for x in -4..=4 {
        for z in -4..=4 {
            site.put(x, 3, z, STONE);
        }
    }
    site.turns(20);
    assert!(
        site.plants().iter().all(|&state| state == WHEAT),
        "it is dark"
    );
    // 14 minus the distance is enough up to 5 blocks away.
    site.put(4, 2, 4, END_ROD); // as bright as a torch, and can float
    site.turns(100);
    for x in -4..=4 {
        for z in -4..=4i32 {
            let away = 4 - x + 4 - z + 1;
            let state = site.look(x, 1, z);
            if (x, z) != (0, 0) {
                assert_eq!(state > WHEAT, away <= 5, "{x} {z}");
            }
        }
    }
    // Glass lets the light through.
    (-4..=4).for_each(|x| {
        site.put(x, 3, -4, GLASS);
    });
    site.turns(60);
    assert!((-4..=4).all(|x| site.look(x, 1, -4) > WHEAT));
}

#[test]
fn stems_grow_fruit() {
    let mut site = Site::new();
    site.put(0, 0, 0, WATER);
    let stem = site.put(2, 1, 0, with(PUMPKIN_STEM, Property::Age, 7));
    site.put(2, 0, 0, WET);
    site.turns(60);
    assert_eq!(
        look(&site.game, stem),
        with(PUMPKIN_STEM, Property::Age, 7),
        "only stone around"
    );
    let sides = [(3, 0), (1, 0), (2, 1), (2, -1)];
    for (x, z) in sides {
        site.put(x, 0, z, DIRT);
    }
    site.turns(80);
    let fruit: Vec<_> = sides
        .iter()
        .filter(|(x, z)| site.look(*x, 1, *z) == PUMPKIN)
        .collect();
    assert_eq!(fruit.len(), 1);
    let &(x, z) = fruit[0];
    let attached = look(&site.game, stem);
    assert_eq!(Block::of(attached).default, ATTACHED_PUMPKIN_STEM);
    let direction =
        [(0, -1), (0, 1), (-1, 0), (1, 0)][usize::from(get(attached, Property::Facing))];
    assert_eq!(direction, (x - 2, z));

    // Without the fruit it starts again.
    let fruit = site.beside(x, 1, z);
    site.client.command("gamemode creative");
    site.client.dig(fruit);
    site.client.read();
    assert_eq!(look(&site.game, stem), with(PUMPKIN_STEM, Property::Age, 7));
}

#[test]
fn saplings_become_trees() {
    for (sapling, log, leaves, heights) in [
        (OAK_SAPLING, OAK_LOG, OAK_LEAVES, 4..=6),
        (BIRCH_SAPLING, BIRCH_LOG, BIRCH_LEAVES, 5..=7),
        (JUNGLE_SAPLING, JUNGLE_LOG, JUNGLE_LEAVES, 4..=12),
        (SPRUCE_SAPLING, SPRUCE_LOG, SPRUCE_LEAVES, 5..=8),
    ] {
        let mut site = Site::new();
        site.client.stand(above(site.beside(-4, 0, -4)), 0.0, 0.0);
        site.put(0, 0, 0, GRASS_BLOCK);
        site.put(0, 1, 0, sapling);
        let blocked = site.put(0, 4, 0, STONE);
        site.turns(60);
        assert_eq!(
            Block::of(site.look(0, 1, 0)).default,
            sapling,
            "no space for it"
        );
        put(&site.game, blocked, AIR);
        let mut told = Vec::new();
        while Block::of(site.look(0, 1, 0)).default == sapling {
            told = site.client.skip(TURN / 4);
        }
        let height = (1..20).take_while(|&y| site.look(0, y, 0) == log).count();
        assert!(heights.contains(&height), "{height}");
        assert_eq!(site.look(0, 0, 0), DIRT);
        let leaves = with(leaves, Property::Steps, 0); // something holds them
        assert_eq!(site.look(0, height as i32 + 1, 0), leaves);
        let count = (-3..=3)
            .flat_map(|x| (1..16).flat_map(move |y| (-3..=3).map(move |z| (x, y, z))))
            .filter(|&(x, y, z)| site.look(x, y, z) == leaves)
            .count();
        assert!((30..=130).contains(&count), "{count} leaves");
        // Clients learn all of it at once.
        let sections = told
            .iter()
            .filter(|p| p.0 == clientbound::SECTION_BLOCKS_UPDATE);
        let mut blocks = 0;
        for (_, contents) in sections {
            let mut p = mc_core::bytes::Reader(contents);
            let section = p.i64().unwrap();
            let (sx, sz, sy) = (section >> 42, section << 22 >> 42, section << 44 >> 44);
            for _ in 0..p.varint().unwrap() {
                let entry = p.varint().unwrap();
                let at = (
                    (sx as i32) << 4 | entry >> 8 & 15,
                    (sy as i32) << 4 | entry & 15,
                    (sz as i32) << 4 | entry >> 4 & 15,
                );
                assert_eq!(look(&site.game, at), (entry >> 12) as u16);
                blocks += 1;
            }
        }
        assert_eq!(blocks, height + count + 1);
    }
}

/// Only what is stored can grow, and wild plants are not.
#[test]
fn harvested_wild_cane_grows_back() {
    let mut site = Site::new();
    let (x, y, z) = {
        let terrain = site.game.borrow().world.terrain;
        let mut places = (0..4000).flat_map(|x| (0..40).map(move |z| (x, z)));
        let is_cane = |&(x, z): &(i32, i32)| {
            (SUGAR_CANE + 2..SUGAR_CANE + 5).contains(&terrain.column(x, z).plant)
        };
        let (x, z) = places.find(is_cane).unwrap();
        (x, i32::from(terrain.column(x, z).ground) + 1, z)
    };
    site.client.command("gamemode creative");
    site.client.stand(
        [f64::from(x) + 0.5, f64::from(y) + 5.0, f64::from(z) + 0.5],
        0.0,
        0.0,
    );
    site.client.read();
    let height = |site: &Site| {
        let is_cane = |y: &i32| Block::of(look(&site.game, (x, *y, z))).is(Block::of(SUGAR_CANE));
        (y..y + 9).take_while(is_cane).count()
    };
    assert!(height(&site) >= 2);
    site.client.dig((x, y + 1, z));
    site.client.read();
    assert_eq!(height(&site), 1);
    site.turns(150);
    assert_eq!(height(&site), 3);
}

/// Both halves of wild plants are only there together, whichever of them someone breaks.
#[test]
fn high_wild_plants_break_as_a_whole() {
    let mut site = Site::new();
    site.client.command("gamemode creative");
    let terrain = site.game.borrow().world.terrain;
    for (plant, rest) in [(TALL_GRASS, AIR), (ROSE_BUSH, AIR), (TALL_SEAGRASS, WATER)] {
        for half in 0..2 {
            let mut places = (0..400_000).map(|i| (i % 400 - 200 + half * 400, i / 400));
            let is_plant = |&(x, z): &(i32, i32)| {
                let ground = i32::from(terrain.column(x, z).ground);
                terrain.block(x, ground + 1, z) == plant
            };
            let (x, z) = places.find(is_plant).unwrap();
            let y = i32::from(terrain.column(x, z).ground) + 1;
            let upper = with(plant, Property::Tall, 0);
            assert_eq!(look(&site.game, (x, y + 1, z)), upper);
            site.client.stand(above((x, y + 2, z)), 0.0, 0.0);
            site.client.read();
            site.client.dig((x, y + half, z));
            site.client.read();
            let left = [y, y + 1].map(|y| look(&site.game, (x, y, z)));
            assert_eq!(left, [rest; 2], "{plant} {half}");
        }
    }
}

#[test]
fn kelp_and_vines_grow() {
    let mut site = Site::new();
    site.client.command("gamemode creative");
    site.client.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
    const DEEP: i32 = 12;
    for y in 1..=DEEP {
        site.put(0, y, 0, WATER);
    }
    let kelp = site.put(0, 1, 0, KELP);
    site.put(4, 20, 0, STONE);
    let vine = site.put(4, 19, 0, WEEPING_VINES);
    let count = |site: &Site, (x, y, z): At, way: i32, body: u16| {
        let is_body = |i: &i32| look(&site.game, (x, y + way * i, z)) == body;
        (0..30).take_while(is_body).count() as i32
    };
    site.turns(20);
    let young = count(&site, kelp, 1, KELP_PLANT);
    assert!((1..DEEP - 1).contains(&young), "{young}");
    site.turns(400);
    let (long, top) = (count(&site, kelp, 1, KELP_PLANT), kelp.1 + DEEP - 1);
    assert_eq!(long, DEEP - 1, "up to the surface");
    assert!((KELP + 1..=KELP + 25).contains(&look(&site.game, (kelp.0, top, kelp.2))));
    assert_eq!(look(&site.game, (kelp.0, top + 1, kelp.2)), AIR);
    assert!(count(&site, vine, -1, WEEPING_VINES_PLANT) > 10);

    // What is cut off grows again, and faster with bone meal.
    site.client.dig((kelp.0, kelp.1 + 2, kelp.2));
    site.client.read();
    assert_eq!(count(&site, kelp, 1, KELP_PLANT), 1);
    site.give(HAND, item::BONE_MEAL, 5);
    site.client.click(kelp, UP, TOP);
    site.client.read();
    assert_eq!(count(&site, kelp, 1, KELP_PLANT), 2);
}

#[test]
fn sugar_cane_and_cactuses_grow_up() {
    let mut site = Site::new();
    site.put(-3, 0, 0, SAND);
    site.put(-4, -1, 0, STONE);
    site.put(-4, 0, 0, WATER);
    let cane = site.put(-3, 1, 0, SUGAR_CANE);
    site.put(3, 0, 0, SAND);
    let cactus = site.put(3, 1, 0, CACTUS);
    let height = |site: &Site, (x, y, z): At, kind: u16| {
        let same = |y: &i32| Block::of(look(&site.game, (x, *y, z))).default == kind;
        (y..y + 9).take_while(same).count()
    };
    let mut turns = 0;
    while height(&site, cane, SUGAR_CANE) + height(&site, cactus, CACTUS) < 6 {
        site.turns(1);
        turns += 1;
        assert!(turns < 300);
        // Sometimes it blooms, and doesn't grow any more then.
        let top = height(&site, cactus, CACTUS) as i32;
        let top = (cactus.0, cactus.1 + top, cactus.2);
        if look(&site.game, top) == CACTUS_FLOWER {
            put(&site.game, top, AIR);
        }
    }
    // 16 turns for each of two blocks, but it depends on luck.
    assert!(turns > 10, "{turns}");
    site.turns(200);
    assert_eq!(height(&site, cane, SUGAR_CANE), 3);
    assert_eq!(height(&site, cactus, CACTUS), 3);

    // Without water, the sugar cane breaks as soon as something changes beside it.
    site.client.command("gamemode creative");
    site.client.stand(above(site.beside(-2, 0, 0)), 0.0, 0.0);
    site.give(HAND, item::STONE, 5);
    site.client.click(site.beside(-4, -1, 0), UP, TOP);
    site.client.read();
    assert_eq!(site.look(-4, 0, 0), STONE);
    assert_eq!(height(&site, cane, SUGAR_CANE), 3);
    site.client.click(site.beside(-3, 0, 1), UP, TOP);
    site.client.read();
    assert_eq!(height(&site, cane, SUGAR_CANE), 0);
    assert_eq!(
        site.lying(item::SUGAR_CANE) + site.count(item::SUGAR_CANE) as i32,
        3
    );

    // A block beside a cactus breaks it.
    site.client.stand(above(site.beside(1, 0, 1)), 0.0, 0.0);
    site.client.click(site.beside(2, 0, 0), UP, TOP);
    site.client.read();
    assert_eq!(height(&site, cactus, CACTUS), 0);
    assert!(site.lying(item::CACTUS) + site.count(item::CACTUS) as i32 >= 3);
    // And none can be placed there.
    site.give(HAND, item::CACTUS, 1);
    site.client.click(site.beside(3, 0, 0), UP, TOP);
    site.client.read();
    assert_eq!(site.look(3, 1, 0), AIR);
}

#[test]
fn grass_spreads_and_withers() {
    let mut site = Site::new();
    for x in -4..=4 {
        for z in -4..=4 {
            site.put(x, 0, z, if x == -4 { GRASS_BLOCK } else { DIRT });
        }
    }
    let covered = site.put(4, 1, 4, STONE);
    site.turns(80);
    let grass = |site: &Site| {
        let places = (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z)));
        places
            .filter(|&(x, z)| site.look(x, 0, z) == GRASS_BLOCK)
            .count()
    };
    assert_eq!(grass(&site), 80);
    assert_eq!(site.look(4, 0, 4), DIRT);
    put(&site.game, covered, AIR);
    site.put(0, 1, 0, STONE);
    site.put(1, 1, 0, GLASS);
    site.turns(20);
    assert_eq!(site.look(4, 0, 4), GRASS_BLOCK);
    assert_eq!(site.look(0, 0, 0), DIRT);
    assert_eq!(site.look(1, 0, 0), GRASS_BLOCK);
}

#[test]
fn the_ground_grows_over_and_withers_too() {
    let mut site = Site::new();
    let (x, y, z) = site.game.borrow().spawn;
    let ground = y - 1;
    assert_eq!(look(&site.game, (x, ground, z)), GRASS_BLOCK);
    // The platform of the site is not in the way, because it is only made of stone.
    for dx in -4..=4 {
        for dz in -4..=4 {
            put(&site.game, (x + dx, 200, z + dz), AIR);
        }
    }
    site.client.stand(
        [f64::from(x) + 6.5, f64::from(y) + 9.0, f64::from(z)],
        0.0,
        0.0,
    );
    put(&site.game, (x, ground, z), AIR);
    put(&site.game, (x + 2, y, z), STONE);
    let below = (x, ground - 1, z);
    assert_eq!(look(&site.game, below), DIRT);
    site.turns(80);
    assert_eq!(look(&site.game, below), GRASS_BLOCK);
    assert_eq!(look(&site.game, (x + 2, ground, z)), DIRT);
}

#[test]
fn bone_meal_helps() {
    let mut site = Site::new();
    site.field(WHEAT);
    let floor = site.beside(0, 0, 0);
    site.client.stand(above(floor), 0.0, 0.0);
    site.give(HAND, item::BONE_MEAL, 64);
    let at = site.beside(1, 1, 0);
    let mut used = 0;
    while look(&site.game, at) < WHEAT + 7 {
        let before = look(&site.game, at);
        site.client.click(at, UP, TOP);
        site.client.read();
        let grown = look(&site.game, at) - before;
        assert!((2..=5).contains(&grown) || look(&site.game, at) == WHEAT + 7);
        used += 1;
    }
    assert_eq!(site.slot(HAND).count, 64 - used);
    site.client.click(at, UP, TOP);
    site.client.read();
    assert_eq!(site.slot(HAND).count, 64 - used, "it is ripe already");

    // A sapling takes a few tries.
    site.put(-3, 0, -3, DIRT);
    let sapling = site.put(-3, 1, -3, BIRCH_SAPLING);
    for x in -4..=-2 {
        for z in -4..=-2 {
            if (x, z) != (-3, -3) {
                site.put(x, 1, z, AIR);
            }
        }
    }
    let mut tries = 0;
    while look(&site.game, sapling) != BIRCH_LOG {
        site.client.click(sapling, UP, TOP);
        site.client.read();
        tries += 1;
        assert!(tries < 40);
    }

    // On grass, it makes more grass and flowers.
    let mut site = Site::new();
    for x in -4..=4 {
        for z in -4..=4 {
            site.put(x, 0, z, GRASS_BLOCK);
        }
    }
    site.give(HAND, item::BONE_MEAL, 64);
    site.client.click(site.beside(1, 0, 1), UP, TOP);
    let told = site.client.read();
    assert!(told.iter().any(|p| p.0 == clientbound::LEVEL_EVENT));
    let kinds = [SHORT_GRASS, DANDELION, POPPY];
    let count = |kinds: &[u16]| {
        site.plants()
            .iter()
            .filter(|state| kinds.contains(state))
            .count()
    };
    assert!((15..70).contains(&count(&kinds)), "{}", count(&kinds));
    assert!(count(&kinds[1..]) > 0);
    assert_eq!(count(&kinds) + count(&[AIR]), 80);
}

#[test]
fn outdated_changes_have_no_turn() {
    // The same crop again and again in the same place, each stored as a change of its own.
    let mut site = Site::new();
    site.field(WHEAT);
    for _ in 0..15 {
        for x in -4..=4 {
            for z in -4..=4 {
                if (x, z) != (0, 0) {
                    site.put(x, 1, z, AIR);
                    site.put(x, 1, z, WHEAT);
                }
            }
        }
    }
    site.turns(6);
    let grown: u32 = site
        .plants()
        .iter()
        .map(|&s| u32::from(get(s, Property::Age)))
        .sum();
    // One stage each on average.
    assert!((55..110).contains(&grown), "{grown} stages");
}

/// A few blocks in the air.
struct Few(Vec<(Pos, u16)>);

impl Blocks for Few {
    fn block(&mut self, at: Pos) -> u16 {
        self.0
            .iter()
            .find(|(place, _)| *place == at)
            .map_or(AIR, |(_, state)| *state)
    }
}

#[test]
fn growth_depends_on_the_surroundings() {
    let at = Pos { x: 0, y: 1, z: 0 };
    let field = |state: u16, crop: &dyn Fn(i32, i32) -> u16| {
        let places = (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z)));
        let blocks = places.flat_map(|(x, z)| {
            [
                (Pos { x, y: 0, z }, state),
                (Pos { x, y: 1, z }, crop(x, z)),
            ]
        });
        growth_speed(&mut Few(blocks.collect()), Block::of(WHEAT), at)
    };
    assert_eq!(field(WET, &|_, _| AIR), 10.0);
    assert_eq!(field(FARMLAND, &|_, _| AIR), 4.0);
    assert_eq!(field(WET, &|_, _| WHEAT), 5.0);
    assert_eq!(
        field(WET, &|x, _| if x == 0 { WHEAT } else { CARROTS }),
        10.0,
        "in rows"
    );
    assert_eq!(field(DIRT, &|_, _| AIR), 1.0);
    assert!(smothers(STONE) && smothers(WATER) && !smothers(GLASS) && !smothers(OAK_LEAVES));
    assert!(!smothers(SNOW) && smothers(SNOW + 1));
}

/// Everything that grows wild has what it needs. Otherwise it would break as soon as something
/// changes beside it.
#[test]
fn wild_plants_can_stay() {
    let site = Site::new();
    let world = &mut site.game.borrow_mut().world;
    let mut counts = std::collections::BTreeMap::new();
    let mut columns = [Column::EMPTY; 256];
    let mut kelp = [0; 26];
    let mut cane = [0; 16];
    const CHUNKS: i32 = 60;
    for chunk_x in -CHUNKS / 2..CHUNKS / 2 {
        for chunk_z in -CHUNKS / 2..CHUNKS / 2 {
            // Different regions, and different edges between chunks
            let (x, z) = (chunk_x * 16 * 7, chunk_z * 16 * 5);
            world.terrain.chunk(x, z, &mut columns);
            for (i, column) in columns.iter().enumerate() {
                let (x, z) = (x + i as i32 % 16, z + i as i32 / 16);
                let y = i32::from(column.ground) + 1;
                if (KELP..=KELP + 25).contains(&column.plant) {
                    kelp[usize::from(column.plant - KELP)] += 1;
                    let is_kelp = |state| Block::of(state).is(Block::of(KELP));
                    let mut up = (y..).skip_while(|&y| world.block(Pos { x, y, z }) == KELP_PLANT);
                    let top = up.next().unwrap();
                    assert_eq!(top - y + 1, i32::from(column.plant - KELP));
                    assert!(is_kelp(world.block(Pos { x, y: top, z })));
                    assert_eq!(world.block(Pos { x, y: top + 1, z }), WATER);
                    continue;
                }
                if (SUGAR_CANE..=SUGAR_CANE + 15).contains(&column.plant) {
                    let height = i32::from(column.plant - SUGAR_CANE);
                    cane[height as usize] += 1;
                    let at = |up: i32| Pos { x, y: y + up, z };
                    assert!((0..height).all(|up| world.block(at(up)) == SUGAR_CANE));
                    assert_eq!(world.block(at(height)), AIR);
                    assert!(Draft::new(world).can_grow(at(0), SUGAR_CANE));
                    continue;
                }
                if column.plant == AIR || world.block(Pos { x, y, z }) != column.plant {
                    continue; // nothing, or below a tree
                }
                if Block::of(column.plant).get(column.plant, Property::Tall) == Some(1) {
                    let upper = with(column.plant, Property::Tall, 0);
                    assert_eq!(world.block(Pos { x, y: y + 1, z }), upper);
                }
                *counts.entry(column.plant).or_insert(0) += 1;
                let at = Pos { x, y, z };
                assert_eq!(world.block(Pos { y: y - 1, ..at }), column.top());
                let needs_soil = Block::of(column.plant).soil != 0;
                let can_stay = !needs_soil || Draft::new(world).can_grow(at, column.plant);
                assert!(can_stay, "{} at {at:?}", column.plant);
            }
        }
    }
    let count = |plant: u16| counts.get(&plant).copied().unwrap_or(0);
    println!("{counts:?} {kelp:?} {cane:?}");
    assert!(kelp[0] == 0 && kelp[1..=10].iter().all(|&count| count > 100));
    assert_eq!(kelp[11..].iter().sum::<i32>(), 0);
    assert!(count(SEAGRASS) > 1000);
    let chunks = CHUNKS * CHUNKS;
    assert!((chunks / 100..chunks / 10).contains(&count(PUMPKIN)));
    assert!(count(SWEET_BERRY_BUSH + 3) > 0);
    let all: i32 = cane.iter().sum();
    assert!((chunks / 20..chunks).contains(&all));
    assert!(all == cane[2] + cane[3] + cane[4]);
    assert!(cane[2] > cane[3] && cane[3] > cane[4] && cane[4] > 0);
    let all = [
        AZURE_BLUET,
        CORNFLOWER,
        RED_TULIP,
        LILY_OF_THE_VALLEY,
        DANDELION,
        POPPY,
        OXEYE_DAISY,
        TALL_GRASS,
        SUNFLOWER,
        LILAC,
        ROSE_BUSH,
        PEONY,
        LARGE_FERN,
        FERN,
        BUSH,
        BROWN_MUSHROOM,
        RED_MUSHROOM,
        SHORT_DRY_GRASS,
        TALL_DRY_GRASS,
        TALL_SEAGRASS,
    ];
    let missing: Vec<u16> = all.into_iter().filter(|&plant| count(plant) == 0).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn copper_weathers() {
    let mut site = Site::new();
    let block = site.put(0, 1, 2, COPPER_BLOCK);
    let waxed = site.put(0, 3, -4, WAXED_COPPER_BLOCK);
    let upper = with(COPPER_DOOR, Property::Tall, 0);
    site.put(4, 1, -4, with(COPPER_DOOR, Property::Tall, 1));
    site.put(4, 2, -4, upper);
    let single = |kind: u16| Block::of(kind).default;
    site.put(-4, 1, -4, with(COPPER_CHEST, Property::Chest, 1));
    site.put(-3, 1, -4, with(COPPER_CHEST, Property::Chest, 2));
    let ages = [
        COPPER_BLOCK,
        EXPOSED_COPPER,
        WEATHERED_COPPER,
        OXIDIZED_COPPER,
    ];
    let (mut turns, mut times) = (0, Vec::new());
    for next in &ages[1..] {
        while look(&site.game, block) != *next {
            let now = look(&site.game, block);
            assert!(ages.contains(&now));
            site.turns(1);
            turns += 1;
            assert!(turns < 600, "{now} {times:?}");
        }
        times.push(turns);
    }
    // One in 23 turns to begin with, and one in 18 later, if it is alone.
    assert!(turns > 15, "{times:?}");
    site.turns(300);
    assert_eq!(look(&site.game, block), OXIDIZED_COPPER);
    assert_eq!(look(&site.game, waxed), WAXED_COPPER_BLOCK);
    // Both halves of doors and chests go together.
    let [lower, upper] = [1, 2].map(|y| site.look(4, y, -4));
    assert_eq!([lower, upper].map(single), [OXIDIZED_COPPER_DOOR; 2]);
    assert_eq!(
        (get(lower, Property::Tall), get(upper, Property::Tall)),
        (1, 0)
    );
    let halves = [-4, -3].map(|x| site.look(x, 1, -4));
    assert_eq!(halves.map(single), [OXIDIZED_COPPER_CHEST; 2]);
    assert_eq!(halves.map(|half| get(half, Property::Chest)), [1, 2]);
}

#[test]
fn copper_waits_for_its_neighbours() {
    let mut site = Site::new();
    // The one in the middle is older, and the others keep it from going on.
    for x in -2..=2 {
        site.put(x, 1, 0, if x == 0 { EXPOSED_COPPER } else { COPPER_BLOCK });
    }
    let mut last = 0;
    for _ in 0..3000 {
        site.turns(1);
        let ages = [-2, -1, 0, 1, 2].map(|x| mc_core::copper::age(site.look(x, 1, 0)).unwrap());
        let (least, most) = (ages.iter().min().unwrap(), ages.iter().max().unwrap());
        assert!(most - least <= 1, "{ages:?}");
        last = *least;
        if last == 3 {
            break;
        }
    }
    assert_eq!(last, 3);
}

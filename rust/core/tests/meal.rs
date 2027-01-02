//! What bone meal does to all kinds of plants, and how bamboo and a few others grow.

mod common;

use common::site::{At, Site, above, look, put};
use mc_core::{
    blocks::{Block, Draft, Pos, Property},
    generated::ids::{block::*, item, packet::play::clientbound},
};

/// How often each block has its turn, in ticks.
const TURN: u32 = 1370;
const UP: i32 = 1;
const TOP: [f32; 3] = [0.5, 1.0, 0.5];
/// The place in the inventory that the player holds.
const HAND: usize = 36;

fn get(state: u16, property: Property) -> u8 {
    Block::of(state).get(state, property).unwrap()
}

fn with(state: u16, property: Property, value: u8) -> u16 {
    Block::of(state).with(state, property, value)
}

fn kind(state: u16) -> u16 {
    Block::of(state).default
}

impl Site {
    /// A wide platform of something, where the player stands at one side.
    fn ground(state: u16, seed: u32) -> Self {
        let mut site = Self::new();
        site.game.borrow_mut().shuffle(seed);
        for x in -6..=6 {
            for z in -6..=6 {
                put(&site.game, site.beside(x, 0, z), state);
            }
        }
        site.client.stand(above(site.beside(-3, 0, -3)), 0.0, 0.0);
        site.give(HAND, item::BONE_MEAL, 64);
        site
    }

    fn put(&self, x: i32, y: i32, z: i32, state: u16) -> At {
        let at = self.beside(x, y, z);
        put(&self.game, at, state);
        at
    }

    fn look(&self, x: i32, y: i32, z: i32) -> u16 {
        look(&self.game, self.beside(x, y, z))
    }

    /// Uses bone meal on a block. Returns whether that did anything.
    fn feed(&mut self, at: At) -> bool {
        self.client.read();
        self.give(HAND, item::BONE_MEAL, 64);
        self.client.click(at, UP, TOP);
        let told = self.client.wait(1);
        let has_grown = told.iter().any(|p| p.0 == clientbound::LEVEL_EVENT);
        assert_eq!(self.slot(HAND).count, 64 - u8::from(has_grown));
        has_grown
    }

    /// All blocks around the middle but air.
    fn scene(&self) -> Vec<(At, u16)> {
        let around = (-7..=7).flat_map(|x| (-7..=7).map(move |z| (x, z)));
        let places = around.flat_map(|(x, z)| (0..30).map(move |y| (x, y, z)));
        places
            .map(|(x, y, z)| (self.beside(x, y, z), self.look(x, y, z)))
            .filter(|(_, state)| *state != AIR)
            .collect()
    }

    /// Nothing changes any more when blocks look at their neighbours again.
    fn check(&self) {
        for ((x, y, z), state) in self.scene() {
            let mut game = self.game.borrow_mut();
            let mut draft = Draft::new(&mut game.world);
            draft.look_again(Pos { x, y, z });
            for (at, new) in draft.finish().iter() {
                let old = look_at(&mut game.world, at);
                assert_eq!(
                    Block::of(old).default,
                    Block::of(new).default,
                    "{at:?} beside {state}"
                );
                assert_eq!(old, new, "{at:?} beside {state} at {x} {y} {z}");
            }
        }
    }

    fn number(&self, is: impl Fn(u16) -> bool) -> usize {
        self.scene().iter().filter(|(_, state)| is(*state)).count()
    }

    fn lying(&self) -> Vec<(u16, u8)> {
        let game = self.game.borrow();
        let items = game.pile.items().iter().flatten();
        items
            .map(|item| (item.stack.item, item.stack.count))
            .collect()
    }
}

fn look_at(world: &mut impl mc_core::blocks::Blocks, at: Pos) -> u16 {
    world.block(at)
}

#[test]
fn bamboo_grows_up() {
    const PARTS: i32 = 16;
    let bamboo = |site: &Site| -> Vec<u16> {
        let parts = (1..).map(|y| site.look(0, y, 0));
        parts.take_while(|&state| kind(state) == BAMBOO).collect()
    };
    let check = |parts: &[u16]| {
        let leaves: Vec<u8> = parts.iter().map(|&s| get(s, Property::Leaves)).collect();
        let first = [0, 1, 1, 2]; // what it looks like with up to four parts
        let expected = match parts.len() {
            count @ ..5 => first[..count].to_vec(),
            count => [&vec![0; count - 3][..], &[1, 2, 2]].concat(),
        };
        assert_eq!(leaves, expected);
        let ages: Vec<u8> = parts.iter().map(|&s| get(s, Property::Age)).collect();
        assert!(ages.iter().all(|&age| age == ages[0]), "{ages:?}");
        assert_eq!(ages.first() == Some(&1), parts.len() > 3, "{ages:?}");
    };

    // With bone meal, one or two parts at once.
    let mut heights = Vec::new();
    for seed in 0..6 {
        let mut site = Site::ground(STONE, seed);
        site.put(0, 0, 0, GRASS_BLOCK);
        let base = site.put(0, 1, 0, BAMBOO_SAPLING);
        let mut height = 1;
        while site.feed(base) {
            let parts = bamboo(&site);
            let more = parts.len() - height;
            assert!((1..=2).contains(&more), "{parts:?}");
            check(&parts);
            height = parts.len();
        }
        site.check();
        let parts = bamboo(&site);
        assert_eq!(get(*parts.last().unwrap(), Property::Stage), 1);
        heights.push(height);
    }
    assert!(heights.iter().all(|h| (12..=16).contains(h)), "{heights:?}");

    // By itself it takes longer, and it needs light.
    let mut site = Site::ground(STONE, 7);
    site.put(0, 0, 0, SAND);
    site.put(0, 1, 0, BAMBOO_SAPLING);
    site.client.skip(TURN * 8);
    let young = bamboo(&site);
    assert!((2..9).contains(&young.len()), "{}", young.len());
    check(&young);
    site.client.skip(TURN * 120);
    let old = bamboo(&site);
    assert!((12..=PARTS as usize).contains(&old.len()), "{}", old.len());
    site.check();

    let mut site = Site::ground(STONE, 7);
    site.put(0, 0, 0, SAND);
    site.put(0, 1, 0, BAMBOO_SAPLING);
    for x in -6..=6 {
        for z in -6..=6 {
            site.put(x, 9, z, STONE);
            if x.abs() == 6 || z.abs() == 6 {
                (1..9).for_each(|y| {
                    site.put(x, y, z, STONE);
                });
            }
        }
    }
    site.client.skip(TURN * 40);
    assert_eq!(site.look(0, 1, 0), BAMBOO_SAPLING);
}

#[test]
fn moss_spreads() {
    for (moss, plants, seeds) in [
        (
            MOSS_BLOCK,
            vec![
                SHORT_GRASS,
                TALL_GRASS,
                MOSS_CARPET,
                AZALEA,
                FLOWERING_AZALEA,
            ],
            0..6,
        ),
        (
            PALE_MOSS_BLOCK,
            vec![SHORT_GRASS, TALL_GRASS, PALE_MOSS_CARPET],
            6..12,
        ),
    ] {
        let mut seen = Vec::new();
        for seed in seeds {
            let mut site = Site::ground(STONE, seed);
            // Some of the ground is higher, and some of it isn't right for moss.
            site.put(1, 1, 0, DIRT);
            site.put(0, 0, 1, OAK_PLANKS);
            site.put(-1, 1, 0, OAK_LOG);
            let at = site.put(0, 0, 0, moss);
            assert!(site.feed(at));
            site.check();
            let mosses = site.number(|state| state == moss);
            // Between 5 x 5 and 7 x 7, without the corners and some of the edges.
            assert!((12..45).contains(&mosses), "{mosses}");
            assert_eq!(site.look(1, 1, 0), moss);
            assert_eq!(site.look(0, 0, 1), OAK_PLANKS);
            assert_eq!(site.look(0, 1, 1), AIR, "nothing grows on planks");
            assert_eq!(site.look(-1, 1, 0), OAK_LOG);
            let grown: Vec<u16> = (site.scene().iter())
                .map(|&(_, state)| kind(state))
                .filter(|state| ![moss, STONE, OAK_PLANKS, OAK_LOG].contains(state))
                .collect();
            assert!(grown.iter().all(|state| plants.contains(state)));
            let share = grown.len() as f32 / mosses as f32;
            assert!((0.25..1.1).contains(&share), "{share}");
            seen.extend(grown);
        }
        for plant in &plants[..plants.len().min(4)] {
            assert!(seen.contains(plant), "{plant}");
        }
    }
    let mut site = Site::ground(STONE, 0);
    let at = site.put(0, 0, 0, MOSS_BLOCK);
    site.put(0, 1, 0, GLASS);
    assert!(!site.feed(at), "there is no space");
}

#[test]
fn nylium_spreads_and_gets_covered() {
    for (nylium, usual, seed) in [
        (CRIMSON_NYLIUM, CRIMSON_ROOTS, 0),
        (WARPED_NYLIUM, WARPED_ROOTS, 20),
    ] {
        for seed in seed..seed + 8 {
            let mut site = Site::ground(nylium, seed);
            let at = site.beside(0, 0, 0);
            assert!(site.feed(at));
            site.check();
            let plants = site.number(|state| state != nylium && state != STONE);
            assert!((3..40).contains(&plants), "{plants}");
            assert!(site.number(|state| state == usual) > 0);
            let sprouts = site.number(|state| state == NETHER_SPROUTS);
            assert_eq!(sprouts > 0, nylium == WARPED_NYLIUM);
        }
    }

    // In rare cases, vines grow there as well.
    let mut site = Site::ground(WARPED_NYLIUM, 1);
    let at = site.beside(0, 0, 0);
    let mut tries = 0;
    while site.number(|state| kind(state) == TWISTING_VINES) == 0 {
        for (at, state) in site.scene() {
            if ![WARPED_NYLIUM, STONE].contains(&state) {
                put(&site.game, at, AIR);
            }
        }
        assert!(site.feed(at));
        tries += 1;
        assert!(tries < 1000);
    }
    assert!(tries > 5, "{tries}");
    site.check();

    let mut site = Site::ground(NETHERRACK, 0);
    let middle = site.beside(0, 0, 0);
    assert!(!site.feed(middle), "nothing is beside it");
    site.put(1, 0, 1, WARPED_NYLIUM);
    assert!(site.feed(middle));
    assert_eq!(site.look(0, 0, 0), WARPED_NYLIUM);
    site.put(-2, 0, 0, CRIMSON_NYLIUM);
    let mut kinds = Vec::new();
    for _ in 0..20 {
        let at = site.put(-1, 0, 0, NETHERRACK);
        assert!(site.feed(at));
        kinds.push(site.look(-1, 0, 0));
    }
    assert!(kinds.contains(&WARPED_NYLIUM) && kinds.contains(&CRIMSON_NYLIUM));
    let covered = site.put(-1, 0, 0, NETHERRACK);
    site.put(-1, 1, 0, STONE);
    assert!(!site.feed(covered));
}

#[test]
fn fungi_grow_huge() {
    for (fungus, ground, stem, hat) in [
        (
            CRIMSON_FUNGUS,
            CRIMSON_NYLIUM,
            CRIMSON_STEM,
            NETHER_WART_BLOCK,
        ),
        (WARPED_FUNGUS, WARPED_NYLIUM, WARPED_STEM, WARPED_WART_BLOCK),
    ] {
        let (mut lights, mut vines, mut heights) = (0, 0, Vec::new());
        for seed in 0..12 {
            let mut site = Site::ground(ground, seed);
            let base = site.put(0, 1, 0, fungus);
            let mut tries = 0;
            while look(&site.game, base) == fungus {
                assert!(site.feed(base));
                tries += 1;
                assert!(tries < 40);
            }
            for _ in 0..40 {
                site.client.wait(1);
            }
            site.check();
            let stems = site.number(|state| state == stem);
            let hats = site.number(|state| state == hat);
            assert!((4..=26).contains(&stems), "{stems}");
            assert!(hats > 15, "{hats} for {stems}");
            heights.push(stems);
            lights += site.number(|state| state == SHROOMLIGHT);
            let new = site.number(|state| kind(state) == WEEPING_VINES);
            vines += new;
            assert_eq!(new == 0, new == 0 || fungus == WARPED_FUNGUS && new > 0);
        }
        assert!(lights > 5, "{lights}");
        assert_eq!(vines > 5, fungus == CRIMSON_FUNGUS, "{vines}");
        assert!(heights.iter().max() > heights.iter().min());

        // It needs its own ground.
        let other = match ground {
            CRIMSON_NYLIUM => WARPED_NYLIUM,
            _ => CRIMSON_NYLIUM,
        };
        let mut site = Site::ground(other, 0);
        let base = site.put(0, 1, 0, fungus);
        assert!(!site.feed(base));
    }
}

#[test]
fn dripleaves_get_higher() {
    let mut heights = Vec::new();
    for seed in 0..12 {
        let mut site = Site::ground(CLAY, seed);
        let small = with(SMALL_DRIPLEAF, Property::Facing, 2);
        let wet = with(small, Property::Waterlogged, 0);
        let base = site.put(0, 1, 0, with(wet, Property::Tall, 1));
        let upper = site.put(0, 2, 0, with(small, Property::Tall, 0));
        // Both halves do the same.
        assert!(site.feed(if seed % 2 == 0 { base } else { upper }));
        site.check();
        assert_eq!(site.lying(), []);
        let parts = (1..10).map(|y| site.look(0, y, 0));
        let parts: Vec<u16> = parts.take_while(|&state| state != AIR).collect();
        let (leaf, stems) = parts.split_last().unwrap();
        assert_eq!(kind(*leaf), BIG_DRIPLEAF);
        assert!(stems.iter().all(|&state| kind(state) == BIG_DRIPLEAF_STEM));
        for (y, &part) in parts.iter().enumerate() {
            assert_eq!(get(part, Property::Facing), 2);
            assert_eq!(get(part, Property::Waterlogged) == 0, y == 0);
        }
        heights.push(parts.len());

        // From then on by one at a time, until something is in the way.
        let top = parts.len() as i32;
        site.put(0, top + 3, 0, STONE);
        assert!(site.feed(base));
        assert_eq!(kind(site.look(0, top + 1, 0)), BIG_DRIPLEAF);
        assert!(site.feed(site.beside(0, top + 1, 0)));
        assert!(!site.feed(base));
        assert_eq!(kind(site.look(0, top + 2, 0)), BIG_DRIPLEAF);
        assert_eq!(site.number(|state| kind(state) == BIG_DRIPLEAF), 1);
    }
    assert!(heights.contains(&2) && heights.contains(&5), "{heights:?}");
    assert!(heights.iter().all(|h| (2..=5).contains(h)));
}

#[test]
fn flowers_drop_or_spread() {
    let mut site = Site::ground(GRASS_BLOCK, 0);
    for (flower, item) in [
        (SUNFLOWER, item::SUNFLOWER),
        (LILAC, item::LILAC),
        (ROSE_BUSH, item::ROSE_BUSH),
        (PEONY, item::PEONY),
    ] {
        let at = site.put(0, 1, 0, with(flower, Property::Tall, 1));
        let upper = site.put(0, 2, 0, with(flower, Property::Tall, 0));
        assert!(site.feed(at));
        assert!(site.feed(upper));
        assert!(site.lying().contains(&(item, 1)));
    }
    site.put(0, 2, 0, AIR);
    for (flower, item) in [
        (PINK_PETALS, item::PINK_PETALS),
        (WILDFLOWERS, item::WILDFLOWERS),
    ] {
        let at = site.put(0, 1, 0, flower);
        let is_there = |site: &Site| site.lying().iter().any(|lying| lying.0 == item);
        for amount in 1..4 {
            assert!(site.feed(at));
            assert_eq!(get(site.look(0, 1, 0), Property::Amount), amount);
        }
        assert!(!is_there(&site));
        assert!(site.feed(at));
        assert!(is_there(&site));
    }

    // Bushes appear beside others.
    for (bush, new) in [
        (BUSH, BUSH),
        (FIREFLY_BUSH, FIREFLY_BUSH),
        (TALL_DRY_GRASS, SHORT_DRY_GRASS),
    ] {
        let at = site.put(0, 1, 0, bush);
        for _ in 0..4 {
            assert!(site.feed(at));
        }
        assert!(!site.feed(at), "all sides are full");
        for (x, z) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            assert_eq!(site.put(x, 1, z, AIR), site.beside(x, 1, z));
        }
        assert_eq!(site.number(|state| state == new && state != bush), 0);
    }
    let at = site.put(0, 1, 0, SHORT_DRY_GRASS);
    assert!(site.feed(at));
    assert_eq!(site.look(0, 1, 0), TALL_DRY_GRASS);
}

#[test]
fn what_hangs_gets_longer() {
    let mut site = Site::ground(GRASS_BLOCK, 0);
    let roof = site.put(0, 6, 0, ROOTED_DIRT);
    assert!(site.feed(roof));
    assert_eq!(kind(site.look(0, 5, 0)), HANGING_ROOTS);
    assert!(!site.feed(roof));

    let moss = site.put(0, 5, 0, PALE_HANGING_MOSS);
    for count in 1..5 {
        assert!(site.feed(moss));
        let ends = (1..6).rev().map(|y| site.look(0, y, 0));
        let ends: Vec<u8> = ends
            .take_while(|&state| kind(state) == PALE_HANGING_MOSS)
            .map(|state| get(state, Property::Tip))
            .collect();
        assert_eq!(ends.len(), count + 1);
        site.check();
        assert!(ends[..count].iter().all(|&tip| tip == 1) && ends[count] == 0);
    }
    assert!(!site.feed(moss), "it reached the ground");

    // Seeds of mangroves get ripe while they hang.
    (1..6).for_each(|y| {
        site.put(0, y, 0, AIR);
    });
    let leaves = site.put(0, 6, 0, with(MANGROVE_LEAVES, Property::Persistent, 0));
    assert!(site.feed(leaves));
    assert!(!site.feed(leaves));
    let seed = site.look(0, 5, 0);
    assert_eq!(kind(seed), MANGROVE_PROPAGULE);
    assert_eq!(get(seed, Property::Hanging), 0);
    assert_eq!(get(seed, Property::Age), 0);
    let at = site.beside(0, 5, 0);
    assert!(site.feed(at));
    assert_eq!(get(site.look(0, 5, 0), Property::Age), 1);
    site.client.skip(TURN * 5);
    assert_eq!(get(site.look(0, 5, 0), Property::Age), 4);
    assert!(!site.feed(at), "it is ripe");
    site.client.command("gamemode creative");
    site.client.dig(leaves);
    site.client.wait(1);
    assert_eq!(site.look(0, 5, 0), AIR);

    // Vines of the Nether grow by a few parts at once.
    let mut site = Site::ground(NETHERRACK, 3);
    let mut most = 0;
    for _ in 0..10 {
        (1..30).for_each(|y| {
            site.put(0, y, 0, AIR);
        });
        let vine = site.put(0, 1, 0, TWISTING_VINES);
        assert!(site.feed(vine));
        let new =
            site.number(|state| [TWISTING_VINES, TWISTING_VINES_PLANT].contains(&kind(state)));
        most = most.max(new);
        site.check();
        assert!(new > 1);
        assert!(site.feed(vine), "at the other end");
        let more =
            site.number(|state| [TWISTING_VINES, TWISTING_VINES_PLANT].contains(&kind(state)));
        assert!(more > new);
    }
    assert!(most > 4, "{most}");
}

#[test]
fn pitcher_plants_and_torchflowers_get_ripe() {
    let mut site = Site::ground(FARMLAND + 7, 0);
    let base = site.put(0, 1, 0, PITCHER_CROP);
    for age in 1..5 {
        assert!(site.feed(base));
        let [lower, upper] = [1, 2].map(|y| site.look(0, y, 0));
        assert_eq!(get(lower, Property::Age), age);
        assert_eq!(upper != AIR, age >= 3);
        site.check();
        if age >= 3 {
            assert_eq!(
                (kind(upper), get(upper, Property::Age)),
                (PITCHER_CROP, age)
            );
            assert_eq!(get(upper, Property::Tall), 0);
        }
    }
    assert!(!site.feed(base));
    site.put(2, 1, 0, PITCHER_CROP);
    site.put(2, 3, 0, STONE);
    site.put(2, 2, 0, STONE);
    let low = site.beside(2, 1, 0);
    assert!(site.feed(low) && site.feed(low));
    assert!(!site.feed(low), "there is no space for the upper half");

    let flower = site.put(0, 1, 2, TORCHFLOWER_CROP);
    assert!(site.feed(flower));
    assert_eq!(site.look(0, 1, 2), TORCHFLOWER_CROP + 1);
    assert!(site.feed(flower));
    assert_eq!(site.look(0, 1, 2), TORCHFLOWER);
    assert!(!site.feed(flower));

    // The same without help.
    let mut site = Site::ground(FARMLAND + 7, 1);
    site.put(0, 1, 0, PITCHER_CROP);
    site.put(3, 1, 0, TORCHFLOWER_CROP);
    site.client.skip(TURN * 60);
    assert_eq!(site.look(3, 1, 0), TORCHFLOWER);
    let [lower, upper] = [1, 2].map(|y| site.look(0, y, 0));
    assert_eq!(get(lower, Property::Age), 4);
    assert_eq!(upper, with(lower, Property::Tall, 0));
    site.check();
}

#[test]
fn life_below_water_grows() {
    let basin = |ground: u16, seed: u32| {
        let site = Site::ground(ground, seed);
        for x in -6..=6i32 {
            for z in -6..=6i32 {
                let is_wall = x.abs() == 6 || z.abs() == 6;
                for y in 1..4 {
                    site.put(x, y, z, if is_wall { GLASS } else { WATER });
                }
            }
        }
        site
    };
    let mut site = basin(SAND, 0);
    let floor = site.beside(0, 0, 0);
    assert!(site.feed(floor));
    site.check();
    let short = site.number(|state| state == SEAGRASS);
    assert!((10..90).contains(&short), "{short}");
    let tall = site.number(|state| kind(state) == TALL_SEAGRASS);
    assert!(tall > 0 && tall % 2 == 0, "{tall}");
    let grass = site.put(0, 1, 0, SEAGRASS);
    site.put(0, 2, 0, WATER);
    assert!(site.feed(grass));
    assert_eq!(kind(site.look(0, 2, 0)), TALL_SEAGRASS);

    let mut site = basin(BRAIN_CORAL_BLOCK, 1);
    let pickle = site.put(0, 1, 0, SEA_PICKLE);
    for _ in 0..5 {
        assert!(site.feed(pickle));
        assert_eq!(get(site.look(0, 1, 0), Property::Amount), 3);
    }
    site.check();
    let pickles = site.number(|state| kind(state) == SEA_PICKLE);
    assert!((3..=13).contains(&pickles), "{pickles}");
    let mut site = basin(STONE, 1);
    let pickle = site.put(0, 1, 0, SEA_PICKLE);
    assert!(!site.feed(pickle), "only on corals");
}

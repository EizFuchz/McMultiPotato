//! Large trees, trees from four saplings, and huge mushrooms.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{
    client::Packet,
    site::{At, Site, above, look, put},
};
use mc_core::{
    blocks::{Block, Property, flags},
    bytes::Reader,
    generated::ids::{block::*, item, packet::play::clientbound},
};

const UP: i32 = 1;
const TOP: [f32; 3] = [0.5, 1.0, 0.5];
/// The place in the inventory that the player holds.
const HAND: usize = 36;
/// Where the saplings are, as seen from the middle of the platform.
const BASE: (i32, i32) = (0, 0);

/// Blocks that clients were told about, and what is there in the end.
type Told = BTreeMap<At, u16>;

fn note(told: &mut Told, packets: &[Packet]) {
    for (id, contents) in packets {
        let mut p = Reader(contents);
        if *id == clientbound::BLOCK_UPDATE {
            let at = p.i64().unwrap();
            let at = (
                (at >> 38) as i32,
                (at << 52 >> 52) as i32,
                (at << 26 >> 38) as i32,
            );
            told.insert(at, p.varint().unwrap() as u16);
        } else if *id == clientbound::SECTION_BLOCKS_UPDATE {
            let section = p.i64().unwrap();
            let (sx, sz, sy) = (section >> 42, section << 22 >> 42, section << 44 >> 44);
            for _ in 0..p.varint().unwrap() {
                let entry = p.varint().unwrap();
                let at = (
                    (sx as i32) << 4 | entry >> 8 & 15,
                    (sy as i32) << 4 | entry & 15,
                    (sz as i32) << 4 | entry >> 4 & 15,
                );
                told.insert(at, (entry >> 12) as u16);
            }
        }
    }
}

/// A platform with some ground in the middle, and one or four plants on it.
fn garden(plant: u16, is_square: bool, ground: u16, seed: u32) -> Site {
    let mut site = Site::new();
    site.game.borrow_mut().shuffle(seed);
    site.client.stand(above(site.beside(-3, 0, -3)), 0.0, 0.0);
    for (x, z) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        put(&site.game, site.beside(x, 0, z), ground);
        if is_square || (x, z) == BASE {
            put(&site.game, site.beside(x, 1, z), plant);
        }
    }
    site
}

/// Uses bone meal until something large grows, or until it was tried often enough.
fn fertilise(site: &mut Site) -> Option<Told> {
    let base = site.beside(0, 1, 0);
    let before = Block::of(look(&site.game, base)).default;
    site.client.read();
    for _ in 0..40 {
        site.give(HAND, item::BONE_MEAL, 64);
        site.client.click(base, UP, TOP);
        let mut told = Told::new();
        note(&mut told, &site.client.wait(1));
        if Block::of(look(&site.game, base)).default != before {
            for _ in 0..60 {
                note(&mut told, &site.client.wait(1));
            }
            return Some(told);
        }
    }
    None
}

/// Everything around the plant that isn't the platform.
fn scene(site: &Site) -> Told {
    let places =
        (-12..=13).flat_map(|x| (0..50).flat_map(move |y| (-12..=13).map(move |z| (x, y, z))));
    let states = places.map(|(x, y, z)| {
        let at = site.beside(x, y, z);
        (at, look(&site.game, at))
    });
    states
        .filter(|(_, state)| ![AIR, STONE].contains(state))
        .collect()
}

fn is_log(state: u16) -> bool {
    Block::of(state).has(flags::LOG)
}

/// The leaves that are too far away from all logs, so that they would wither.
fn loose(scene: &Told) -> usize {
    const MOST: usize = 6;
    let is_leaf = |state: u16| Block::of(state).get(state, Property::Steps).is_some();
    let logs = scene.iter().filter(|(_, state)| is_log(**state));
    let mut edge: BTreeSet<At> = logs.map(|(&at, _)| at).collect();
    let mut held = BTreeSet::new();
    for _ in 0..MOST {
        let sides = |&(x, y, z): &At| {
            let sides = [
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ];
            sides.map(|(dx, dy, dz)| (x + dx, y + dy, z + dz))
        };
        let next = edge.iter().flat_map(sides);
        let next = next.filter(|at| scene.get(at).is_some_and(|&state| is_leaf(state)));
        edge = next.filter(|at| !held.contains(at)).collect();
        held.extend(edge.iter().copied());
    }
    let leaves = scene.values().filter(|&&state| is_leaf(state));
    leaves.count() - held.len()
}

#[test]
fn all_saplings_grow() {
    for (sapling, is_square, log, leaves, heights, sizes) in [
        (
            ACACIA_SAPLING,
            false,
            ACACIA_LOG,
            ACACIA_LEAVES,
            1..=9,
            25..=120,
        ),
        (
            CHERRY_SAPLING,
            false,
            CHERRY_LOG,
            CHERRY_LEAVES,
            3..=8,
            60..=420,
        ),
        (
            DARK_OAK_SAPLING,
            true,
            DARK_OAK_LOG,
            DARK_OAK_LEAVES,
            2..=9,
            90..=330,
        ),
        (
            PALE_OAK_SAPLING,
            true,
            PALE_OAK_LOG,
            PALE_OAK_LEAVES,
            2..=9,
            90..=330,
        ),
        (
            SPRUCE_SAPLING,
            true,
            SPRUCE_LOG,
            SPRUCE_LEAVES,
            13..=29,
            40..=800,
        ),
        (
            JUNGLE_SAPLING,
            true,
            JUNGLE_LOG,
            JUNGLE_LEAVES,
            10..=31,
            180..=700,
        ),
        (
            POPLAR_SAPLING,
            false,
            POPLAR_LOG,
            RED_POPLAR_LEAVES,
            7..=11,
            60..=700,
        ),
        (AZALEA, false, OAK_LOG, AZALEA_LEAVES, 2..=7, 50..=200),
        (
            FLOWERING_AZALEA,
            false,
            OAK_LOG,
            AZALEA_LEAVES,
            2..=7,
            50..=200,
        ),
    ] {
        let mut seen = BTreeSet::new();
        for seed in 0..8 {
            let mut site = garden(sapling, is_square, GRASS_BLOCK, seed);
            let told = fertilise(&mut site).expect("it grows");
            let scene = scene(&site);
            for (at, state) in &told {
                assert_eq!(look(&site.game, *at), *state, "{at:?}");
            }
            let kind = |state: u16| Block::of(state).default;
            let logs = scene.values().filter(|&&state| kind(state) == log).count();
            let told_logs = told.values().filter(|&&state| kind(state) == log).count();
            assert_eq!(logs, told_logs);
            let height =
                (1..40).take_while(|&y| kind(look(&site.game, site.beside(0, y, 0))) == log);
            let height = height.count();
            assert!(heights.contains(&height), "{sapling}: {height} high");
            let all = scene.values().filter(|&&state| {
                let other = [
                    ORANGE_POPLAR_LEAVES,
                    YELLOW_POPLAR_LEAVES,
                    FLOWERING_AZALEA_LEAVES,
                ];
                seen.insert(kind(state));
                kind(state) == kind(leaves) || other.contains(&kind(state))
            });
            let all = all.count();
            assert!(sizes.contains(&all), "{sapling}: {all} leaves");
            assert!(!scene.values().any(|&state| kind(state) == sapling));
            if log != OAK_LOG {
                assert_eq!(loose(&scene), 0, "{sapling}");
            }
            let ground = match (sapling, is_square) {
                (SPRUCE_SAPLING, true) => PODZOL,
                (AZALEA | FLOWERING_AZALEA, _) => ROOTED_DIRT,
                _ => DIRT,
            };
            assert_eq!(look(&site.game, site.beside(0, 0, 0)), ground);
            if is_square {
                assert_eq!(look(&site.game, site.beside(1, 0, 1)), ground);
            }
        }
        assert_eq!(seen.contains(&VINE), sapling == JUNGLE_SAPLING);
        assert_eq!(seen.contains(&FLOWERING_AZALEA_LEAVES), log == OAK_LOG);
    }
}

#[test]
fn some_oaks_are_large() {
    let mut wide = 0;
    for seed in 0..60 {
        let mut site = garden(OAK_SAPLING, false, GRASS_BLOCK, seed);
        fertilise(&mut site).expect("it grows");
        let scene = scene(&site);
        assert_eq!(loose(&scene), 0);
        let (x, _, _) = site.floor;
        let most = scene.keys().map(|at| (at.0 - x).abs()).max().unwrap();
        wide += usize::from(most > 2);
    }
    assert!((1..=16).contains(&wide), "{wide} of 60");
}

#[test]
fn some_trees_need_four_saplings_and_space() {
    for sapling in [DARK_OAK_SAPLING, PALE_OAK_SAPLING] {
        let mut site = garden(sapling, false, GRASS_BLOCK, 0);
        assert!(fertilise(&mut site).is_none(), "one is not enough");
    }
    for sapling in [CHERRY_SAPLING, ACACIA_SAPLING, POPLAR_SAPLING] {
        let mut site = garden(sapling, false, GRASS_BLOCK, 0);
        put(&site.game, site.beside(2, 4, 2), STONE);
        assert!(fertilise(&mut site).is_none(), "no space");
        put(&site.game, site.beside(2, 4, 2), AIR);
        assert!(fertilise(&mut site).is_some());
    }
    // A single one of the others grows into a small tree, and the last three stay.
    let mut site = garden(SPRUCE_SAPLING, true, GRASS_BLOCK, 0);
    put(&site.game, site.beside(1, 1, 1), AIR);
    fertilise(&mut site).expect("it grows");
    let kind = |x, z| Block::of(look(&site.game, site.beside(x, 1, z))).default;
    assert_eq!(
        [kind(0, 0), kind(1, 0), kind(0, 1)],
        [SPRUCE_LOG, SPRUCE_SAPLING, SPRUCE_SAPLING]
    );
}

#[test]
fn mushrooms_get_huge() {
    for (mushroom, cap, size) in [
        (RED_MUSHROOM, RED_MUSHROOM_BLOCK, 9 + 3 * 12),
        (BROWN_MUSHROOM, BROWN_MUSHROOM_BLOCK, 49 - 4),
    ] {
        let mut site = garden(mushroom, false, STONE, 0);
        assert!(fertilise(&mut site).is_none(), "not on stone");

        let mut site = garden(mushroom, false, MYCELIUM, 0);
        fertilise(&mut site).expect("it grows");
        let scene = scene(&site);
        let count = |block| {
            scene
                .values()
                .filter(|&&s| Block::of(s).default == block)
                .count()
        };
        let height = count(MUSHROOM_STEM);
        assert!([4, 5, 6, 8, 10, 12].contains(&height), "{height}");
        assert_eq!(count(cap), size);
        let look = |x, y, z| look(&site.game, site.beside(x, y, z));
        let sides = |state: u16| {
            use Property::*;
            let block = Block::of(state);
            [North, East, South, West, Up, Down].map(|side| block.get(state, side) == Some(0))
        };
        assert_eq!(sides(look(0, 1, 0)), [true, true, true, true, false, false]);
        let top = height as i32 + 1;
        assert_eq!(
            sides(look(0, top, 0)),
            [false, false, false, false, true, false]
        );
        match mushroom {
            RED_MUSHROOM => {
                assert_eq!(
                    sides(look(2, top - 1, 1)),
                    [false, true, true, false, true, false]
                );
                assert_eq!(
                    sides(look(0, top - 3, -2)),
                    [true, false, false, false, false, false]
                );
                assert_eq!(look(1, top - 1, 1), AIR, "it is hollow");
            }
            _ => {
                assert_eq!(
                    sides(look(3, top, 0)),
                    [false, true, false, false, true, false]
                );
                assert_eq!(
                    sides(look(3, top, 2)),
                    [false, true, true, false, true, false]
                );
                assert_eq!(
                    sides(look(2, top, 3)),
                    [false, true, true, false, true, false]
                );
                assert_eq!(look(3, top, 3), AIR);
            }
        }
        assert!(
            [MYCELIUM, DIRT].contains(&look(0, 0, 0)),
            "it may be smothered"
        );
    }
}

#[test]
fn small_mushrooms_spread_in_the_dark() {
    const TURN: u32 = 1370;
    for (is_dark, most) in [(true, 5), (false, 1)] {
        let mut site = Site::new();
        for x in -4..=4 {
            for z in -4..=4 {
                put(&site.game, site.beside(x, 0, z), DIRT);
                if is_dark {
                    put(&site.game, site.beside(x, 4, z), STONE);
                }
            }
        }
        put(&site.game, site.beside(0, 1, 0), BROWN_MUSHROOM);
        site.client.skip(600 * TURN);
        let scene = scene(&site);
        let count = scene.values().filter(|&&s| s == BROWN_MUSHROOM).count();
        assert!(count <= most, "{count}");
        assert!(count > 2 || !is_dark, "{count}");
    }
}

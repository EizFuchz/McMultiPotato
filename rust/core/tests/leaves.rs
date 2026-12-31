//! Leaves that wither when their tree is gone.

mod common;

use std::collections::{HashMap, HashSet};

use common::site::{At, Site, above, look, put};
use mc_core::{
    blocks::{Block, Property, flags},
    generated::ids::{block::*, item},
    terrain::Tree,
};

/// How often each block has its turn, in ticks.
const TURN: u32 = 1370;
const HAND: usize = 36;

fn is_leaf(state: u16) -> bool {
    Block::of(state).knows(Property::Persistent)
}

fn is_log(state: u16) -> bool {
    Block::of(state).has(flags::LOG)
}

fn stays(state: u16) -> bool {
    Block::of(state).get(state, Property::Persistent) == Some(0)
}

fn sides((x, y, z): At) -> [At; 6] {
    [
        (x + 1, y, z),
        (x - 1, y, z),
        (x, y + 1, z),
        (x, y - 1, z),
        (x, y, z + 1),
        (x, y, z - 1),
    ]
}

/// All logs and leaves in a box around a place.
fn crowns(site: &Site, (x, y, z): At, far: i32) -> HashMap<At, u16> {
    let mut found = HashMap::new();
    for x in x - far..=x + far {
        for z in z - far..=z + far {
            for y in y - 12..=y + 16 {
                let state = look(&site.game, (x, y, z));
                if is_leaf(state) || is_log(state) {
                    found.insert((x, y, z), state);
                }
            }
        }
    }
    found
}

/// Whether a place is so near the middle that all logs that matter to it are in the box as well.
fn is_inside(at: &At, middle: At) -> bool {
    at.0.abs_diff(middle.0) <= 14 && at.2.abs_diff(middle.2) <= 14
}

/// The leaves that have a log at most 6 steps away.
fn held(crowns: &HashMap<At, u16>) -> HashSet<At> {
    let logs = crowns.iter().filter(|(_, state)| is_log(**state));
    let mut edge: Vec<At> = logs.map(|(at, _)| *at).collect();
    let mut held = HashSet::new();
    for _ in 0..6 {
        let next = edge.iter().flat_map(|&at| sides(at));
        let next: HashSet<At> = next
            .filter(|at| crowns.get(at).is_some_and(|&s| is_leaf(s)) && !held.contains(at))
            .collect();
        held.extend(&next);
        edge = next.into_iter().collect();
    }
    held
}

/// The generated trees near a place, and there are at least so many.
fn trees(site: &Site, least: usize) -> (At, Vec<Tree>) {
    let game = site.game.borrow();
    let (x, _, z) = game.spawn;
    for ring in 0..200 {
        for (dx, dz) in [(ring, 0), (0, ring), (-ring, 0), (0, -ring)] {
            let (x, z) = (x + dx * 16, z + dz * 16);
            let trees = game.world.terrain.trees(x - 8, z - 8, 16);
            let is_real = |tree: &Tree| is_leaf(tree.blocks().1);
            let trees: Vec<_> = trees.filter(is_real).collect();
            if trees.len() >= least {
                return ((x, trees[0].ground, z), trees);
            }
        }
    }
    panic!("no trees");
}

/// Breaks a block in creative mode.
fn dig(site: &mut Site, at: At) {
    site.client.stand(above(at), 0.0, 0.0);
    site.client.dig(at);
    site.client.wait(1);
}

fn trunk(tree: &Tree) -> impl Iterator<Item = At> + use<> {
    let (x, z, ground) = (tree.x, tree.z, tree.ground);
    let height = (1..20).take_while(|y| tree.has_trunk(ground + y)).count() as i32;
    (1..=height).map(move |y| (x, ground + y, z))
}

#[test]
fn leaves_wither_when_their_tree_is_gone() {
    let mut site = Site::new();
    site.client.command("gamemode creative");
    let (middle, trees) = trees(&site, 1);
    let before = crowns(&site, middle, 20);
    let held_before = held(&before);
    let mut inside = before.keys().filter(|at| is_inside(at, middle));
    assert!(inside.all(|at| is_log(before[at]) || held_before.contains(at)));

    let trunk: Vec<At> = trees.iter().flat_map(trunk).collect();
    for &at in &trunk {
        dig(&mut site, at);
    }
    let mut bare = before.clone();
    bare.retain(|at, _| !trunk.contains(at));
    let mut expected = held(&bare);
    expected.retain(|at| is_inside(at, middle));
    let leaves = |at: &&At| is_leaf(bare[*at]) && is_inside(at, middle);
    let lost = bare.keys().filter(leaves).count() - expected.len();
    assert!((15..100).contains(&lost), "{lost}");

    // About two of three wither in each turn.
    site.client.skip(TURN);
    let left = held_or_left(&site, middle, &expected);
    assert!((lost / 8..lost * 5 / 8).contains(&left), "{left} of {lost}");
    site.client.skip(TURN * 12);
    assert_eq!(held_or_left(&site, middle, &expected), 0);
    let after = crowns(&site, middle, 20);
    assert!(
        expected.iter().all(|at| after.get(at) == before.get(at)),
        "the others stay"
    );
}

/// How many leaves without a hold there still are. All others must be there.
fn held_or_left(site: &Site, middle: At, expected: &HashSet<At>) -> usize {
    let now = crowns(site, middle, 20);
    let leaves = now
        .keys()
        .filter(|at| is_leaf(now[at]) && is_inside(at, middle));
    let leaves: HashSet<At> = leaves.copied().collect();
    assert!(expected.is_subset(&leaves));
    leaves.len() - expected.len()
}

/// Breaks many logs and leaves in a forest, and compares what is left with a simple calculation.
#[test]
fn only_what_nothing_holds_withers() {
    let mut withered = 0;
    for seed in 1..=8u32 {
        let mut site = Site::new();
        site.client.command("gamemode creative");
        let (middle, _) = trees(&site, 5);
        let mut random = mc_core::mining::Random::new(seed);
        let mut all: Vec<At> = crowns(&site, middle, 12).into_keys().collect();
        all.sort();
        let logs = all.iter().filter(|&&at| is_log(look(&site.game, at)));
        let mut some: Vec<At> = logs.copied().filter(|_| random.below(8) > 0).collect();
        some.extend((0..40).map(|_| all[random.below(all.len() as u32) as usize]));
        for at in some {
            if look(&site.game, at) != AIR {
                dig(&mut site, at);
            }
        }
        // Some logs in the crowns hold leaves as well, and leaves that players place always stay.
        for state in [BIRCH_LOG, OAK_LEAVES] {
            for _ in 0..5 {
                let at = all[random.below(all.len() as u32) as usize];
                let state = match state {
                    OAK_LEAVES => Block::of(state).with(state, Property::Persistent, 0),
                    _ => state,
                };
                if !is_log(look(&site.game, at)) {
                    put(&site.game, at, state);
                }
            }
        }
        site.client.wait(80);
        let before = crowns(&site, middle, 20);
        // A leaf that withers can't have held another one.
        let holds = held(&before);
        let expected = before
            .iter()
            .filter(|(at, state)| is_log(**state) || stays(**state) || holds.contains(at));
        let expected = expected.map(|(at, _)| *at);
        let expected: HashSet<At> = expected.filter(|at| is_inside(at, middle)).collect();
        site.client.skip(TURN * 14);
        let after = crowns(&site, middle, 20);
        let after = after.into_keys().filter(|at| is_inside(at, middle));
        let after: HashSet<At> = after.collect();
        let count = before.keys().filter(|at| is_inside(at, middle)).count();
        withered += count - after.len();
        let more: Vec<_> = after.difference(&expected).collect();
        let less: Vec<_> = expected.difference(&after).collect();
        assert!(
            more.is_empty() && less.is_empty(),
            "{seed}: {more:?} {less:?}"
        );
    }
    assert!(withered > 500, "{withered}");
}

#[test]
fn grown_trees_stay_until_somebody_fells_them() {
    // Older versions stored leaves without a hold for grown trees, although they have one.
    for is_old in [false, true] {
        let mut site = Site::new();
        site.client.command("gamemode creative");
        let ground = site.beside(0, 0, 0);
        put(&site.game, ground, GRASS_BLOCK);
        let sapling = site.beside(0, 1, 0);
        put(&site.game, sapling, OAK_SAPLING);
        site.client.stand(above(site.beside(-3, 0, 0)), 0.0, 0.0);
        site.give(HAND, item::BONE_MEAL, 64);
        while Block::of(look(&site.game, sapling)).default == OAK_SAPLING {
            site.client.click(sapling, 1, [0.5; 3]);
            site.client.wait(1);
        }
        let grown = crowns(&site, sapling, 8);
        let leaves = grown.iter().filter(|(_, state)| is_leaf(**state));
        let leaves: Vec<At> = leaves.map(|(at, _)| *at).collect();
        assert!(leaves.len() > 30);
        if is_old {
            leaves
                .iter()
                .for_each(|&at| put(&site.game, at, OAK_LEAVES));
        }
        site.client.skip(TURN * 6);
        let after = crowns(&site, sapling, 8);
        assert_eq!(after.len(), grown.len());
        assert_eq!(after, grown, "the old ones know it now as well");

        site.give(HAND, item::DIAMOND_AXE, 1);
        for y in 1..12 {
            let at = site.beside(0, y, 0);
            if is_log(look(&site.game, at)) {
                dig(&mut site, at);
            }
        }
        site.client.stand(above(site.beside(-3, 0, 0)), 0.0, 0.0);
        site.client.skip(TURN * 12);
        assert_eq!(crowns(&site, sapling, 8), HashMap::new());
    }
}

/// The same rate as for leaves that a player breaks: one of 20 is a sapling.
#[test]
fn withered_leaves_leave_saplings_and_sticks() {
    let mut site = Site::new();
    site.client.stand(above(site.beside(-20, 0, 0)), 0.0, 0.0);
    let mut found = HashMap::new();
    for _ in 0..40 {
        for x in -4..=4 {
            for z in -4..=4 {
                put(&site.game, site.beside(x, 5, z), OAK_LEAVES);
            }
        }
        for _ in 0..12 {
            site.client.skip(TURN / 2);
            let mut game = site.game.borrow_mut();
            for item in game.pile.items().iter().flatten() {
                *found.entry(item.stack.item).or_insert(0) += i32::from(item.stack.count);
            }
            *game.pile = mc_core::loose::Pile::new();
        }
    }
    println!("{found:?}");
    let count = |item: u16| found.get(&item).copied().unwrap_or(0);
    // Of 3240 leaves.
    assert!((110..=220).contains(&count(item::OAK_SAPLING)), "{found:?}");
    assert!((50..=150).contains(&count(item::STICK)), "{found:?}");
    assert!((3..=40).contains(&count(item::APPLE)), "{found:?}");
}

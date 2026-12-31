//! TNT: what lights it, and what its explosions do.

mod common;

use common::{
    client::{Packet, SharedGame},
    site::{At, Site, above, find, look, put},
};
use mc_core::{
    blocks::{Block, Property},
    bytes::Reader,
    generated::ids::{block, item::*, packet::play::clientbound, registry::*},
    shots::{Kind, Shot},
};

const DOWN: i32 = 0;
const UP: i32 = 1;
const EAST: i32 = 5;
const HAND: usize = 36;
const MIDDLE: [f32; 3] = [0.5; 3];

/// The TNT that burns.
fn burning(game: &SharedGame) -> Vec<Shot> {
    let game = game.borrow();
    let shots = game.shots.list().iter().flatten();
    let burns = |shot: &&Shot| matches!(shot.kind, Kind::Tnt(_));
    shots.filter(burns).copied().collect()
}

fn count(packets: &[Packet], id: i32) -> usize {
    packets.iter().filter(|packet| packet.0 == id).count()
}

fn sounds(packets: &[Packet]) -> Vec<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds
        .map(|(_, contents)| Reader(contents).varint().unwrap() - 1)
        .collect()
}

/// Makes the ground of something else, some blocks thick.
fn ground(site: &Site, state: u16, thick: i32) {
    for dx in -4..=4 {
        for dz in -4..=4 {
            for dy in 0..thick {
                put(&site.game, site.beside(dx, -dy, dz), state);
            }
        }
    }
}

/// How many blocks around are of some kind.
fn blocks(site: &Site, state: u16) -> usize {
    let line = || -9..=9;
    let all = line().flat_map(|x| line().flat_map(move |y| line().map(move |z| (x, y, z))));
    all.filter(|&(x, y, z)| look(&site.game, site.beside(x, y, z)) == state)
        .count()
}

/// Lets the player go to a place where nothing happens to them.
fn hide(site: &mut Site) {
    let at = site.beside(-20, 0, -20);
    put(&site.game, at, block::STONE);
    site.client.stand(above(at), 0.0, 0.0);
}

fn come_back(site: &mut Site) {
    site.client.stand(above(site.floor), 0.0, 0.0);
}

/// Places a block from the player's hand.
fn place(site: &mut Site, item: u16, at: At, face: i32) {
    site.give(HAND, item, 1);
    site.client.click(at, face, MIDDLE);
    site.give(HAND, 0, 0);
}

/// What chat says about a death.
fn story(packets: &[Packet]) -> String {
    let chat = find(packets, clientbound::SYSTEM_CHAT).expect("someone died");
    String::from_utf8_lossy(chat.0).into_owned()
}

#[test]
fn a_lighter_lights_tnt() {
    let mut site = Site::new();
    ground(&site, block::DIRT, 3);
    let tnt = site.beside(2, 1, 2);
    put(&site.game, tnt, block::TNT);
    site.client.click(tnt, UP, MIDDLE);
    assert_eq!(look(&site.game, tnt), block::TNT, "a hand is not enough");

    site.give(HAND, FLINT_AND_STEEL, 1);
    site.client.click(tnt, UP, MIDDLE);
    assert_eq!(look(&site.game, tnt), block::AIR);
    assert_eq!(site.slot(HAND).damage, 1);
    let packets = site.client.read();
    assert!(sounds(&packets).contains(&SOUND_TNT_PRIMED));
    let mut p = find(&packets, clientbound::ADD_ENTITY).unwrap();
    let id = p.varint().unwrap();
    p.uuid().unwrap();
    assert_eq!(p.varint(), Some(ENTITY_TNT));
    assert_eq!(burning(&site.game).len(), 1);

    hide(&mut site);
    let packets = site.client.wait(40);
    assert_eq!(count(&packets, clientbound::EXPLODE), 0);
    let spot = burning(&site.game)[0].spot;
    assert_eq!(spot.cell.y, tnt.1, "it lies on the ground");
    assert!(spot.part[1] < 0.01);
    let dirt = blocks(&site, block::DIRT);
    let packets = site.client.wait(41);
    let mut blast = find(&packets, clientbound::EXPLODE).unwrap();
    let middle = [(); 3].map(|()| blast.f64().unwrap());
    assert!((middle[1] - f64::from(tnt.1) - 0.06).abs() < 0.01);
    assert_eq!(blast.f32(), Some(4.0));
    assert!(burning(&site.game).is_empty());
    let mut gone = packets
        .iter()
        .filter(|p| p.0 == clientbound::REMOVE_ENTITIES);
    assert!(gone.any(|p| {
        let mut p = Reader(&p.1);
        (p.varint(), p.varint()) == (Some(1), Some(id))
    }));

    // All blocks leave something behind, unlike those that creepers break.
    site.client.wait(20);
    let hole = dirt - blocks(&site, block::DIRT);
    assert!((40..120).contains(&hole), "{hole}");
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let items = items.filter(|item| item.stack.item == DIRT);
    let count: usize = items.map(|item| usize::from(item.stack.count)).sum();
    assert_eq!(count, hole);
}

#[test]
fn a_fire_charge_lights_tnt_too() {
    let mut site = Site::new();
    let tnt = site.beside(1, 1, 0);
    put(&site.game, tnt, block::TNT);
    site.give(HAND, FIRE_CHARGE, 2);
    site.client.click(tnt, UP, MIDDLE);
    assert_eq!(burning(&site.game).len(), 1);
    assert_eq!(site.slot(HAND).count, 1);
}

#[test]
fn tnt_hurts_whoever_lit_it() {
    let mut site = Site::new();
    let tnt = site.beside(2, 1, 0);
    put(&site.game, tnt, block::TNT);
    site.give(HAND, FLINT_AND_STEEL, 1);
    site.client.click(tnt, UP, MIDDLE);
    let packets = site.client.wait(82);
    assert_eq!(site.health().0, 0.0);
    let story = story(&packets);
    assert!(story.contains("death.attack.explosion.player"), "{story}");
    assert_eq!(story.matches("Tester_1").count(), 2, "{story}");

    // Nobody is to blame for the other kinds.
    let mut site = Site::new();
    put(&site.game, site.beside(2, 1, 0), block::TNT);
    let at = site.beside(3, 0, 0);
    place(&mut site, REDSTONE_BLOCK, at, UP);
    let packets = site.client.wait(84);
    assert_eq!(site.health().0, 0.0);
    let story = self::story(&packets);
    assert!(story.contains("death.attack.explosion"), "{story}");
    assert!(!story.contains(".player"), "{story}");
}

#[test]
fn signals_light_tnt() {
    let mut site = Site::new();
    ground(&site, block::OBSIDIAN, 2);
    let floor = site.beside(1, 0, 0);
    let on_floor = site.beside(1, 1, 0);
    let tnt = site.beside(2, 1, 0);
    let is_lit = |site: &mut Site| {
        site.client.wait(2);
        let is_lit = look(&site.game, tnt) == block::AIR;
        assert_eq!(burning(&site.game).len(), usize::from(is_lit));
        hide(site);
        site.client.wait(100);
        come_back(site);
        put(&site.game, on_floor, block::AIR);
        put(&site.game, tnt, block::TNT);
        is_lit
    };
    put(&site.game, tnt, block::TNT);
    assert!(!is_lit(&mut site));
    place(&mut site, REDSTONE_TORCH, floor, UP);
    assert!(is_lit(&mut site), "a torch beside it");
    place(&mut site, REDSTONE_BLOCK, floor, UP);
    assert!(is_lit(&mut site), "a block beside it");
    place(&mut site, LEVER, floor, UP);
    assert_ne!(look(&site.game, on_floor), block::AIR);
    assert!(!is_lit(&mut site), "the lever is off");
    place(&mut site, LEVER, floor, UP);
    site.client.click(on_floor, UP, MIDDLE);
    assert!(is_lit(&mut site), "the lever is on");
    place(&mut site, STONE_BUTTON, floor, UP);
    site.client.click(on_floor, UP, MIDDLE);
    assert!(is_lit(&mut site), "the button is pressed");

    // A torch does nothing to the block it stands on.
    place(&mut site, REDSTONE_TORCH, tnt, UP);
    assert_ne!(look(&site.game, site.beside(2, 2, 0)), block::AIR);
    assert!(!is_lit(&mut site), "the torch stands on it");
    put(&site.game, site.beside(2, 2, 0), block::AIR);

    // TNT that is placed where there is a signal already.
    put(&site.game, tnt, block::AIR);
    put(&site.game, on_floor, block::REDSTONE_BLOCK);
    let at = site.beside(2, 0, 0);
    place(&mut site, TNT, at, UP);
    assert_eq!(look(&site.game, tnt), block::TNT);
    assert!(is_lit(&mut site), "it was placed beside a signal");
}

#[test]
fn signals_go_through_whole_blocks() {
    let mut site = Site::new();
    ground(&site, block::OBSIDIAN, 2);
    let wall = site.beside(1, 1, 0);
    let tnt = site.beside(2, 1, 0);
    let lever = Block::of(block::LEVER);
    for (state, passes) in [(block::OBSIDIAN, true), (block::GLASS, false)] {
        put(&site.game, wall, state);
        put(&site.game, tnt, block::TNT);
        const WEST: i32 = 4;
        place(&mut site, LEVER, wall, WEST);
        let at = site.beside(0, 1, 0);
        let own = look(&site.game, at);
        assert!(Block::of(own).is(lever), "{own}");
        site.client.click(at, UP, MIDDLE);
        assert_eq!(
            Block::of(own).get(look(&site.game, at), Property::Powered),
            Some(0)
        );
        site.client.wait(2);
        assert_eq!(burning(&site.game).len(), usize::from(passes));
        hide(&mut site);
        site.client.wait(100);
        come_back(&mut site);
        put(&site.game, at, block::AIR);
    }

    // A torch gives a strong signal to what is above it, but a lever that hangs elsewhere doesn't.
    put(&site.game, wall, block::OBSIDIAN);
    put(&site.game, tnt, block::TNT);
    put(&site.game, site.beside(1, 3, 0), block::OBSIDIAN);
    let at = site.beside(1, 3, 0);
    place(&mut site, LEVER, at, DOWN);
    site.client.click(site.beside(1, 2, 0), UP, MIDDLE);
    site.client.wait(2);
    assert!(burning(&site.game).is_empty());
    put(&site.game, site.beside(1, 0, 0), block::AIR);
    let at = site.beside(1, -1, 0);
    place(&mut site, REDSTONE_TORCH, at, UP);
    site.client.wait(2);
    assert_eq!(burning(&site.game).len(), 1);
}

#[test]
fn explosions_light_more_tnt() {
    let mut site = Site::new();
    ground(&site, block::OBSIDIAN, 2);
    // More than can burn at the same time.
    for i in 0..27 {
        let at = site.beside(2 + i % 3, 1 + i / 9, i / 3 % 3);
        put(&site.game, at, block::TNT);
    }
    site.give(HAND, FLINT_AND_STEEL, 1);
    site.client.click(site.beside(2, 1, 0), EAST, MIDDLE);
    hide(&mut site);
    let mut packets = site.client.wait(90);
    let mut most = 0;
    let mut ticks = 0;
    while !burning(&site.game).is_empty() {
        packets.extend(site.client.wait(1));
        most = most.max(burning(&site.game).len());
        ticks += 1;
    }
    println!("{ticks} ticks, at most {most} at once");
    assert_eq!(blocks(&site, block::TNT), 0);
    assert_eq!(count(&packets, clientbound::EXPLODE), 27);
    assert_eq!(most, 12);
    let primed = sounds(&packets);
    let primed = primed.iter().filter(|&&sound| sound == SOUND_TNT_PRIMED);
    assert_eq!(primed.count(), 1, "only the first one");
}

#[test]
fn explosions_throw_tnt_and_destroy_items() {
    let mut site = Site::new();
    ground(&site, block::OBSIDIAN, 2);
    let [first, second] = [1, 4].map(|dx| site.beside(dx, 1, 0));
    put(&site.game, first, block::TNT);
    put(&site.game, second, block::TNT);
    site.give(HAND, FLINT_AND_STEEL, 1);
    site.client.click(first, UP, MIDDLE);
    site.client.wait(10);
    site.client.click(second, UP, MIDDLE);
    site.give(HAND, DIAMOND, 1);
    site.client.stand(above(site.floor), 180.0, 40.0);
    const THROW: i32 = 4;
    site.client.act(THROW, (0, 0, 0));
    let diamonds = |site: &Site| {
        let game = site.game.borrow();
        let items = game.pile.items().iter().flatten();
        items.filter(|item| item.stack.item == DIAMOND).count()
    };
    assert_eq!(diamonds(&site), 1);
    hide(&mut site);
    site.client.wait(68);
    let before = burning(&site.game);
    assert_eq!((before.len(), diamonds(&site)), (2, 1));
    let packets = site.client.wait(2);
    let after = burning(&site.game);
    assert_eq!((after.len(), diamonds(&site)), (1, 0));
    let thrown = after[0];
    assert!(thrown.speed[0] > 0.3, "{:?}", thrown.speed);
    let mut motion = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_MOTION);
    assert!(motion.any(|p| Reader(&p.1).varint() == Some(thrown.id.into())));
}

#[test]
fn water_protects_blocks() {
    let mut site = Site::new();
    ground(&site, block::DIRT, 2);
    for dx in 0..=4 {
        for dz in 0..=4 {
            for dy in 1..=2 {
                let is_edge = [dx, dz].iter().any(|d| [0, 4].contains(d));
                let state = if is_edge { block::DIRT } else { block::WATER };
                put(&site.game, site.beside(dx, dy, dz), state);
            }
        }
    }
    let tnt = site.beside(2, 1, 2);
    put(&site.game, tnt, block::TNT);
    let dirt = blocks(&site, block::DIRT);
    let by = site.game.borrow().players[0].as_ref().unwrap().id;
    // From above, because the wall is in the way.
    site.client.stand(above(site.beside(0, 2, 2)), -90.0, 40.0);
    site.give(HAND, FLINT_AND_STEEL, 1);
    site.client.click(tnt, UP, MIDDLE);
    assert_eq!(burning(&site.game)[0].by, by as u16);
    let packets = site.client.wait(100);
    assert_eq!(count(&packets, clientbound::EXPLODE), 1);
    assert_eq!(blocks(&site, block::DIRT), dirt);
    assert!(site.health().0 < 20.0, "but not players");
}

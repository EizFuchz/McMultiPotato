//! Hoppers: what they collect, and how they move it on.

mod common;

use common::{
    client::{Packet, Ram, SharedGame},
    site::{At, Site, above, find, look, put},
};
use mc_core::{
    blocks::{Block, Pos, Property},
    bytes::{Put, Reader},
    containers::{FUEL, INPUT, Kind, OUTPUT},
    generated::ids::{
        block::{self, AIR, STONE},
        item::*,
        packet::play::{clientbound, serverbound as sb},
        registry::*,
    },
    hoppers::{MAX_HOPPERS, SLOTS},
    inventory::Stack,
    loose::Loose,
};

const DOWN: i32 = 0;
const UP: i32 = 1;
const EAST: i32 = 5;
/// How long a hopper waits after it has moved something.
const PAUSE: u32 = 8;

fn stack(item: u16, count: i32) -> Stack {
    Stack::new(item.into(), count)
}

fn pos((x, y, z): At) -> Pos {
    Pos { x, y, z }
}

/// What is in a container.
fn inside(game: &SharedGame, at: At) -> Vec<Stack> {
    let kind = Kind::of(look(game, at)).unwrap();
    let game = &mut *game.borrow_mut();
    let mut stacks = vec![Stack::default(); if kind.works() { kind.slots() } else { 27 }];
    let edits = &mut game.world.edits;
    (game.containers.peek(edits, pos(at), kind, &mut stacks)).unwrap();
    stacks
}

fn fill(game: &SharedGame, at: At, slot: usize, stack: Stack) {
    let kind = Kind::of(look(game, at)).unwrap();
    let game = &mut *game.borrow_mut();
    let edits = &mut game.world.edits;
    assert!((game.containers.poke(edits, pos(at), kind, slot, stack)).unwrap());
}

fn count(stacks: &[Stack], item: u16) -> u32 {
    let all = stacks.iter().filter(|stack| stack.item == item);
    all.map(|stack| u32::from(stack.count)).sum()
}

trait Build {
    fn hopper(&mut self, on: At, face: i32) -> At;
    fn throw(&self, item: u16, count: i32, at: At);
}

impl Build for Site {
    /// Places a hopper at the side of a block, so that it points at it.
    fn hopper(&mut self, on: At, face: i32) -> At {
        self.client.command("gamemode creative");
        self.client.hold(HOPPER.into());
        self.client.write(sb::PLAYER_INPUT, |p| p.u8(1 << 5)); // sneaks, so that nothing opens
        self.client.click(on, face, [0.5; 3]);
        self.client.write(sb::PLAYER_INPUT, |p| p.u8(0));
        self.client.read();
        let at = match face {
            UP => above_block(on),
            EAST => (on.0 + 1, on.1, on.2),
            _ => unreachable!(),
        };
        assert_eq!(Kind::of(look(&self.game, at)), Some(Kind::Hopper));
        at
    }

    /// Lets something lie on a block.
    fn throw(&self, item: u16, count: i32, at: At) {
        let mut game = self.game.borrow_mut();
        let id = 30_000 + game.pile.items().iter().flatten().count() as i32;
        let item = Loose::new(id, stack(item, count), above(at), [0.0; 3], 40);
        game.pile.add(item);
    }
}

fn above_block((x, y, z): At) -> At {
    (x, y + 1, z)
}

fn lying(site: &Site) -> usize {
    site.game.borrow().pile.items().iter().flatten().count()
}

#[test]
fn they_collect_what_lies_on_them() {
    let mut site = Site::new();
    let chest = site.beside(2, 1, 0);
    put(&site.game, chest, block::CHEST);
    let hopper = site.hopper(chest, UP);
    site.throw(COBBLESTONE, 20, hopper);
    site.throw(DIRT, 3, hopper);
    site.client.wait(2);
    // One stack at once, and the next one after a pause.
    assert_eq!(lying(&site), 1);
    site.client.wait(PAUSE);
    assert_eq!(lying(&site), 0);
    let both = |site: &Site, at| {
        let all = inside(&site.game, at);
        (count(&all, COBBLESTONE), count(&all, DIRT))
    };
    let sum = |(stones, dirt): (u32, u32)| stones + dirt;
    // Then it gives away one item in each 8 ticks.
    let before = sum(both(&site, chest));
    site.client.wait(10 * PAUSE);
    assert_eq!(sum(both(&site, chest)), before + 10);
    assert_eq!(sum(both(&site, hopper)), 23 - before - 10);
    site.client.wait(15 * PAUSE);
    assert_eq!(both(&site, chest), (20, 3));

    // Nothing gets through a block that is in the way.
    let way = above_block(hopper);
    put(&site.game, way, STONE);
    site.throw(DIRT, 1, way);
    site.client.wait(3 * PAUSE);
    assert_eq!(lying(&site), 1);
}

#[test]
fn they_empty_what_is_above_them() {
    let mut site = Site::new();
    // From a double chest into a barrel. The left half comes second.
    let barrel = site.beside(2, 1, 0);
    put(&site.game, barrel, block::BARREL);
    let hopper = site.hopper(barrel, UP);
    let left = above_block(hopper);
    let facing_north = Block::of(block::CHEST);
    let half = |which| facing_north.with(block::CHEST, Property::Chest, which);
    let right = (left.0 + 1, left.1, left.2);
    put(&site.game, left, half(1));
    put(&site.game, right, half(2));
    fill(&site.game, left, 4, stack(DIRT, 3));
    fill(&site.game, right, 26, stack(DIAMOND, 2));
    site.client.wait(PAUSE + 2 * PAUSE);
    assert_eq!(count(&inside(&site.game, right), DIAMOND), 0);
    assert_eq!(count(&inside(&site.game, left), DIRT), 2);
    site.client.wait(5 * PAUSE);
    let now = inside(&site.game, barrel);
    assert_eq!((now[0], now[1]), (stack(DIAMOND, 2), stack(DIRT, 3)));
    assert!(inside(&site.game, hopper).iter().all(|s| s.is_empty()));

    // A full barrel stops it, and what it has left stays where it is.
    (0..27).for_each(|slot| fill(&site.game, barrel, slot, stack(STICK, 64)));
    fill(&site.game, left, 0, stack(DIRT, 64));
    for slot in 1..27 {
        fill(&site.game, left, slot, stack(APPLE, 64));
    }
    site.client.skip(400 * PAUSE);
    let full = inside(&site.game, hopper);
    assert_eq!(full[0], stack(DIRT, 64));
    assert!(full[1..SLOTS].iter().all(|&s| s == stack(APPLE, 64)));
    assert_eq!(count(&inside(&site.game, left), APPLE), 64 * 22);
}

#[test]
fn they_feed_furnaces() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let furnace = site.beside(2, 2, 0);
    put(&site.game, furnace, block::FURNACE);
    let top = site.hopper(furnace, UP);
    let side = site.hopper(furnace, EAST);
    fill(&site.game, top, 0, stack(COD, 3));
    fill(&site.game, side, 0, stack(COD, 1));
    fill(&site.game, side, 1, stack(COAL, 2));
    site.client.wait(4 * PAUSE);
    let now = inside(&site.game, furnace);
    assert_eq!((now[INPUT], now[FUEL].item), (stack(COD, 3), COAL));
    // Only what burns goes in from the side.
    assert_eq!(inside(&site.game, side)[0], stack(COD, 1));
    // The result comes out at the bottom, and goes on into a chest.
    let chest = site.beside(2, 0, 0);
    put(&site.game, chest, block::CHEST);
    let below = site.hopper(chest, UP);
    assert_eq!(above_block(below), furnace);
    site.client.skip(4 * 200);
    assert_eq!(count(&inside(&site.game, chest), COOKED_COD), 3);
    assert!(inside(&site.game, furnace)[OUTPUT].is_empty());
    // The coal that is left stays, but an empty bucket doesn't.
    assert_eq!(inside(&site.game, furnace)[FUEL], stack(COAL, 1));
    fill(&site.game, furnace, FUEL, stack(BUCKET, 1));
    site.client.wait(3 * PAUSE);
    assert_eq!(count(&inside(&site.game, chest), BUCKET), 1);
    // What came from a hopper is stored at once.
    fill(&site.game, top, 1, stack(BEEF, 1));
    site.client.wait(2 * PAUSE);
    let site = Site::on(&flash);
    assert_eq!(inside(&site.game, furnace)[INPUT], stack(BEEF, 1));
}

#[test]
fn they_work_with_brewing_stands_and_composters() {
    let mut site = Site::new();
    let stand = site.beside(2, 2, 0);
    put(&site.game, stand, block::BREWING_STAND);
    let (top, side) = (site.hopper(stand, UP), site.hopper(stand, EAST));
    fill(&site.game, top, 0, stack(NETHER_WART, 2));
    let mut water = stack(POTION, 1);
    water.damage = 1;
    (0..4).for_each(|slot| fill(&site.game, side, slot, water));
    fill(&site.game, side, 4, stack(BLAZE_POWDER, 1));
    site.client.wait(6 * PAUSE);
    let now = inside(&site.game, stand);
    assert!(now[..3].iter().all(|&bottle| bottle == water));
    assert_eq!(count(&now[3..4], NETHER_WART), 2);
    assert_eq!(count(&inside(&site.game, side), POTION), 1);

    let composter = site.beside(0, 2, 3);
    put(&site.game, composter, block::COMPOSTER);
    let top = site.hopper(composter, UP);
    fill(&site.game, top, 0, stack(STONE_SWORD, 1));
    fill(&site.game, top, 1, stack(PUMPKIN_PIE, 20));
    let chest = site.beside(0, 0, 3);
    put(&site.game, chest, block::CHEST);
    site.hopper(chest, UP);
    site.client.skip(40 * PAUSE);
    // Pies always rot, so 7 of them make one bone meal.
    assert_eq!(count(&inside(&site.game, chest), BONE_MEAL), 2);
    assert_eq!(count(&inside(&site.game, top), PUMPKIN_PIE), 0);
    assert_eq!(count(&inside(&site.game, top), STONE_SWORD), 1);
}

#[test]
fn everyone_sees_what_they_do() {
    let mut site = Site::new();
    let chest = site.beside(2, 1, 0);
    put(&site.game, chest, block::CHEST);
    let hopper = site.hopper(chest, UP);
    fill(&site.game, hopper, 4, stack(STICK, 1));
    site.client.hold(0);
    site.client.click(hopper, UP, [0.5, 1.0, 0.5]);
    let packets = site.client.read();
    let mut p = find(&packets, clientbound::OPEN_SCREEN).unwrap();
    let (number, menu) = (p.varint().unwrap(), p.varint().unwrap());
    assert_eq!(menu, MENU_HOPPER);
    let text = b"container.hopper";
    assert!(p.0.windows(text.len()).any(|part| part == text));
    let mut p = find(&packets, clientbound::CONTAINER_SET_SLOT).unwrap();
    assert_eq!(p.varint(), Some(number));
    p.varint().unwrap();
    let slot = (p.i16(), p.varint(), p.varint());
    assert_eq!(slot, (Some(4), Some(1), Some(STICK.into())));

    // With the shift key, things go in and out as with chests.
    site.give(36, DIAMOND, 5);
    site.client.read();
    let shift = |site: &mut Site, slot: i16| {
        site.client.write(sb::CONTAINER_CLICK, |p| {
            p.varint(number);
            p.varint(0);
            p.i16(slot);
            p.u8(0);
            p.varint(1);
            p.varint(0);
            p.u8(0);
        });
        site.client.read()
    };
    shift(&mut site, SLOTS as i16 + 27);
    assert_eq!(inside(&site.game, hopper)[0], stack(DIAMOND, 5));
    let told = site.client.wait(7 * PAUSE);
    assert_eq!(count(&inside(&site.game, chest), DIAMOND), 5);
    let is_gone = |(id, contents): &Packet| {
        let mut p = Reader(contents);
        *id == clientbound::CONTAINER_SET_SLOT && p.varint() == Some(number)
    };
    assert_eq!(told.iter().filter(|packet| is_gone(packet)).count(), 6);

    // Whoever looks into the chest sees it too, and can take it out.
    site.client.write(sb::CONTAINER_CLOSE, |p| p.varint(number));
    site.client.read();
    fill(&site.game, hopper, 0, stack(DIRT, 3));
    site.client.click(chest, DOWN, [0.5, 0.0, 0.5]);
    site.client.read();
    site.client.wait(5 * PAUSE);
    let shelf = |site: &Site, slot| {
        let game = site.game.borrow();
        game.players[0].as_ref().unwrap().inventory.shelf(slot)
    };
    // The hopper above is in the way of the lid only if it is a full block.
    assert!((0..27).any(|slot| shelf(&site, slot) == stack(DIRT, 3)));
}

#[test]
fn they_go_on_after_a_restart() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let chest = site.beside(2, 1, 0);
    put(&site.game, chest, block::CHEST);
    let hopper = site.hopper(chest, UP);
    fill(&site.game, hopper, 2, stack(DIRT, 10));
    site.client.wait(4 * PAUSE);
    let before = count(&inside(&site.game, chest), DIRT);
    assert!((3..6).contains(&before));
    let mut site = Site::on(&flash);
    site.client.skip(12 * PAUSE);
    assert_eq!(count(&inside(&site.game, chest), DIRT), 10);

    // When it breaks, everything falls out.
    fill(&site.game, chest, 0, stack(DIRT, 64));
    (1..27).for_each(|slot| fill(&site.game, chest, slot, stack(STICK, 64)));
    fill(&site.game, hopper, 0, stack(APPLE, 7));
    site.client.wait(2 * PAUSE);
    site.client.command("gamemode creative");
    site.client.dig(hopper);
    site.client.wait(1);
    assert_eq!(look(&site.game, hopper), AIR);
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let apples = items.filter(|item| item.stack.item == APPLE);
    assert_eq!(apples.map(|item| item.stack.count).sum::<u8>(), 7);
}

#[test]
fn only_some_work_at_the_same_time() {
    let mut site = Site::new();
    // Not where the player stands.
    let around = (-3..=3).flat_map(|dx| (-3..=3).map(move |dz| (dx, dz)));
    let free = around.filter(|&(dx, dz): &(i32, i32)| dx.abs().max(dz.abs()) > 1);
    let all: Vec<_> = free
        .take(MAX_HOPPERS + 1)
        .map(|(dx, dz)| site.hopper(site.beside(dx, 0, dz), UP))
        .collect();
    let works = |site: &Site| site.game.borrow().hoppers.count();
    assert_eq!((all.len(), works(&site)), (MAX_HOPPERS + 1, MAX_HOPPERS));
    // Once one is gone, another one can work as soon as someone opens it.
    let last = *all.last().unwrap();
    put(&site.game, all[0], AIR);
    site.client.wait(2 * PAUSE);
    assert_eq!(works(&site), MAX_HOPPERS - 1);
    site.client.hold(0);
    site.client.click(last, UP, [0.5, 1.0, 0.5]);
    assert_eq!(works(&site), MAX_HOPPERS);
}

#[test]
fn nothing_gets_lost_on_the_way() {
    let mut site = Site::new();
    // A chain that goes round: each hopper points at the next one, and two chests are in between.
    let first = site.beside(2, 1, 0);
    put(&site.game, first, block::CHEST);
    let mut chain = vec![first];
    for _ in 0..4 {
        let next = site.hopper(*chain.last().unwrap(), EAST);
        chain.push(next);
    }
    let source = above_block(*chain.last().unwrap());
    put(&site.game, source, block::BARREL);
    for slot in 0..10 {
        fill(&site.game, source, slot, stack(DIRT + slot as u16, 7));
    }
    chain.push(source);
    let all = |site: &Site| -> u32 {
        let counts = chain.iter().map(|&at| inside(&site.game, at));
        counts.flatten().map(|stack| u32::from(stack.count)).sum()
    };
    for _ in 0..90 {
        site.client.wait(7);
        assert_eq!(all(&site), 70);
    }
    // Each hopper moves one in 8 ticks, and they all do so at the same time.
    let arrived: u32 = inside(&site.game, first)
        .iter()
        .map(|s| u32::from(s.count))
        .sum();
    assert!((68..=70).contains(&arrived), "{arrived}");
}

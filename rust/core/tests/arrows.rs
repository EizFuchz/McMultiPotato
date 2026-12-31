//! Arrows with potions, arrows that burn, and the clouds of lingering potions.

mod common;

use common::{
    client::{Packet, TestClient},
    site::{At, Site, above, look, put},
};
use mc_core::{
    blocks::{Block, Property},
    bytes::Reader,
    crafting::craft,
    generated::{
        ids::{block, effect, item::*, packet::play::clientbound, registry::*},
        potions::POTIONS,
    },
    herds::Species,
    inventory::Stack,
    shots::{Kind, Shot, Tip},
};

const HAND: usize = 36;
const RELEASE: i32 = 6;
const LIT: u8 = 0;

// Numbers of potions, as clients know them.
const SWIFTNESS: u16 = 13;
const HEALING: u16 = 24;
const HARMING: u16 = 26;

fn with_potion(item: u16, potion: u16, count: u8) -> Stack {
    Stack {
        count,
        damage: potion + 1,
        ..Stack::one(item)
    }
}

fn hold(site: &Site, slot: usize, stack: Stack) {
    let mut game = site.game.borrow_mut();
    let player = game.players[0].as_mut().unwrap();
    player.inventory.put(slot, stack);
}

fn shots(site: &Site) -> Vec<Shot> {
    let game = site.game.borrow();
    game.shots.list().iter().flatten().copied().collect()
}

fn shoot(site: &mut Site, pitch: f32) -> Vec<Packet> {
    site.client.use_item(0.0, pitch);
    site.client.wait(20);
    site.client.act(RELEASE, (0, 0, 0));
    site.client.read()
}

/// The strength of an effect, and how long it still lasts.
fn level(site: &Site, slot: usize, kind: u8) -> (u8, u16) {
    let game = site.game.borrow();
    let effects = &game.players[slot].as_ref().unwrap().effects;
    let found = effects.0.iter().find(|e| e.left > 0 && e.kind == kind);
    found.map_or((0, 0), |effect| (effect.level, effect.left))
}

fn health(site: &Site, slot: usize) -> f32 {
    let game = site.game.borrow();
    game.players[slot].as_ref().unwrap().body.health
}

fn set_health(site: &Site, slot: usize, health: f32) {
    let mut game = site.game.borrow_mut();
    let body = &mut game.players[slot].as_mut().unwrap().body;
    (body.health, body.guard) = (health, 0);
}

/// Whether an entity of a kind appeared.
fn has_appeared(packets: &[Packet], kind: i32) -> bool {
    packets.iter().any(|(id, contents)| {
        *id == clientbound::ADD_ENTITY && {
            let mut p = Reader(contents);
            p.varint();
            p.uuid();
            p.varint() == Some(kind)
        }
    })
}

/// A wall of stone in the south of the platform.
fn wall(site: &Site) {
    for dx in -4..=4 {
        for dy in 1..=5 {
            put(&site.game, site.beside(dx, dy, 4), block::STONE);
        }
    }
}

/// Someone else in survival mode.
fn other(site: &Site, at: At) -> TestClient {
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.command("gamemode survival");
    other.stand(above(at), 180.0, 0.0);
    site.game.borrow_mut().players[1].as_mut().unwrap().loading = None;
    other
}

#[test]
fn arrows_take_up_potions() {
    let potion = with_potion(LINGERING_POTION, SWIFTNESS, 1);
    let mut grid = [Stack::one(ARROW); 9];
    assert!(craft(&grid).is_empty());
    grid[4] = potion;
    assert_eq!(craft(&grid), with_potion(TIPPED_ARROW, SWIFTNESS, 8));
    grid[0] = Stack::default();
    assert!(craft(&grid).is_empty());
    let mut grid = [Stack::one(ARROW); 9];
    grid[4] = with_potion(SPLASH_POTION, SWIFTNESS, 1);
    assert!(craft(&grid).is_empty());
}

#[test]
fn tipped_arrows_carry_potions() {
    let mut site = Site::new();
    wall(&site);
    let _other = other(&site, site.beside(0, 0, 2));
    site.client.stand(above(site.beside(0, 0, -3)), 0.0, 0.0);
    site.give(HAND, BOW, 1);
    let arrows = with_potion(TIPPED_ARROW, SWIFTNESS, 3);
    hold(&site, 20, arrows);
    let packets = shoot(&mut site, 3.0);
    let packets = [packets, site.client.wait(5)].concat();
    assert!(has_appeared(&packets, ENTITY_ARROW));
    assert_eq!(site.count(TIPPED_ARROW), 2);
    assert!(health(&site, 1) < 20.0);
    let (strength, left) = level(&site, 1, effect::SPEED);
    assert_eq!(strength, 1);
    assert!((440..=450).contains(&left), "an eighth of it: {left}");

    // Those that work at once are as strong as ever.
    set_health(&site, 1, 20.0);
    hold(&site, 20, with_potion(TIPPED_ARROW, HARMING, 1));
    shoot(&mut site, 3.0);
    site.client.wait(5);
    let left = health(&site, 1);
    assert!(left < 14.0, "{left}");
}

#[test]
fn potions_wear_off_arrows() {
    let mut site = Site::new();
    wall(&site);
    site.give(HAND, BOW, 1);
    let arrows = with_potion(TIPPED_ARROW, SWIFTNESS, 2);
    hold(&site, 20, arrows);
    let packets = shoot(&mut site, 20.0);
    let packets = [packets, site.client.wait(20)].concat();
    let colour = POTIONS[usize::from(SWIFTNESS)].colour as u32;
    let varint: Vec<u8> = (0..5)
        .map(|i| (colour >> (7 * i)) as u8 & 0x7F | if i < 4 { 0x80 } else { 0 })
        .collect();
    let has_colour = |p: &Packet| {
        p.0 == clientbound::SET_ENTITY_DATA && p.1.windows(5).any(|part| part == varint)
    };
    assert!(packets.iter().any(has_colour));
    assert_eq!(shots(&site)[0].tip, Tip::Potion(SWIFTNESS as u8 + 1));
    // It can be picked up again.
    let near = above(site.beside(0, 0, 3));
    site.client.stand(near, 0.0, 0.0);
    site.client.wait(2);
    assert_eq!(site.count(TIPPED_ARROW), 2);
    assert_eq!(site.slot(20), arrows);

    // After half a minute it is a normal one.
    site.client.stand(above(site.floor), 0.0, 20.0);
    site.client.wait(5);
    shoot(&mut site, 20.0);
    site.client.wait(620);
    assert_eq!(shots(&site)[0].tip, Tip::Plain);
    site.client.stand(near, 0.0, 0.0);
    site.client.wait(2);
    assert_eq!((site.count(TIPPED_ARROW), site.count(ARROW)), (1, 1));
}

#[test]
fn spectral_arrows_make_players_glow() {
    let mut site = Site::new();
    wall(&site);
    let _other = other(&site, site.beside(0, 0, 2));
    site.client.stand(above(site.beside(0, 0, -3)), 0.0, 0.0);
    site.give(HAND, BOW, 1);
    site.give(20, SPECTRAL_ARROW, 1);
    let packets = shoot(&mut site, 3.0);
    let packets = [packets, site.client.wait(5)].concat();
    assert!(has_appeared(&packets, ENTITY_SPECTRAL_ARROW));
    let (strength, left) = level(&site, 1, effect::GLOWING);
    assert!(strength == 1 && (190..=200).contains(&left), "{left}");
}

#[test]
fn burning_arrows_light_things() {
    let campfire = Block::of(block::CAMPFIRE);
    let unlit = campfire.with(block::CAMPFIRE, Property::Lit, 1 - LIT);
    let cases = [
        (block::TNT, block::AIR),
        (unlit, block::CAMPFIRE),
        (block::STONE, block::STONE),
    ];
    for (fire, burns) in [(block::FIRE, true), (block::AIR, false)] {
        for (target, after) in cases {
            let mut site = Site::new();
            wall(&site);
            let at = site.beside(0, 1, 3);
            put(&site.game, at, target);
            put(&site.game, site.beside(0, 0, 0), block::NETHERRACK);
            put(&site.game, site.beside(0, 1, 0), fire);
            site.client.stand(above(site.beside(0, 0, -2)), 0.0, 0.0);
            site.client.wait(5);
            site.give(HAND, BOW, 1);
            site.give(20, ARROW, 1);
            let before = look(&site.game, at);
            shoot(&mut site, 17.0);
            site.client.wait(5);
            let shots = shots(&site);
            let arrow = shots.iter().find(|shot| shot.kind == Kind::Arrow).unwrap();
            assert!(arrow.stuck, "{target}");
            assert_eq!(arrow.fire > 0, burns, "{target}");
            let expected = if burns { after } else { before };
            assert_eq!(look(&site.game, at), expected, "{target}");
            let is_tnt = |shot: &Shot| matches!(shot.kind, Kind::Tnt(_));
            let expected = burns && target == block::TNT;
            assert_eq!(shots.iter().any(is_tnt), expected, "{target}");
        }
    }
}

#[test]
fn burning_arrows_burn_and_go_out() {
    let mut site = Site::new();
    wall(&site);
    let _other = other(&site, site.beside(0, 0, 2));
    let lava = site.beside(0, 2, -1);
    put(&site.game, lava, block::LAVA);
    site.client.stand(above(site.beside(0, 0, -3)), 0.0, 0.0);
    site.client.wait(5);
    site.give(HAND, BOW, 1);
    site.give(20, ARROW, 9);
    shoot(&mut site, 3.0);
    site.client.wait(3);
    let fire = |site: &Site| {
        let game = site.game.borrow();
        game.players[1].as_ref().unwrap().body.fire
    };
    assert!((80..=100).contains(&fire(&site)), "{}", fire(&site));

    // Water puts it out on its way.
    for (block, burns) in [(block::AIR, true), (block::WATER, false)] {
        let mut site = Site::new();
        wall(&site);
        let (lava, water) = (site.beside(0, 2, -1), site.beside(0, 2, 1));
        put(&site.game, lava, block::LAVA);
        put(&site.game, water, block);
        site.client.stand(above(site.beside(0, 0, -3)), 0.0, 0.0);
        site.client.wait(5);
        site.give(HAND, BOW, 1);
        site.give(20, ARROW, 9);
        let packets = shoot(&mut site, 0.0);
        let packets = [packets, site.client.wait(4)].concat();
        let shot = shots(&site)[0];
        assert!(shot.stuck);
        assert_eq!(shot.fire > 0, burns);
        let is_shown = |p: &Packet| {
            let mut data = Reader(&p.1);
            p.0 == clientbound::SET_ENTITY_DATA
                && data.varint() == Some(shot.id.into())
                && data.0.starts_with(&[0, 0, 1])
        };
        assert!(packets.iter().any(is_shown), "clients see it burn");
        put(&site.game, lava, block::AIR);
        site.client.wait(170);
        assert_eq!(shots(&site)[0].fire, 0);
    }
}

#[test]
fn lingering_potions_leave_clouds() {
    let mut site = Site::new();
    hold(&site, HAND, with_potion(LINGERING_POTION, SWIFTNESS, 1));
    site.client.use_item(0.0, 90.0);
    let mut packets = Vec::new();
    let is_cloud = |shot: &&Shot| matches!(shot.kind, Kind::Cloud { .. });
    let cloud = |site: &Site| shots(site).iter().find(is_cloud).copied();
    while cloud(&site).is_none() {
        packets.extend(site.client.wait(1));
        assert!(packets.len() < 1000);
    }
    assert!(site.slot(HAND).is_empty());
    packets.extend(site.client.wait(1));
    assert!(has_appeared(&packets, ENTITY_LINGERING_POTION));
    assert!(has_appeared(&packets, ENTITY_AREA_EFFECT_CLOUD));
    assert_eq!(level(&site, 0, effect::SPEED), (0, 0), "not yet");
    site.client.wait(15);
    let (strength, left) = level(&site, 0, effect::SPEED);
    assert_eq!(strength, 1);
    assert!((880..=900).contains(&left), "a quarter of it: {left}");

    // Whoever stays in it gets it again each second, and uses it up.
    let start = 17;
    let mut ticks = 0;
    while cloud(&site).is_some() {
        site.client.wait(1);
        ticks += 1;
        assert!(ticks < 200);
    }
    // 2.5 blocks, minus 0.1 each second, are used up after five times.
    assert!((60..=100).contains(&(start + ticks)), "{ticks}");

    // Without anyone in it, it is there for 25 seconds.
    hold(&site, HAND, with_potion(LINGERING_POTION, HARMING, 1));
    site.client.use_item(0.0, 90.0);
    let away = above(site.beside(4, 0, 4));
    site.client.wait(5);
    site.client.stand(away, 0.0, 0.0);
    site.client.wait(495);
    assert!(cloud(&site).is_some());
    site.client.wait(25);
    assert!(cloud(&site).is_none());
    assert_eq!(health(&site, 0), 20.0);
}

#[test]
fn clouds_heal_and_hurt() {
    // Everyone is healthy at first, except the player.
    for (potion, player, zombie) in [(HEALING, 2.0, -3.0), (HARMING, -3.0, 0.0)] {
        let mut site = Site::new();
        site.game.borrow_mut().mobs.monster_limit = 8;
        site.client.command("time set midnight");
        site.give(HAND, ZOMBIE_SPAWN_EGG, 1);
        let place = site.beside(1, 0, 0);
        site.client.click(place, 1, [0.5, 1.0, 0.5]);
        let zombie_health = |site: &Site| {
            let game = site.game.borrow();
            let mut mobs = game.mobs.list().iter().flatten();
            let zombie = mobs.find(|mob| mob.species == Species::Zombie);
            zombie.map_or(0.0, |mob| mob.health)
        };
        let before = zombie_health(&site);
        assert_eq!(before, 20.0);
        // The zombie would hurt someone in survival mode as well.
        site.client.command("gamemode creative");
        hold(&site, HAND, with_potion(LINGERING_POTION, potion, 1));
        site.client.use_item(0.0, 90.0);
        site.client.wait(8);
        site.client.command("gamemode survival");
        set_health(&site, 0, 10.0);
        let mut seen = Vec::new();
        for _ in 0..12 {
            site.client.wait(1);
            seen.push(health(&site, 0));
        }
        assert!(
            seen.contains(&(10.0 + player)),
            "half as much as a drink: {seen:?}"
        );
        assert_eq!(zombie_health(&site) - before, zombie);
    }
}

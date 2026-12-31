//! Effects of food and others, and the commands for them.

mod common;

use common::client::{Packet, Ram, TestClient};
use common::site::{Site, above, find, look, put};
use mc_core::{
    blocks::{Block, flags},
    body::pos,
    bytes::{Put, Reader},
    effects::Effect,
    generated::ids::{
        block,
        effect::*,
        item,
        packet::play::{clientbound, serverbound},
        registry,
    },
};

const HAND: usize = 36;
/// How long eating takes, in ticks.
const BITE: u32 = 33;

fn eat(site: &mut Site, item: u16) -> Vec<Packet> {
    site.give(HAND, item, 1);
    site.client.use_item(0.0, 0.0);
    site.client.wait(BITE)
}

fn level(site: &Site, kind: u8) -> u8 {
    site.game.borrow().players[0]
        .as_ref()
        .unwrap()
        .effects
        .level(kind)
}

fn effect(site: &Site, kind: u8) -> Effect {
    let game = site.game.borrow();
    let all = &game.players[0].as_ref().unwrap().effects;
    *all.0.iter().find(|e| e.kind == kind && e.left > 0).unwrap()
}

fn gold(site: &Site) -> f32 {
    site.game.borrow().players[0].as_ref().unwrap().body.gold
}

fn set_health(site: &Site, health: f32) {
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .body
        .health = health;
}

/// The effects that a client is told about: number, level from 0, ticks.
fn told(packets: &[Packet]) -> Vec<(i32, i32, i32)> {
    let new = packets
        .iter()
        .filter(|p| p.0 == clientbound::UPDATE_MOB_EFFECT);
    new.map(|(_, contents)| {
        let mut p = Reader(contents);
        assert_eq!(p.varint(), Some(1), "the player's own number");
        let effect = (
            p.varint().unwrap(),
            p.varint().unwrap(),
            p.varint().unwrap(),
        );
        assert_eq!((p.u8(), p.0.len()), (Some(6), 0));
        effect
    })
    .collect()
}

fn ended(packets: &[Packet]) -> Vec<i32> {
    let old = packets
        .iter()
        .filter(|p| p.0 == clientbound::REMOVE_MOB_EFFECT);
    old.map(|(_, contents)| {
        let mut p = Reader(contents);
        p.varint().unwrap();
        p.varint().unwrap()
    })
    .collect()
}

/// Lets the player fall onto the platform.
fn fall(site: &mut Site, height: f64) {
    let feet = above(site.floor);
    for up in [height, height / 2.0, 0.0] {
        site.client.write(serverbound::MOVE_PLAYER_POS, |p| {
            p.f64(feet[0]);
            p.f64(feet[1] + up);
            p.f64(feet[2]);
            p.u8(u8::from(up == 0.0));
        });
        site.client.read();
    }
}

#[test]
fn golden_apples_heal_and_protect() {
    let mut site = Site::new();
    set_health(&site, 10.0);
    let hungry = |site: &Site| {
        let mut game = site.game.borrow_mut();
        let body = &mut game.players[0].as_mut().unwrap().body;
        (body.food, body.saturation) = (10, 0.0); // so that nothing heals on its own
    };
    hungry(&site);
    let told = told(&eat(&mut site, item::GOLDEN_APPLE));
    assert_eq!(
        told,
        [(REGENERATION.into(), 1, 99), (ABSORPTION.into(), 0, 2399)]
    );
    assert_eq!((gold(&site), site.count(item::GOLDEN_APPLE)), (4.0, 0));
    let packets = site.client.wait(101);
    assert_eq!(ended(&packets), [i32::from(REGENERATION)]);
    assert_eq!(site.health().0, 14.0);

    // Golden hearts go first.
    let height = 7.0;
    fall(&mut site, height);
    site.client.wait(1);
    assert_eq!(gold(&site), 0.0);
    assert_eq!(site.health().0, 14.0);
    let packets = site.client.wait(2);
    assert_eq!(
        level(&site, ABSORPTION),
        0,
        "it is over without golden hearts"
    );
    drop(packets);
}

#[test]
fn rotten_flesh_makes_hungry() {
    let mut site = Site::new();
    let mut count = 0;
    for _ in 0..200 {
        site.client.command("effect clear");
        site.game.borrow_mut().players[0]
            .as_mut()
            .unwrap()
            .body
            .food = 10;
        eat(&mut site, item::ROTTEN_FLESH);
        if level(&site, HUNGER) == 1 {
            count += 1;
        }
    }
    assert!((140..=180).contains(&count), "80%: {count}");
    // Each second costs 0.1, and 4 cost one point of saturation or food.
    let mut site = Site::new();
    site.client.command("effect give @s hunger 100 3");
    site.client.wait(2);
    let feel = |site: &Site| {
        let game = site.game.borrow();
        let body = &game.players[0].as_ref().unwrap().body;
        f32::from(body.food) + body.saturation
    };
    let before = feel(&site);
    site.client.wait(1000);
    assert!(
        (before - feel(&site) - 5.0).abs() <= 1.0,
        "{before} {}",
        feel(&site)
    );
}

#[test]
fn poison_hurts_but_does_not_kill() {
    let mut site = Site::new();
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .body
        .food = 10;
    eat(&mut site, item::SPIDER_EYE);
    assert_eq!(effect(&site, POISON).level, 1);
    site.client.wait(100);
    assert_eq!(site.health().0, 16.0);
    assert_eq!(level(&site, POISON), 0);
    site.client.command("effect give @s minecraft:poison 60 4");
    site.client.wait(800);
    assert_eq!(site.health().0, 1.0);

    // Milk helps against everything, and honey against poison.
    let packets = eat(&mut site, item::HONEY_BOTTLE);
    drop(packets);
    site.client.wait(8);
    assert_eq!(level(&site, POISON), 0);
    assert_eq!(site.count(item::GLASS_BOTTLE), 1);
    site.client.command("effect give @s poison 60 4");
    site.client.command("effect give @s speed");
    site.client.wait(1);
    let packets = eat(&mut site, item::MILK_BUCKET);
    let mut over = ended(&packets);
    over.sort();
    assert_eq!(over, [i32::from(SPEED), i32::from(POISON)]);
    assert_eq!(site.count(item::BUCKET), 1);

    // Withering does kill.
    site.client.command("effect give @s wither 60");
    let packets = site.client.wait(50);
    let died = packets
        .iter()
        .find(|p| p.0 == clientbound::PLAYER_COMBAT_KILL);
    let story = String::from_utf8_lossy(&died.unwrap().1).into_owned();
    assert!(story.contains("death.attack.wither"), "{story}");
}

#[test]
fn effects_stay_after_rejoining_but_not_after_dying() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.client.command("effect give @s absorption 600 2");
    site.client.command("effect give @s night_vision 100");
    site.client.wait(100);
    let Site { game, client, .. } = site;
    let slot = 0;
    drop(client);
    game.borrow_mut().leave(slot);
    let mut client = TestClient::enter(&game, "Tester_1");
    let told = told(&client.wait(3));
    // Entering takes the first packets, so ask the game as well.
    let effects = game.borrow().players[0].as_ref().unwrap().effects;
    assert_eq!(
        [ABSORPTION, NIGHT_VISION].map(|kind| effects.level(kind)),
        [3, 1]
    );
    assert!(
        effects
            .0
            .iter()
            .all(|e| [0, 11_900, 1_900].iter().any(|t| e.left.abs_diff(*t) < 40))
    );
    assert_eq!(game.borrow().players[0].as_ref().unwrap().body.gold, 12.0);
    drop(told);
    client.command("kill");
    client.wait(30);
    let effects = game.borrow().players[0].as_ref().unwrap().effects;
    assert_eq!(effects, Default::default());
}

#[test]
fn some_effects_protect() {
    let mut site = Site::new();
    let lava = |site: &Site| put(&site.game, site.beside(0, 1, 0), block::LAVA);
    site.client.command("effect give @s fire_resistance 60");
    lava(&site);
    site.client.wait(60);
    assert_eq!(site.health().0, 20.0);
    site.client.command("effect clear");
    site.client.wait(15);
    assert!(site.health().0 < 20.0);

    let mut site = Site::new();
    site.client.command("effect give @s resistance 60 1");
    lava(&site);
    site.client.wait(11);
    let lost = 20.0 - site.health().0;
    assert!((2.3..=2.5).contains(&lost), "60% of 4: {lost}");

    // Under water, and nothing to breathe.
    for breathes in [true, false] {
        let mut site = Site::new();
        for y in 1..=3 {
            put(&site.game, site.beside(0, y, 0), block::WATER);
        }
        if breathes {
            site.client.command("effect give @s water_breathing 60");
        }
        site.client.wait(400);
        assert_eq!(site.health().0 == 20.0, breathes);
    }
}

#[test]
fn falls_hurt_less_with_some_effects() {
    for (effect, lost) in [
        ("", 7.0),
        ("jump_boost 60 2", 4.0),
        ("slow_falling 60", 0.0),
    ] {
        let mut site = Site::new();
        if !effect.is_empty() {
            site.client.command(&format!("effect give @s {effect}"));
        }
        site.client.wait(2);
        fall(&mut site, 10.0);
        site.client.wait(1);
        assert_eq!(20.0 - site.health().0, lost, "{effect}");
    }
}

#[test]
fn haste_and_fatigue_change_how_long_digging_takes() {
    // Dirt takes 0.75 seconds by hand.
    for (effect, ticks) in [("", 15), ("haste 60 4", 8), ("mining_fatigue 60", 50)] {
        let mut site = Site::new();
        let at = site.beside(1, 0, 1);
        put(&site.game, at, block::DIRT);
        if !effect.is_empty() {
            site.client.command(&format!("effect give @s {effect}"));
        }
        site.client.wait(1);
        site.dig(at, ticks as f32 / 20.0);
        assert_eq!(look(&site.game, at), block::AIR);
    }
}

/// The modifiers of an attribute that a client is told about: base, names and shares.
fn changes(packets: &[Packet], attribute: i32) -> Option<(f64, Vec<(String, f64)>)> {
    let all = packets.iter().rev();
    let mut all = all.filter(|p| p.0 == clientbound::UPDATE_ATTRIBUTES);
    all.find_map(|(_, contents)| {
        let mut p = Reader(contents);
        p.varint();
        for _ in 0..p.varint()? {
            let (kind, base) = (p.varint()?, f64::from_bits(p.i64()? as u64));
            let changes = (0..p.varint()?).map(|_| {
                let name = p.string().unwrap().to_owned();
                let share = f64::from_bits(p.i64().unwrap() as u64);
                p.varint().unwrap();
                (name, share)
            });
            let changes = changes.collect();
            if kind == attribute {
                return Some((base, changes));
            }
        }
        None
    })
}

#[test]
fn clients_learn_how_fast_they_are() {
    let mut site = Site::new();
    site.client.command("effect give @s speed 5 1");
    let packets = site.client.wait(2);
    let (base, now) = changes(&packets, registry::ATTRIBUTE_MOVEMENT_SPEED).unwrap();
    assert_eq!(
        (base, now),
        (0.1, vec![("minecraft:effect.speed".into(), 0.4)])
    );
    let packets = site.client.wait(101);
    let (_, now) = changes(&packets, registry::ATTRIBUTE_MOVEMENT_SPEED).unwrap();
    assert_eq!(now, []);
    site.client.command("effect give @s slowness 5");
    let packets = site.client.wait(2);
    let (_, now) = changes(&packets, registry::ATTRIBUTE_MOVEMENT_SPEED).unwrap();
    assert_eq!(now, [("minecraft:effect.slowness".into(), -0.15)]);
    site.client.command("effect give @s haste 5 1");
    let packets = site.client.wait(2);
    let (base, now) = changes(&packets, registry::ATTRIBUTE_ATTACK_SPEED).unwrap();
    assert!((base + now[0].1 - 4.8).abs() < 1e-5, "{now:?}");
}

#[test]
fn chorus_fruit_moves_players() {
    let mut site = Site::new();
    // There is more ground than the platform.
    for x in -10..=10 {
        for z in -10..=10 {
            put(&site.game, site.beside(x, 0, z), block::STONE);
        }
    }
    let from = above(site.floor);
    let mut moved = 0;
    for _ in 0..10 {
        site.client.stand(from, 0.0, 0.0);
        site.game.borrow_mut().players[0]
            .as_mut()
            .unwrap()
            .body
            .food = 10;
        let packets = eat(&mut site, item::CHORUS_FRUIT);
        let mut told = find(&packets, clientbound::PLAYER_POSITION).unwrap();
        let number = told.varint().unwrap();
        site.client
            .write(serverbound::ACCEPT_TELEPORTATION, |p| p.varint(number));
        let at = site.game.borrow().players[0].as_ref().unwrap().at;
        let [x, y, z] = [0, 1, 2].map(|i| (at[i] - from[i]).abs());
        // It goes on down to the next ground, however far that is.
        assert!(
            x <= 8.0 && z <= 8.0 && (y == 0.0 || at[1] < 120.0),
            "{at:?}"
        );
        let feet = pos(at);
        let block = |up: i32| look(&site.game, (feet.x, feet.y + up, feet.z));
        assert!(Block::of(block(-1)).has(flags::SOLID));
        assert!(
            [0, 1]
                .iter()
                .all(|&up| !Block::of(block(up)).has(flags::SOLID))
        );
        moved += i32::from(x + z > 0.0);
    }
    assert_eq!(moved, 10);
}

#[test]
fn commands_give_effects_and_experience() {
    let mut site = Site::new();
    let level_of = |site: &Site| {
        site.game.borrow().players[0]
            .as_ref()
            .unwrap()
            .experience
            .level
    };
    site.client.command("xp add @s 7");
    assert_eq!(level_of(&site), 1);
    site.client.command("experience add @s 29 levels");
    assert_eq!(level_of(&site), 30);
    site.client.command("effect give @s speed");
    assert_eq!(effect(&site, SPEED).left, 600);
    site.client.command("effect give @s speed infinite 255");
    assert_eq!(
        (effect(&site, SPEED).left, effect(&site, SPEED).level),
        (65_535, 255)
    );
    site.client.command("effect give @s instant_damage");
    assert_eq!(site.health().0, 14.0);
    site.client.command("effect give @s instant_health");
    assert_eq!(site.health().0, 18.0);
    for wrong in [
        "effect",
        "effect give",
        "effect give @s",
        "effect give @s nothing",
        "xp add @s x",
        "effect give Somebody speed",
        "effect give @s speed 0",
        "xp",
        "gamemode",
        "",
        "effect give @s speed -1",
        "effect give @s speed 1 300",
        "time set",
        "fly",
    ] {
        site.client.read();
        site.client.command(wrong);
        let packets = site.client.read();
        let hint = packets.iter().filter(|p| p.0 == clientbound::SYSTEM_CHAT);
        assert_eq!(hint.count(), 1, "{wrong}");
    }
}

//! Loading crossbows, shooting with them, and what their enchantments do.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    duel::{Duel, HAND},
    site::{Site, above, find, put},
};
use mc_core::{
    bytes::{Put, Reader},
    enchantments::kind::{MULTISHOT, PIERCING, QUICK_CHARGE, UNBREAKING},
    generated::feats::ADVENTURE_OL_BETSY,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    inventory::{OTHER_HAND, Stack},
    mobs::{MAX_ANIMALS, Mob},
    shots::{Shot, Tip},
    walking::{Motion, Spot},
};

const RELEASE: i32 = 6;
const SOUTH: f32 = 0.0;
const ARROWS: usize = 20;
/// This potion is the swiftness that lasts long, as a number plus one.
const SWIFT: u16 = 15;

fn shots(site: &Site) -> Vec<Shot> {
    let game = site.game.borrow();
    game.shots.list().iter().flatten().copied().collect()
}

fn hears(packets: &[Packet], sound: i32) -> bool {
    let mut sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds.any(|p| Reader(&p.1).varint() == Some(sound + 1))
}

/// Pulls the string of the crossbow in the hand for some ticks, and lets go.
fn load(client: &mut TestClient, ticks: u32) -> Vec<Packet> {
    client.use_item(SOUTH, 0.0);
    let mut told = client.wait(ticks);
    client.act(RELEASE, (0, 0, 0));
    told.extend(client.read());
    told
}

fn has_string_pulled(site: &Site) -> bool {
    site.slot(HAND).is_loaded()
}

/// What the client is told about a place in its inventory: what follows the item and its count.
fn told_about(packets: &[Packet], place: i16) -> Option<Vec<u8>> {
    let slots = packets
        .iter()
        .filter(|p| p.0 == clientbound::CONTAINER_SET_SLOT);
    let read = |p: &Packet| {
        let mut p = Reader(&p.1);
        let (_, _, slot) = (p.varint()?, p.varint()?, p.i16()?);
        let (_, _) = (p.varint()?, p.varint()?);
        (slot == place).then(|| p.0.to_vec())
    };
    slots.filter_map(read).next_back()
}

#[test]
fn loading_takes_a_while_and_is_kept() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.give(HAND, CROSSBOW, 1);
    site.give(ARROWS, ARROW, 2);
    load(&mut site.client, 24);
    assert!(!has_string_pulled(&site));
    assert_eq!(site.count(ARROW), 2);

    site.client.use_item(SOUTH, 0.0);
    for (ticks, sound) in [
        (5, SOUND_CROSSBOW_LOADING_START),
        (8, SOUND_CROSSBOW_LOADING_MIDDLE),
        (12, SOUND_CROSSBOW_LOADING_END),
    ] {
        assert!(!hears(&site.client.wait(ticks - 1), sound), "{sound}");
        let told = site.client.wait(1);
        assert!(hears(&told, sound), "{sound}");
        if sound == SOUND_CROSSBOW_LOADING_END {
            let arrow = [COMPONENT_CHARGED_PROJECTILES as u8, 1];
            let arrow = arrow
                .iter()
                .chain(&[0x80 | (ARROW & 127) as u8, (ARROW >> 7) as u8]);
            let expected: Vec<u8> = [1, 0]
                .iter()
                .chain(arrow)
                .chain(&[1, 0, 0])
                .copied()
                .collect();
            assert_eq!(told_about(&told, HAND as i16), Some(expected));
        }
    }
    assert!(has_string_pulled(&site));
    assert_eq!(site.count(ARROW), 1);
    // Holding it longer does nothing.
    site.client.wait(40);
    site.client.act(RELEASE, (0, 0, 0));
    site.client.read();
    assert_eq!((shots(&site).len(), site.count(ARROW)), (0, 1));

    site.game.borrow_mut().leave(0);
    drop(site);
    let site = Site::on(&flash);
    assert!(has_string_pulled(&site), "also after a restart");
}

#[test]
fn it_shoots_with_one_click() {
    let mut site = Site::new();
    site.give(HAND, CROSSBOW, 1);
    site.give(ARROWS, ARROW, 1);
    load(&mut site.client, 25);
    assert!(!site.has_done(ADVENTURE_OL_BETSY));
    site.client.use_item(SOUTH, 0.0);
    let told = site.client.read();
    assert!(hears(&told, SOUND_CROSSBOW_SHOOT));
    let all = shots(&site);
    assert_eq!(all.len(), 1);
    let speed = all[0].speed.iter().map(|c| c * c).sum::<f32>().sqrt();
    assert!((2.9..3.3).contains(&speed), "{speed}");
    assert!(all[0].critical && all[0].tip == Tip::Plain);
    let left = site.slot(HAND);
    assert_eq!((left.item, left.extra, left.damage), (CROSSBOW, 0, 1));
    assert!(site.has_done(ADVENTURE_OL_BETSY));

    // Without arrows, there is nothing to load.
    load(&mut site.client, 40);
    assert!(!has_string_pulled(&site));
    // Players in creative mode don't need any.
    site.client.command("gamemode creative");
    load(&mut site.client, 25);
    assert!(has_string_pulled(&site));
    assert_eq!(site.slot(HAND).damage, 1);
}

#[test]
fn it_remembers_which_arrow_it_was() {
    let mut site = Site::new();
    for (arrow, tip) in [
        (
            Stack {
                damage: SWIFT,
                ..Stack::one(TIPPED_ARROW)
            },
            Tip::Potion(SWIFT as u8),
        ),
        (Stack::one(SPECTRAL_ARROW), Tip::Spectral),
    ] {
        site.give(HAND, CROSSBOW, 1);
        {
            let mut game = site.game.borrow_mut();
            game.players[0]
                .as_mut()
                .unwrap()
                .inventory
                .put(ARROWS, arrow);
        }
        load(&mut site.client, 25);
        let stack = site.slot(HAND);
        let extra = site.game.borrow_mut().world.edits.extra(stack);
        assert!(extra.loaded > 1);
        site.client.use_item(SOUTH, -40.0);
        site.client.read();
        assert_eq!(shots(&site).last().unwrap().tip, tip);
    }
}

#[test]
fn quick_charge_makes_it_faster() {
    for (level, ticks) in [(1, 20), (2, 15), (3, 10)] {
        let mut site = Site::new();
        site.charm(0, HAND, CROSSBOW, &[(QUICK_CHARGE, level)]);
        let before = site.slot(HAND);
        site.give(ARROWS, ARROW, 1);
        load(&mut site.client, ticks - 1);
        assert!(!has_string_pulled(&site));
        let told = load(&mut site.client, ticks);
        let sound = SOUND_CROSSBOW_QUICK_CHARGE_1 + i32::from(level) - 1;
        assert!(hears(&told, sound) && !hears(&told, SOUND_CROSSBOW_LOADING_MIDDLE));
        let loaded = site.slot(HAND);
        assert!(loaded.is_loaded() && loaded.is_enchanted());
        site.client.use_item(SOUTH, 0.0);
        site.client.read();
        assert_eq!(site.slot(HAND).extra, before.extra, "as it was before");
    }
}

#[test]
fn multishot_shoots_three_arrows() {
    let mut site = Site::new();
    for dx in -4..=4 {
        for dy in 1..=5 {
            put(&site.game, site.beside(dx, dy, 4), block::STONE);
        }
    }
    site.charm(0, HAND, CROSSBOW, &[(MULTISHOT, 1)]);
    site.give(ARROWS, ARROW, 5);
    let told = load(&mut site.client, 25);
    let about = told_about(&told, HAND as i16).unwrap();
    assert_eq!(about[..2], [2, 0]);
    let arrows = about
        .windows(2)
        .filter(|two| *two == [0x80 | (ARROW & 127) as u8, (ARROW >> 7) as u8]);
    assert_eq!(arrows.count(), 3, "{about:?}");
    site.client.use_item(SOUTH, 0.0);
    site.client.read();
    let mut all = shots(&site);
    all.sort_by(|a, b| a.speed[0].total_cmp(&b.speed[0]));
    let angles: Vec<f32> = all
        .iter()
        .map(|shot| shot.speed[0].atan2(shot.speed[2]).to_degrees())
        .collect();
    assert_eq!(angles.len(), 3);
    for (angle, expected) in angles.iter().zip([-10.0, 0.0, 10.0]) {
        assert!((angle - expected).abs() < 2.5, "{angles:?}");
    }
    assert_eq!((site.count(ARROW), site.slot(HAND).damage), (4, 3));

    // Only the one in the middle can be picked up again.
    site.client.wait(20);
    for shot in shots(&site) {
        let [x, _, z] = shot.spot.exact();
        site.client.stand([x, 201.0, z - 0.5], SOUTH, 0.0);
        site.client.wait(5);
    }
    assert_eq!((site.count(ARROW), shots(&site).len()), (5, 2));
}

/// Cows in a row behind each other, who don't move.
fn row(site: &mut Site, count: i32) {
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let held = site.slot(HAND);
    for i in 0..count {
        site.give(HAND, Species::Cow.egg(), 1);
        let at = site.beside(0, 0, 3);
        site.client.click(at, 1, [0.5, 1.0, 0.5]);
        site.client.read();
        let (x, y, z) = site.beside(0, 0, 3 + 2 * i);
        let mut game = site.game.borrow_mut();
        let mut cows = game.mobs.all_mut();
        let cow = cows
            .find(|mob| mob.motion.spot.cell.y > 150 && mob.health <= 10.0)
            .unwrap();
        cow.motion = Motion::new(Spot::new(above((x, y, z))));
        cow.health = 50.0;
    }
    let mut game = site.game.borrow_mut();
    game.players[0].as_mut().unwrap().inventory.put(HAND, held);
}

fn cows(site: &Site) -> Vec<Mob> {
    let game = site.game.borrow();
    let cows = game.mobs.animals().filter(|mob| mob.health > 10.0);
    let mut cows: Vec<Mob> = cows.copied().collect();
    cows.sort_by_key(|cow| cow.motion.spot.cell.z);
    cows
}

#[test]
fn piercing_goes_through_several() {
    for level in 0..=4 {
        let mut site = Site::new();
        match level {
            0 => site.give(HAND, CROSSBOW, 1),
            _ => site.charm(0, HAND, CROSSBOW, &[(PIERCING, level)]),
        }
        site.give(ARROWS, ARROW, 1);
        load(&mut site.client, 25);
        row(&mut site, 6);
        site.client.use_item(SOUTH, 5.0);
        let told = site.client.wait(6);
        let hurt: Vec<bool> = cows(&site).iter().map(|cow| cow.health < 50.0).collect();
        let expected: Vec<bool> = (0..6).map(|i| i <= level).collect();
        assert_eq!(hurt, expected, "{level}");
        assert!(shots(&site).is_empty(), "the last one ends its flight");
        assert!(hears(&told, SOUND_CROSSBOW_HIT));
        // Nobody was hit twice.
        for cow in cows(&site) {
            assert!(cow.health > 50.0 - 12.0, "{}", cow.health);
        }
    }
}

#[test]
fn an_arrow_that_went_through_can_be_fetched() {
    let mut site = Site::new();
    for dx in -4..=4 {
        for dy in 1..=5 {
            put(&site.game, site.beside(dx, dy, 4), block::STONE);
        }
    }
    site.charm(0, HAND, CROSSBOW, &[(PIERCING, 1)]);
    site.give(ARROWS, ARROW, 1);
    load(&mut site.client, 25);
    row(&mut site, 1);
    {
        let mut game = site.game.borrow_mut();
        let (x, y, z) = site.floor;
        let mut cows = game.mobs.all_mut();
        let cow = cows.find(|mob| mob.health > 10.0).unwrap();
        cow.motion = Motion::new(Spot::new(above((x, y, z + 2))));
    }
    site.client.use_item(SOUTH, 20.0);
    site.client.wait(10);
    assert!(cows(&site)[0].health < 50.0);
    let shot = shots(&site)[0];
    assert!(shot.stuck);
    let [x, _, z] = shot.spot.exact();
    site.client.stand([x, 201.0, z - 0.5], SOUTH, 0.0);
    site.client.wait(10);
    assert_eq!(site.count(ARROW), 1);
}

#[test]
fn piercing_ignores_shields() {
    for (level, is_hurt) in [(0, false), (1, true)] {
        let mut duel = Duel::new();
        duel.site.charm(0, HAND, CROSSBOW, &[(UNBREAKING, 1)]);
        if level > 0 {
            duel.site.charm(0, HAND, CROSSBOW, &[(PIERCING, level)]);
        }
        duel.give(0, ARROWS, ARROW);
        duel.give(1, OTHER_HAND, SHIELD);
        load(&mut duel.site.client, 25);
        duel.raise_shield();
        duel.wait(10);
        duel.site.client.use_item(SOUTH, 0.0);
        duel.wait(3);
        let health = duel.with(1, |p| p.body.health);
        assert_eq!(health < 20.0, is_hurt, "{level} {health}");
    }
}

#[test]
fn others_see_that_it_is_loaded() {
    let mut duel = Duel::new();
    duel.site.charm(0, HAND, CROSSBOW, &[(QUICK_CHARGE, 1)]);
    duel.give(0, ARROWS, ARROW);
    let gear = |told: &[Packet]| {
        let mut p = find(told, clientbound::SET_EQUIPMENT).unwrap();
        let (_, place, count, item) = (p.varint(), p.u8(), p.varint(), p.varint());
        assert_eq!(
            (place, count, item),
            (Some(0), Some(1), Some(CROSSBOW.into()))
        );
        p.0.to_vec()
    };
    let [_, told] = duel.wait(1);
    let shines = [COMPONENT_GLINT as u8, 1];
    assert_eq!(gear(&told), [&[1, 0], &shines[..]].concat());
    load(&mut duel.site.client, 20);
    let [_, told] = duel.wait(1);
    let arrow = [
        COMPONENT_CHARGED_PROJECTILES as u8,
        1,
        0x80 | (ARROW & 127) as u8,
        (ARROW >> 7) as u8,
        1,
        0,
        0,
    ];
    assert_eq!(gear(&told), [&[2, 0], &shines[..], &arrow[..]].concat());
}

#[test]
fn creative_mode_knows_loaded_ones() {
    let mut site = Site::new();
    site.client.command("gamemode creative");
    let mut set = |item: u16, value: &[u8]| {
        site.client.write(serverbound::SET_CREATIVE_MODE_SLOT, |p| {
            p.i16(HAND as i16);
            p.varint(1);
            p.varint(item.into());
            p.put(&[1, 0]);
            p.varint(COMPONENT_CHARGED_PROJECTILES);
            p.varint(value.len() as i32);
            p.put(value);
        });
        site.client.read();
        let stack = site.slot(HAND);
        assert_eq!(stack.item, item);
        site.game.borrow_mut().world.edits.extra(stack).loaded
    };
    let number = |item: u16| [0x80 | (item & 127) as u8, (item >> 7) as u8];
    let arrow = [&[1], &number(ARROW)[..], &[1, 0, 0]].concat();
    assert_eq!(set(CROSSBOW, &arrow), 1);
    assert_eq!(set(STONE, &arrow), 0);
    let potion = [COMPONENT_POTION_CONTENTS as u8, 1, SWIFT as u8 - 1, 0, 0, 0];
    let tipped = [&[3], &number(TIPPED_ARROW)[..], &[1, 1, 0], &potion[..]].concat();
    assert_eq!(set(CROSSBOW, &tipped), 3 + SWIFT as u8);
    // Nobody has to be thrown out for these.
    assert_eq!(set(CROSSBOW, &[0]), 0);
    assert_eq!(set(CROSSBOW, &[1]), 0);
    assert_eq!(set(CROSSBOW, &[1, 1, 1, 0, 0]), 0);
}

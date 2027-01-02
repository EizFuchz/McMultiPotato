//! Fishing.

mod common;

use std::collections::BTreeMap;

use common::{
    client::{Packet, TestClient},
    site::{Site, above, put},
};
use mc_core::{
    bytes::Reader,
    enchantments::kind::{LUCK_OF_THE_SEA, LURE},
    fishing::Line,
    game::Player,
    generated::feats::HUSBANDRY_FISHY_BUSINESS,
    generated::ids::{block, effect, item::*, packet::play::clientbound, registry::*},
    herds::Species,
    inventory::Stack,
    loose::Loose,
    shots::{Kind, Shot},
};

const HAND: usize = 36;
const UP: i32 = 1;
/// From the middle of the platform to the middle of the pool.
const AIM: f32 = 1.0;

/// A platform with a pool in the south, 9 blocks wide and 2 deep, and a rod in the hand.
fn pool() -> Site {
    let mut site = Site::new();
    for dx in -5..=5 {
        for dz in 5..=15 {
            let is_edge = dx == -5 || dx == 5 || dz == 5 || dz == 15;
            for dy in -2..=0 {
                let is_water = !is_edge && dy > -2;
                let state = if is_water { block::WATER } else { block::STONE };
                put(&site.game, site.beside(dx, dy, dz), state);
            }
        }
    }
    site.give(HAND, FISHING_ROD, 1);
    site
}

fn with<T>(site: &Site, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[0].as_mut().unwrap())
}

fn line(site: &Site) -> Option<Line> {
    with(site, |player| player.line)
}

fn bobber(site: &Site) -> Option<Shot> {
    let game = site.game.borrow();
    let mut shots = game.shots.list().iter().flatten();
    shots
        .find(|shot| matches!(shot.kind, Kind::Bobber { .. }))
        .copied()
}

fn items(site: &Site) -> Vec<Loose> {
    let game = site.game.borrow();
    game.pile.items().iter().flatten().copied().collect()
}

/// Lets time pass until something happens. Returns the number of ticks.
fn wait_until(site: &mut Site, most: u32, happens: impl Fn(&Site) -> bool) -> (u32, Vec<Packet>) {
    let mut packets = Vec::new();
    for ticks in 0..most {
        if happens(site) {
            return (ticks, packets);
        }
        packets.extend(site.client.wait(1));
    }
    panic!("nothing happened within {most} ticks");
}

/// What the clients know about the bobber: what hangs on it, and whether a fish bites.
fn told(packets: &[Packet], id: u16) -> Vec<(i32, bool)> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        (p.varint().unwrap() == i32::from(id)).then(|| {
            assert_eq!([p.u8().unwrap(), p.u8().unwrap()], [8, 1]);
            let holds = p.varint().unwrap();
            assert_eq!([p.u8().unwrap(), p.u8().unwrap()], [9, 8]);
            let bites = p.u8().unwrap() == 1;
            assert_eq!(p.0, [0xFF]);
            (holds, bites)
        })
    };
    data.filter_map(read).collect()
}

fn count(packets: &[Packet], id: i32) -> usize {
    packets.iter().filter(|packet| packet.0 == id).count()
}

#[test]
fn a_fish_bites_after_a_while() {
    let mut site = pool();
    let mut waits = Vec::new();
    for round in 0..20 {
        site.client.use_item(0.0, AIM);
        let new = site.client.read();
        let shot = bobber(&site).expect("it flies");
        let own = with(&site, |player| player.id);
        let added = new.iter().find(|p| p.0 == clientbound::ADD_ENTITY).unwrap();
        let mut p = Reader(&added.1);
        assert_eq!(p.varint(), Some(shot.id.into()));
        p.uuid().unwrap();
        assert_eq!(p.varint(), Some(ENTITY_FISHING_BOBBER));
        assert!(added.1.ends_with(&[own as u8]), "clients need the owner");
        assert_eq!(told(&new, shot.id), [(0, false)]);

        let (ticks, _) = wait_until(&mut site, 100, |site| line(site).unwrap().calm > 0);
        assert!((5..60).contains(&ticks), "{ticks}");
        site.client.wait(40);
        let at = bobber(&site).unwrap().spot;
        assert_eq!(at.cell.y, 200);
        assert!((0.7..1.0).contains(&at.part[1]), "it floats: {at:?}");

        let bites = |site: &Site| line(site).unwrap().bites > 0;
        let (ticks, packets) = wait_until(&mut site, 700, bites);
        waits.push(ticks + 40);
        assert_eq!(told(&packets, shot.id).last(), Some(&(0, true)));
        assert!(count(&packets, clientbound::LEVEL_PARTICLES) > 20);

        let used = site.slot(HAND).damage;
        if round % 2 == 0 {
            // Nobody pulls, so the fish leaves, and another one comes.
            let is_gone = |site: &Site| line(site).unwrap().bites == 0;
            let (ticks, packets) = wait_until(&mut site, 50, is_gone);
            assert!((19..=40).contains(&ticks), "{ticks}");
            assert_eq!(told(&packets, shot.id).last(), Some(&(0, false)));
            site.client.use_item(0.0, AIM);
            assert_eq!(site.slot(HAND).damage, used);
            assert!(items(&site).is_empty());
        } else {
            let points = with(&site, |player| player.experience.total);
            site.client.use_item(0.0, AIM);
            assert_eq!(site.slot(HAND).damage, used + 1);
            assert_eq!(items(&site).len(), 1);
            wait_until(&mut site, 100, |site| items(site).is_empty());
            site.client.wait(40);
            let more = with(&site, |player| player.experience.total) - points;
            assert!((1..=6).contains(&more), "{more}");
        }
        assert!(bobber(&site).is_none() && line(&site).is_none());
        for slot in 9..45 {
            if slot != HAND {
                site.give(slot, 0, 0);
            }
        }
    }
    // 5 to 30 seconds until a fish comes, and 1 to 4 until it bites.
    assert!(waits.iter().all(|wait| (118..=720).contains(wait)));
    let mean = waits.iter().sum::<u32>() / waits.len() as u32;
    assert!((250..550).contains(&mean), "{mean}");
}

#[test]
fn a_roof_scares_fish_away() {
    let mean = |has_roof: bool| {
        let mut site = pool();
        for dx in -5..=5 {
            for dz in 5..=15 {
                if has_roof {
                    put(&site.game, site.beside(dx, 8, dz), block::STONE);
                }
            }
        }
        let mut all = 0;
        for _ in 0..12 {
            site.client.use_item(0.0, AIM);
            site.client.wait(1);
            let bites = |site: &Site| line(site).unwrap().bites > 0;
            all += wait_until(&mut site, 2000, bites).0;
            site.client.use_item(0.0, AIM);
            // Otherwise, the next bobber would hit it.
            *site.game.borrow_mut().pile = Default::default();
        }
        all / 12
    };
    let (open, covered) = (mean(false), mean(true));
    assert!(covered > open * 3 / 2, "{open} and {covered}");
}

#[test]
fn what_is_in_the_water() {
    let mut site = pool();
    let mut found = |is_open: bool, luck: u8| {
        let mut all = BTreeMap::<u16, u32>::new();
        for i in 0..4000 {
            site.client.use_item(0.0, AIM);
            with(&site, |player| {
                let line = player.line.as_mut().unwrap();
                (line.bites, line.is_open) = (5, is_open);
                player.effects = Default::default();
                if luck > 0 {
                    player.effects.0[0] = mc_core::effects::Effect {
                        kind: effect::LUCK,
                        level: luck,
                        left: 1000,
                    };
                }
                player
                    .inventory
                    .put(HAND, Stack::new(FISHING_ROD.into(), 1));
            });
            site.client.use_item(0.0, AIM);
            for item in items(&site) {
                let expected = if item.stack.item == INK_SAC { 10 } else { 1 };
                assert_eq!(item.stack.count, expected);
                let is_magic = [BOW, ENCHANTED_BOOK].contains(&item.stack.item);
                assert!(!is_magic || item.stack.is_enchanted());
                assert_ne!(item.stack.item, BOOK);
                *all.entry(item.stack.item).or_default() += 1;
            }
            *site.game.borrow_mut().pile = Default::default();
            if i % 50 == 0 {
                site.client.read();
            }
        }
        all
    };
    let share = |all: &BTreeMap<u16, u32>, items: &[u16]| {
        items.iter().filter_map(|item| all.get(item)).sum::<u32>() as f32 / 4000.0
    };
    const FISH: [u16; 4] = [COD, SALMON, TROPICAL_FISH, PUFFERFISH];
    const TREASURE: [u16; 5] = [NAME_TAG, SADDLE, BOW, ENCHANTED_BOOK, NAUTILUS_SHELL];
    let near = |share: f32, expected: f32| {
        assert!((share - expected).abs() < 0.025, "{share}, not {expected}");
    };
    let open = found(true, 0);
    near(share(&open, &FISH), 0.85);
    near(share(&open, &[COD]), 0.51);
    near(share(&open, &TREASURE), 0.05 * 5.0 / 6.0);
    near(share(&open, &[LILY_PAD]), 0.017);
    let narrow = found(false, 0);
    near(share(&narrow, &FISH), 85.0 / 95.0);
    assert_eq!(share(&narrow, &TREASURE), 0.0);
    let lucky = found(true, 3);
    near(share(&lucky, &FISH), 82.0 / 97.0);
    near(share(&lucky, &TREASURE), 11.0 / 97.0 * 5.0 / 6.0);
    near(share(&open, &[ENCHANTED_BOOK]), 0.05 / 6.0);
    assert!(site.has_done(HUSBANDRY_FISHY_BUSINESS));
}

#[test]
fn enchanted_rods_find_more_and_sooner() {
    let mut site = pool();
    let all = [(LURE, 3), (LUCK_OF_THE_SEA, 3)];
    site.charm(0, HAND, FISHING_ROD, &all);
    let mut waits = Vec::new();
    let mut treasure = 0;
    for _ in 0..40 {
        site.client.use_item(0.0, AIM);
        wait_until(&mut site, 400, |site| line(site).unwrap().calm > 0);
        waits.push(line(&site).unwrap().calm);
        with(&site, |player| {
            let line = player.line.as_mut().unwrap();
            (line.bites, line.is_open) = (5, true);
        });
        site.client.use_item(0.0, AIM);
        let fish = [COD, SALMON, TROPICAL_FISH, PUFFERFISH];
        treasure += items(&site)
            .iter()
            .filter(|item| !fish.contains(&item.stack.item))
            .count();
        *site.game.borrow_mut().pile = Default::default();
        with(&site, |player| player.body.food = 20);
        site.charm(0, HAND, FISHING_ROD, &all);
    }
    // At most 600 - 300 ticks, and so often none at all that it takes a moment to begin.
    assert!(waits.iter().all(|&ticks| ticks <= 300), "{waits:?}");
    assert!(waits.iter().any(|&ticks| ticks < 100), "{waits:?}");
    // 11 + 4 of 97.
    assert!((1..=15).contains(&treasure), "{treasure}");
}

#[test]
fn treasure_needs_open_water() {
    let is_open = |change: Option<(i32, i32, i32)>| {
        let mut site = pool();
        if let Some((dx, dy, dz)) = change {
            put(&site.game, site.beside(dx, dy, dz), block::STONE);
        }
        site.client.use_item(0.0, AIM);
        site.client.wait(1);
        let bites = |site: &Site| line(site).unwrap().bites > 0;
        wait_until(&mut site, 1500, bites);
        let at = bobber(&site).unwrap().spot.cell;
        let away = at.z - site.floor.2;
        assert!((8..=12).contains(&away), "it is in the middle: {away}");
        line(&site).unwrap().is_open
    };
    assert!(is_open(None));
    assert!(!is_open(Some((1, 1, 10))));
    assert!(!is_open(Some((-1, -1, 10))));
    assert!(is_open(Some((-4, 1, 6))), "too far away to matter");
}

#[test]
fn rods_pull_animals_and_items() {
    let mut site = pool();
    site.game.borrow_mut().mobs.limit = mc_core::mobs::MAX_ANIMALS;
    site.give(HAND, Species::Pig.egg(), 1);
    let at = site.beside(0, 0, 3);
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.give(HAND, FISHING_ROD, 1);
    let pig = |site: &Site| {
        let game = site.game.borrow();
        let mobs = game.mobs.list().iter().flatten();
        let mut mobs = mobs.filter(|mob| mob.motion.spot.cell.y > 150);
        *mobs.next().unwrap()
    };
    let start = pig(&site);
    // Straight at it.
    let way = with(&site, |p| {
        mc_core::walking::Spot::new(p.at).to(&start.motion.spot)
    });
    let yaw = (-way[0]).atan2(way[2]).to_degrees();
    let pitch = 1.2f32.atan2(way[2].hypot(way[0])).to_degrees();
    site.client.use_item(yaw, pitch);
    let (_, packets) = wait_until(
        &mut site,
        40,
        |site| matches!(bobber(site), Some(Shot { kind: Kind::Bobber { holds, .. }, .. }) if holds == start.id),
    );
    let shot = bobber(&site).unwrap();
    let mut packets = packets;
    packets.extend(site.client.wait(1));
    let told = told(&packets, shot.id);
    assert_eq!(told.last(), Some(&(i32::from(start.id) + 1, false)));
    let health = pig(&site).health;
    assert_eq!(health, start.health, "it doesn't hurt");
    site.client.use_item(yaw, pitch);
    let packets = site.client.read();
    let events = packets.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
    let pulls = events.filter(|p| p.1[3] == shot.id as u8 && p.1[4] == 31);
    assert_eq!(pulls.count(), 1);
    assert!(pig(&site).motion.speed[2] < -0.1, "{:?}", pig(&site).motion);
    assert_eq!(site.slot(HAND).damage, 5);
    assert!(bobber(&site).is_none());

    // An item on the ground.
    let mut site = pool();
    let at = site.beside(0, 0, 3);
    let [x, y, z] = above(at);
    let stone = Loose::new(9999, Stack::new(STONE.into(), 1), [x, y, z], [0.0; 3], 0);
    site.game.borrow_mut().pile.add(stone);
    site.client.wait(5);
    site.client.use_item(0.0, 27.0);
    wait_until(
        &mut site,
        40,
        |site| matches!(bobber(site), Some(Shot { kind: Kind::Bobber { holds, .. }, .. }) if holds == 9999),
    );
    site.client.use_item(0.0, 27.0);
    assert_eq!(site.slot(HAND).damage, 3);
    site.client.wait(20);
    let moved = f64::from(at.2) + 0.5 - items(&site)[0].spot.exact()[2];
    assert!((0.5..1.0).contains(&moved), "it slides closer: {moved}");
}

#[test]
fn lines_get_lost() {
    // On the ground, it lies there for a minute.
    let mut site = pool();
    site.client.use_item(0.0, 60.0);
    site.client.wait(20);
    assert!(bobber(&site).unwrap().stuck);
    site.client.use_item(0.0, 60.0);
    assert_eq!(site.slot(HAND).damage, 2);
    site.client.use_item(0.0, 60.0);
    site.client.wait(1000);
    assert!(bobber(&site).is_some());
    site.client.wait(300);
    assert!(bobber(&site).is_none() && line(&site).is_none());

    // Without a rod in one of the hands.
    site.client.use_item(0.0, AIM);
    site.client.wait(5);
    let rod = site.slot(HAND);
    site.give(HAND, 0, 0);
    with(&site, |p| p.inventory.put(45, rod));
    site.client.wait(5);
    assert!(bobber(&site).is_some(), "the other hand holds it");
    site.give(45, 0, 0);
    let packets = site.client.wait(2);
    assert!(bobber(&site).is_none() && line(&site).is_none());
    assert_eq!(count(&packets, clientbound::REMOVE_ENTITIES), 1);

    // Too far away.
    site.give(HAND, FISHING_ROD, 1);
    site.client.use_item(0.0, AIM);
    site.client.wait(30);
    assert!(bobber(&site).is_some());
    let [x, y, z] = above(site.floor);
    for i in 1..=30 {
        site.client.stand([x, y, z - f64::from(i)], 0.0, 0.0);
        site.client.wait(1);
    }
    assert!(bobber(&site).is_none() && line(&site).is_none());

    // The player leaves.
    let mut site = pool();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(3, 0, 0)), 0.0, 0.0);
    other.wait(20);
    site.client.use_item(0.0, AIM);
    let new = other.wait(5);
    let own = with(&site, |p| p.id);
    let bobbers = new.iter().filter(|p| {
        p.0 == clientbound::ADD_ENTITY && p.1.ends_with(&[own as u8]) && p.1[1..].len() > 40
    });
    assert_eq!(bobbers.count(), 1, "others see it too");
    site.game.borrow_mut().leave(0);
    other.wait(3);
    let game = site.game.borrow();
    assert!(game.shots.list().iter().flatten().next().is_none());
}

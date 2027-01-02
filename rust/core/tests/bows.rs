//! Shooting with bows, and throwing snowballs, eggs and ender pearls.

mod common;

use std::collections::BTreeSet;

use common::{
    client::{Packet, SharedGame, TestClient},
    site::{At, Site, above, find, put},
};
use mc_core::{
    bytes::{Put, Reader},
    game::Player,
    generated::feats::ADVENTURE_SHOOT_ARROW,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::{Climate, Species},
    inventory::Stack,
    mobs::{MAX_ANIMALS, Mob},
    shots::{Kind, Shot},
};

const UP: i32 = 1;
const HAND: usize = 36;
const RELEASE: i32 = 6;

fn with<T>(game: &SharedGame, slot: usize, act: impl FnOnce(&mut Player) -> T) -> T {
    act(game.borrow_mut().players[slot].as_mut().unwrap())
}

fn shots(site: &Site) -> Vec<Shot> {
    let game = site.game.borrow();
    game.shots.list().iter().flatten().copied().collect()
}

fn mobs(site: &Site) -> Vec<Mob> {
    let game = site.game.borrow();
    let mobs = game.mobs.list().iter().flatten();
    // Others live on the ground below.
    let mobs = mobs.filter(|mob| mob.motion.spot.cell.y > 150);
    mobs.copied().collect()
}

/// Lets a grown animal come out of a spawn egg.
fn summon(site: &mut Site, species: Species, at: At) -> Mob {
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let before: Vec<u16> = mobs(site).iter().map(|mob| mob.id).collect();
    let held = site.slot(HAND);
    site.give(HAND, species.egg(), 1);
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    with(&site.game, 0, |p| p.inventory.put(HAND, held));
    let mut new = mobs(site).into_iter().filter(|m| !before.contains(&m.id));
    new.next().unwrap()
}

/// A wall of stone in the south of the platform.
fn wall(site: &Site) {
    for dx in -4..=4 {
        for dy in 1..=5 {
            put(&site.game, site.beside(dx, dy, 4), block::STONE);
        }
    }
}

/// Draws the bow in the hand for some ticks, then lets go. Returns what the client received after.
fn shoot(client: &mut TestClient, yaw: f32, pitch: f32, ticks: u32) -> Vec<Packet> {
    client.use_item(yaw, pitch);
    client.wait(ticks);
    client.act(RELEASE, (0, 0, 0));
    client.read()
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

/// The kinds of entities that appeared.
fn appeared(packets: &[Packet]) -> Vec<i32> {
    let new = packets.iter().filter(|p| p.0 == clientbound::ADD_ENTITY);
    let kind = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        p.varint().unwrap();
        p.uuid().unwrap();
        p.varint().unwrap()
    };
    new.map(kind).collect()
}

fn speed(shot: &Shot) -> f32 {
    shot.speed.iter().map(|c| c * c).sum::<f32>().sqrt()
}

#[test]
fn a_bow_needs_arrows_and_time() {
    let mut site = Site::new();
    wall(&site);
    site.give(HAND, BOW, 1);
    shoot(&mut site.client, 0.0, 0.0, 20);
    assert!(shots(&site).is_empty(), "there is no arrow");
    assert_eq!(with(&site.game, 0, |p| p.use_flags()), 0);

    site.give(20, ARROW, 3);
    site.client.use_item(0.0, 0.0);
    assert_eq!(with(&site.game, 0, |p| p.use_flags()), 1, "others see it");
    site.client.wait(2);
    site.client.act(RELEASE, (0, 0, 0));
    assert!(shots(&site).is_empty(), "too short");
    assert_eq!(site.count(ARROW), 3);

    let packets = shoot(&mut site.client, 0.0, 0.0, 10);
    let shot = shots(&site)[0];
    assert!((speed(&shot) - 1.25).abs() < 0.1, "{}", speed(&shot));
    assert!(!shot.critical);
    assert_eq!((site.count(ARROW), site.slot(HAND).damage), (2, 1));
    assert_eq!(appeared(&packets), [ENTITY_ARROW]);
    assert!(sounds(&packets).contains(&SOUND_ARROW_SHOOT));

    let packets = shoot(&mut site.client, 0.0, 0.0, 30);
    let shot = shots(&site).into_iter().find(|shot| !shot.stuck).unwrap();
    assert!((speed(&shot) - 3.0).abs() < 0.2, "{}", speed(&shot));
    assert!(shot.critical);
    let has_stars = |p: &&Packet| p.1.ends_with(&[8, 0, 1, 10, 8, 0, 0xFF]);
    assert_eq!(packets.iter().filter(has_stars).count(), 1);

    // Changing to something else doesn't shoot.
    site.client.use_item(0.0, 0.0);
    site.client.wait(20);
    site.client
        .write(serverbound::SET_CARRIED_ITEM, |p| p.put(&[0, 3]));
    site.client.act(RELEASE, (0, 0, 0));
    site.client.read();
    assert_eq!(site.count(ARROW), 1);

    // The other hand goes first, then the hotbar.
    site.client
        .write(serverbound::SET_CARRIED_ITEM, |p| p.put(&[0, 0]));
    site.give(40, ARROW, 5);
    site.give(45, ARROW, 7);
    shoot(&mut site.client, 0.0, 0.0, 20);
    assert_eq!(site.slot(45).count, 6);
    site.give(45, 0, 0);
    shoot(&mut site.client, 0.0, 0.0, 20);
    assert_eq!((site.slot(40).count, site.slot(20).count), (4, 1));
    let used = Stack {
        damage: 383,
        ..Stack::new(BOW.into(), 1)
    };
    with(&site.game, 0, |p| p.inventory.put(HAND, used));
    shoot(&mut site.client, 0.0, 0.0, 20);
    assert!(site.slot(HAND).is_empty(), "it broke");
}

#[test]
fn arrows_can_be_picked_up() {
    let mut site = Site::new();
    wall(&site);
    site.give(HAND, BOW, 1);
    site.give(20, ARROW, 1);
    shoot(&mut site.client, 0.0, 20.0, 20);
    site.client.wait(20);
    assert!(shots(&site)[0].stuck);
    assert_eq!(site.count(ARROW), 0);
    site.client.stand(above(site.beside(0, 0, 3)), 0.0, 0.0);
    let packets = site.client.wait(2);
    assert_eq!(site.count(ARROW), 1);
    assert!(shots(&site).is_empty());
    assert_eq!(count(&packets, clientbound::TAKE_ITEM_ENTITY), 1);

    // Those of players in creative mode are only for players in creative mode.
    site.give(20, 0, 0);
    for slot in 36..45 {
        site.give(slot, 0, 0);
    }
    site.give(HAND, BOW, 1);
    site.client.command("gamemode creative");
    site.client.stand(above(site.floor), 0.0, 20.0);
    shoot(&mut site.client, 0.0, 20.0, 20);
    assert_eq!(site.slot(HAND).damage, 0);
    site.client.command("gamemode survival");
    site.client.wait(20);
    site.client.stand(above(site.beside(0, 0, 3)), 0.0, 0.0);
    site.client.wait(10);
    assert_eq!(shots(&site).len(), 1);
    site.client.command("gamemode creative");
    site.client.wait(2);
    assert!(shots(&site).is_empty());
    assert_eq!(site.count(ARROW), 0);
}

#[test]
fn arrows_hurt() {
    let mut site = Site::new();
    wall(&site);
    site.give(HAND, BOW, 1);
    site.give(20, ARROW, 64);
    let at = site.beside(0, 0, 3);
    let cow = summon(&mut site, Species::Cow, at);
    let packets = shoot(&mut site.client, 0.0, 15.0, 8);
    let later = site.client.wait(10);
    let health = mobs(&site)
        .iter()
        .find(|mob| mob.id == cow.id)
        .map(|m| m.health);
    assert_eq!(health, Some(8.0), "a weak arrow");
    assert!(site.has_done(ADVENTURE_SHOOT_ARROW));
    let hits = [&packets[..], &later[..]].concat();
    let harm = find(&hits, clientbound::DAMAGE_EVENT).unwrap();
    let mut harm = harm;
    let own = with(&site.game, 0, |p| p.id);
    assert_eq!(harm.varint(), Some(cow.id.into()));
    assert_eq!(harm.varint(), Some(DAMAGE_ARROW));
    assert_eq!(harm.varint(), Some(own + 1));
    let place = |site: &Site| {
        let mobs = mobs(site);
        let cow = mobs.iter().find(|mob| mob.id == cow.id).unwrap();
        cow.motion.spot.exact()
    };
    assert!(place(&site)[2] > f64::from(site.floor.2) + 3.5, "it moved");

    // Players hurt each other too.
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.command("gamemode survival");
    let at = site.beside(-3, 0, 2);
    other.stand(above(at), 180.0, 0.0);
    site.client.stand(above(site.beside(-3, 0, -3)), 0.0, 0.0);
    with(&site.game, 1, |p| p.loading = None);
    site.client.wait(20);
    let packets = shoot(&mut site.client, 0.0, 3.0, 20);
    let packets = [packets, site.client.wait(5)].concat();
    let health = with(&site.game, 1, |p| p.body.health);
    assert!((10.0..=14.0).contains(&health), "{health}");
    let mut events = packets.iter().filter(|p| p.0 == clientbound::GAME_EVENT);
    assert!(events.any(|p| p.1[0] == 6), "the shooter hears it");
    with(&site.game, 1, |p| {
        p.body.health = 1.0;
        p.body.guard = 0;
    });
    let packets = shoot(&mut site.client, 0.0, 3.0, 20);
    let packets = [packets, site.client.wait(5)].concat();
    let chat = packets.iter().filter(|p| p.0 == clientbound::SYSTEM_CHAT);
    let told = chat.map(|p| String::from_utf8_lossy(&p.1).into_owned());
    let told: Vec<_> = told.collect();
    let is_story = |text: &String| {
        text.contains("death.attack.arrow")
            && text.contains("Tester_1")
            && text.contains("Tester_2")
    };
    assert!(told.iter().any(is_story), "{told:?}");
}

#[test]
fn what_goes_up_comes_down() {
    let mut site = Site::new();
    site.give(HAND, BOW, 1);
    site.give(20, ARROW, 64);
    let mut hits = 0;
    for _ in 0..12 {
        with(&site.game, 0, |p| p.body.health = 20.0);
        shoot(&mut site.client, 0.0, -90.0, 6);
        site.client.wait(4);
        assert_eq!(site.health().0, 20.0, "not on the way up");
        site.client.wait(80);
        hits += u32::from(site.health().0 < 20.0);
    }
    assert!(hits >= 4, "only {hits} came back");
}

#[test]
fn snowballs_push() {
    let mut site = Site::new();
    wall(&site);
    let at = site.beside(0, 0, 2);
    let cow = summon(&mut site, Species::Cow, at);
    site.client.wait(4);
    let before = cow.motion.spot.exact();
    site.give(HAND, SNOWBALL, 5);
    site.client.use_item(0.0, 15.0);
    let packets = site.client.wait(4);
    assert_eq!(site.count(SNOWBALL), 4);
    assert_eq!(appeared(&packets), [ENTITY_SNOWBALL]);
    assert!(sounds(&packets).contains(&SOUND_SNOWBALL_THROW));
    assert_eq!(count(&packets, clientbound::DAMAGE_EVENT), 1);
    assert_eq!(count(&packets, clientbound::ENTITY_EVENT), 1);
    let now = mobs(&site)
        .into_iter()
        .find(|mob| mob.id == cow.id)
        .unwrap();
    assert_eq!(now.health, cow.health);
    assert!(now.motion.spot.exact()[2] > before[2] + 0.1);
    assert!(shots(&site).is_empty());

    // It breaks at the wall.
    site.client.use_item(0.0, -30.0);
    let packets = site.client.wait(8);
    assert_eq!(count(&packets, clientbound::ENTITY_EVENT), 1);
    assert_eq!(count(&packets, clientbound::REMOVE_ENTITIES), 1);
    assert!(shots(&site).is_empty());
}

#[test]
fn chicks_come_out_of_eggs() {
    let mut site = Site::new();
    wall(&site);
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let mut known = BTreeSet::new();
    for (egg, climate) in [
        (EGG, Climate::Temperate),
        (BROWN_EGG, Climate::Warm),
        (BLUE_EGG, Climate::Cold),
    ] {
        // Some of them even have four chicks.
        let mut full = 0;
        let mut thrown = 0;
        while full < 3 {
            thrown += 1;
            assert!(thrown < 120, "only {full} eggs with chicks");
            let before = known.len();
            site.give(HAND, egg, 16);
            site.client.use_item(0.0, 0.0);
            let packets = site.client.wait(4);
            assert_eq!(site.slot(HAND).count, 15);
            if thrown == 1 {
                let is_item = |p: &&Packet| {
                    let mut contents = Reader(&p.1);
                    contents.varint();
                    p.0 == clientbound::SET_ENTITY_DATA && contents.0.starts_with(&[8, 7])
                };
                let shown = packets.iter().filter(is_item).count();
                assert_eq!(shown, usize::from(egg != EGG), "what it looks like");
                assert!(appeared(&packets).contains(&ENTITY_EGG));
            }
            for mob in mobs(&site) {
                if !known.insert(mob.id) {
                    continue;
                }
                assert_eq!(mob.species, Species::Chicken);
                assert!(mob.is_young());
                assert_eq!(mob.coat.climate, climate);
            }
            full += usize::from(known.len() > before);
        }
        assert!(thrown > 3, "{thrown}");
    }
}

#[test]
fn ender_pearls_take_players_along() {
    let mut site = Site::new();
    wall(&site);
    site.give(HAND, ENDER_PEARL, 16);
    let from = with(&site.game, 0, |p| p.at);
    site.client.use_item(0.0, 0.0);
    // The next one has to wait for a second.
    site.client.wait(1);
    site.client.use_item(0.0, 0.0);
    assert_eq!(site.count(ENDER_PEARL), 15);
    let packets = site.client.wait(6);
    let at = with(&site.game, 0, |p| p.at);
    assert!(at[2] > from[2] + 1.5 && at[2] < from[2] + 3.5, "{at:?}");
    assert_eq!(site.health().0, 15.0);
    assert!(sounds(&packets).contains(&SOUND_PLAYER_TELEPORT));
    let mut moved = find(&packets, clientbound::PLAYER_POSITION).unwrap();
    let number = moved.varint().unwrap();
    assert_eq!(moved.f64(), Some(at[0]));
    moved.take(16 + 24 + 8).unwrap();
    assert_eq!(moved.i32(), Some(0x18), "the player goes on looking there");
    site.client
        .write(serverbound::ACCEPT_TELEPORTATION, |p| p.varint(number));
    site.client.stand(above(site.floor), 0.0, 0.0);
    assert_eq!(with(&site.game, 0, |p| p.at), from);
    site.client.wait(20);
    site.client.use_item(0.0, 0.0);
    assert_eq!(site.count(ENDER_PEARL), 14);
    let packets = site.client.read();
    assert_eq!(count(&packets, clientbound::COOLDOWN), 1);

    // It is lost when the player dies meanwhile.
    site.client.command("kill");
    let at = with(&site.game, 0, |p| p.at);
    site.client.wait(10);
    assert_eq!(with(&site.game, 0, |p| p.at), at);
    assert!(shots(&site).iter().all(|shot| shot.kind != Kind::Pearl));
}

#[test]
fn whoever_runs_shoots_further() {
    let mut site = Site::new();
    site.give(HAND, SNOWBALL, 16);
    let mut throw = |step: f64| {
        let [x, y, z] = above(site.floor);
        site.client.stand([x, y, z], 0.0, 0.0);
        site.client.stand([x, y, z + step], 0.0, 0.0);
        site.client.use_item(0.0, 0.0);
        let shot = shots(&site)[0];
        let gone = (0..30).any(|_| {
            site.client.wait(10);
            shots(&site).is_empty()
        });
        assert!(gone, "it never lands");
        speed(&shot)
    };
    let (stands, runs) = (throw(0.0), throw(0.28));
    assert!((stands - 1.5).abs() < 0.1, "{stands}");
    assert!((runs - 1.78).abs() < 0.1, "{runs}");
}

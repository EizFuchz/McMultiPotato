//! Boats and rafts.

mod common;

use common::{
    client::{Packet, Ram, TestClient, start},
    site::{Site, above, look, put},
};
use mc_core::{
    boats::{Boat, MAX_BOATS},
    bytes::{Put, Reader},
    edits::Flash,
    game::Player,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    loose::Loose,
};

const HAND: usize = 36;
const UP: i32 = 1;
/// Looks at the water from the edge of the pool.
const DOWN: f32 = 26.3;
/// Where the surface of the water is, above the block it is in.
const SURFACE: f64 = 8.0 / 9.0;
/// How deep a boat lies in the water.
const DRAUGHT: f64 = 0.65 * 0.5625;

/// A platform with a pool in the south, 9 blocks wide and 2 deep, and someone beside it.
fn pool(flash: &Ram, item: u16) -> Site {
    let mut site = Site::on(flash);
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
    let edge = site.beside(0, 0, 4);
    site.client.stand(above(edge), 0.0, 0.0);
    site.give(HAND, item, 1);
    site.client.read();
    site
}

fn with<T>(site: &Site, slot: usize, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[slot].as_mut().unwrap())
}

fn place(site: &Site, slot: usize) -> [f64; 3] {
    with(site, slot, |player| player.at)
}

fn boats(site: &Site) -> Vec<Boat> {
    let game = site.game.borrow();
    game.boats.list().iter().flatten().copied().collect()
}

/// The only boat.
fn boat(site: &Site) -> Boat {
    let boats = boats(site);
    assert_eq!(boats.len(), 1);
    boats[0]
}

fn items(site: &Site) -> Vec<Loose> {
    let game = site.game.borrow();
    game.pile.items().iter().flatten().copied().collect()
}

fn get_in(client: &mut TestClient, boat: &Boat) {
    client.write(serverbound::INTERACT, |p| {
        p.varint(boat.id.into());
        p.varint(0); // main hand
        p.u8(0); // the middle
        p.bool(false);
    });
}

fn hit(client: &mut TestClient, boat: &Boat) {
    client.write(serverbound::ATTACK, |p| p.varint(boat.id.into()));
    client.write(serverbound::PUNCH, |_| {});
}

fn sneak(client: &mut TestClient, on: bool) {
    client.write(serverbound::PLAYER_INPUT, |p| {
        p.u8(if on { 0x20 } else { 0 })
    });
}

fn steer(client: &mut TestClient, at: [f64; 3], yaw: f32) {
    client.write(serverbound::MOVE_PLAYER_ROT, |p| {
        p.f32(yaw);
        p.f32(0.0);
        p.u8(0);
    });
    client.write(serverbound::MOVE_VEHICLE, |p| {
        at.iter().for_each(|&c| p.f64(c));
        p.f32(yaw);
        p.f32(0.0);
        p.bool(false);
    });
}

fn confirm(client: &mut TestClient, packets: &[Packet]) {
    let position = packets.iter().find(|p| p.0 == clientbound::PLAYER_POSITION);
    let number = Reader(&position.expect("the player was moved").1)
        .varint()
        .unwrap();
    client.write(serverbound::ACCEPT_TELEPORTATION, |p| p.varint(number));
}

/// Everything a client learned about who sits in a boat.
fn crews(packets: &[Packet], boat: &Boat) -> Vec<Vec<i32>> {
    let read = |(id, contents): &Packet| {
        let mut p = Reader(contents);
        let is_it = *id == clientbound::SET_PASSENGERS && p.varint()? == boat.id.into();
        is_it.then(|| {
            let count = p.varint().unwrap();
            let crew = (0..count).map(|_| p.varint().unwrap()).collect();
            assert!(p.0.is_empty());
            crew
        })
    };
    packets.iter().filter_map(read).collect()
}

/// The places of an entity that a client was told in full.
fn places(packets: &[Packet], id: i32) -> Vec<[f64; 3]> {
    let read = |(kind, contents): &Packet| {
        let mut p = Reader(contents);
        let is_it = *kind == clientbound::ENTITY_POSITION_SYNC && p.varint()? == id;
        is_it.then(|| {
            assert_eq!(p.varint(), Some(0));
            [p.f64().unwrap(), p.f64().unwrap(), p.f64().unwrap()]
        })
    };
    packets.iter().filter_map(read).collect()
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.03)
}

#[track_caller]
fn assert_near(a: [f64; 3], b: [f64; 3]) {
    assert!(near(a, b), "{a:?} instead of {b:?}");
}

fn snapshot(flash: &Ram) -> Vec<u32> {
    let mut words = vec![0; 64 * 1024];
    flash.clone().read(0, &mut words).unwrap();
    words
}

fn tidy(site: &Site, rounds: usize) {
    (0..rounds).for_each(|_| site.game.borrow_mut().tidy_up().unwrap());
}

#[test]
fn boats_float() {
    let kinds = [
        (OAK_BOAT, ENTITY_OAK_BOAT),
        (POPLAR_BOAT, ENTITY_POPLAR_BOAT),
        (BAMBOO_RAFT, ENTITY_BAMBOO_RAFT),
    ];
    for (item, entity) in kinds {
        let mut site = pool(&Ram::new(), item);
        site.client.use_item(0.0, DOWN);
        let new = site.client.read();
        let boat = boat(&site);
        assert!(site.slot(HAND).is_empty());
        let (x, y, z) = site.floor;
        let aim = [
            f64::from(x) + 0.5,
            f64::from(y) + SURFACE,
            f64::from(z) + 8.0,
        ];
        assert_near(boat.spot.exact(), aim);
        let added = new.iter().find(|p| p.0 == clientbound::ADD_ENTITY).unwrap();
        let mut p = Reader(&added.1);
        assert_eq!(p.varint(), Some(boat.id.into()));
        p.uuid().unwrap();
        assert_eq!(p.varint(), Some(entity));
        assert_near([p.f64().unwrap(), p.f64().unwrap(), p.f64().unwrap()], aim);

        let packets = site.client.wait(100);
        let rest = [aim[0], aim[1] - DRAUGHT, aim[2]];
        assert_near(self::boat(&site).spot.exact(), rest);
        let told = places(&packets, boat.id.into());
        assert!((5..30).contains(&told.len()), "{}", told.len());
        assert_near(*told.last().unwrap(), rest);
        let quiet = site.client.wait(100);
        assert!(places(&quiet, boat.id.into()).is_empty(), "it rests");
    }
}

#[test]
fn boats_need_space() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    let floor = site.floor;
    // Up, at the side of a wall, and where a boat is already.
    site.client.use_item(0.0, -20.0);
    for dx in -2..=2 {
        put(&site.game, site.beside(dx, 1, 6), block::STONE);
        put(&site.game, site.beside(dx, 2, 6), block::STONE);
    }
    site.client.use_item(0.0, 10.0);
    site.client.read();
    assert!(boats(&site).is_empty());
    assert_eq!(site.count(OAK_BOAT), 1);
    // On the ground, but not too close to the wall.
    site.client.use_item(0.0, 60.0);
    assert!(boats(&site).is_empty());
    site.client.use_item(180.0, 45.0);
    let ground = boat(&site).spot.exact()[1];
    assert_eq!(ground, f64::from(floor.1) + 1.0);
    site.give(HAND, OAK_BOAT, 2);
    site.client.use_item(180.0, 45.0);
    assert_eq!(boats(&site).len(), 1, "another one is there");

    // No blocks where a boat is.
    let (x, _, z) = {
        let cell = boat(&site).spot.cell;
        (cell.x, cell.y, cell.z)
    };
    site.give(HAND, STONE, 2);
    site.client.click((x, floor.1, z), UP, [0.5, 1.0, 0.5]);
    assert_eq!(look(&site.game, (x, floor.1 + 1, z)), block::AIR);
    assert_eq!(site.count(STONE), 2);
}

#[test]
fn players_ride() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.command("gamemode survival");
    let edge = site.beside(2, 0, 4);
    other.stand(above(edge), 0.0, 0.0);
    site.client.use_item(0.0, DOWN);
    site.client.wait(60);
    other.now = site.client.now;
    other.read();
    let boat = boat(&site);
    let ids = [0, 1].map(|slot| with(&site, slot, |player| player.id));
    let rest = boat.spot.exact();

    get_in(&mut site.client, &boat);
    let packets = site.client.wait(1);
    assert_eq!(crews(&packets, &boat), [[ids[0]]]);
    assert!(packets.iter().all(|p| p.0 != clientbound::PLAYER_POSITION));
    assert_near(place(&site, 0), [rest[0], rest[1] - 0.4125, rest[2]]);
    other.now += 50;
    assert_eq!(crews(&other.read(), &boat), [[ids[0]]]);

    // Only the first one steers.
    get_in(&mut other, &boat);
    let seats = [0.2, -0.6].map(|ahead| [rest[0], rest[1] - 0.4125, rest[2] + ahead]);
    assert_near(place(&site, 0), seats[0]);
    assert_near(place(&site, 1), seats[1]);
    other.now += 50;
    assert_eq!(crews(&other.read(), &boat), [ids]);
    assert_eq!(crews(&site.client.wait(1), &boat), [ids]);
    steer(&mut other, [rest[0] + 3.0, rest[1], rest[2]], 90.0);
    assert_near(self::boat(&site).spot.exact(), rest);
    let mut told = Vec::new();
    for step in 1..=20 {
        let to = [rest[0] + f64::from(step) * 0.1, rest[1], rest[2]];
        steer(&mut site.client, to, -90.0);
        let own = site.client.wait(1);
        assert!(places(&own, boat.id.into()).is_empty(), "they know");
        other.now += 50;
        let packets = other.read();
        assert!(places(&packets, ids[0]).is_empty(), "they move with it");
        told.extend(places(&packets, boat.id.into()));
    }
    let end = [rest[0] + 2.0, rest[1], rest[2]];
    assert_near(self::boat(&site).spot.exact(), end);
    assert!((6..=7).contains(&told.len()), "{}", told.len());
    assert!(told.last().unwrap()[0] > rest[0] + 1.7);
    assert_near(place(&site, 0), [end[0] + 0.2, end[1] - 0.4125, end[2]]);
    assert_near(place(&site, 1), [end[0] - 0.6, end[1] - 0.4125, end[2]]);

    // The paddles move, and everyone hears them.
    site.client
        .write(serverbound::PADDLE_BOAT, |p| p.put(&[1, 0]));
    site.client.wait(20);
    other.now += 1000;
    let packets = other.read();
    let data = |p: &&Packet| p.0 == clientbound::SET_ENTITY_DATA && p.1.len() == 8;
    let paddles = packets.iter().find(data).expect("paddles");
    assert!(paddles.1.ends_with(&[11, 8, 1, 12, 8, 0, 0xFF]));
    let is_sound = |p: &&Packet| p.0 == clientbound::SOUND;
    assert_eq!(packets.iter().filter(is_sound).count(), 1);

    // The first one gets out, and stands on the boat because there is only water around.
    sneak(&mut site.client, true);
    let packets = site.client.wait(1);
    let order: Vec<_> = (packets.iter().map(|p| p.0))
        .filter(|id| [clientbound::SET_PASSENGERS, clientbound::PLAYER_POSITION].contains(id))
        .collect();
    assert_eq!(
        order,
        [clientbound::SET_PASSENGERS, clientbound::PLAYER_POSITION]
    );
    assert_eq!(crews(&packets, &boat), [[ids[1]]]);
    assert_near(place(&site, 0), [end[0], end[1] + 0.5625, end[2]]);
    assert!(with(&site, 0, |player| player.seat.is_none() && !player.sneaking));
    confirm(&mut site.client, &packets);
    assert_near(place(&site, 1), [end[0], end[1] - 0.4125, end[2]]);

    // Now the other one steers, to the shore.
    let shore = [rest[0], rest[1], rest[2] - 1.2];
    steer(&mut other, shore, 180.0);
    assert_near(self::boat(&site).spot.exact(), shore);
    sneak(&mut other, true);
    let edge = [shore[0], f64::from(site.floor.1) + 1.0, shore[2] - 1.2723];
    assert_near(place(&site, 1), edge);
}

#[test]
fn boats_break() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    site.client.use_item(0.0, DOWN);
    site.client.wait(60);
    let first = boat(&site);
    let mut packets = Vec::new();
    let mut blows = 0;
    while !boats(&site).is_empty() {
        hit(&mut site.client, &first);
        packets.extend(site.client.wait(5));
        blows += 1;
    }
    assert_eq!(blows, 8, "with bare hands, as fast as it makes sense");
    assert_eq!(items(&site).len(), 1);
    assert_eq!(items(&site)[0].stack.item, OAK_BOAT);
    let shakes = |p: &&Packet| p.0 == clientbound::SET_ENTITY_DATA && p.1[1..3] == [8, 1];
    assert_eq!(packets.iter().filter(shakes).count(), 7);
    let gone = [1, first.id as u8];
    let is_gone = |p: &Packet| p.0 == clientbound::REMOVE_ENTITIES && p.1 == gone;
    assert!(packets.iter().any(is_gone));
}

#[test]
fn boats_stay_where_they_are() {
    let flash = Ram::new();
    let mut site = pool(&flash, SPRUCE_BOAT);
    site.client.use_item(0.0, DOWN);
    site.client.wait(60);
    tidy(&site, 3);
    let old = boat(&site);
    tidy(&site, 200);
    let stored = snapshot(&flash);
    tidy(&site, 200);
    assert!(snapshot(&flash) == stored, "nothing new to store");

    let mut site = Site::on(&flash);
    let new = boat(&site);
    assert_near(new.spot.exact(), old.spot.exact());
    assert_eq!((new.item(), new.yaw), (SPRUCE_BOAT, old.yaw));
    site.client.wait(100);
    assert_near(boat(&site).spot.exact(), old.spot.exact());
}

#[test]
fn everyone_gets_out_first() {
    let flash = Ram::new();
    let mut site = pool(&flash, OAK_BOAT);
    site.client.use_item(0.0, DOWN);
    site.client.wait(60);
    let boat = boat(&site);
    let rest = boat.spot.exact();
    let rides = |site: &Site| with(site, 0, |player| player.seat.is_some());

    get_in(&mut site.client, &boat);
    assert!(rides(&site));
    site.client.wait(1);
    let away = [rest[0] + 3.0, rest[1] + 5.0, rest[2]];
    let [x, y, z] = away;
    site.client.command(&format!("tp {x} {y} {z}"));
    assert!(!rides(&site));
    assert_near(place(&site, 0), away);
    let packets = site.client.wait(1);
    assert_eq!(crews(&packets, &boat).last(), Some(&vec![]));
    confirm(&mut site.client, &packets);
    let edge = above(site.beside(0, 0, 4));
    site.client.stand(edge, 0.0, 0.0);

    // Whoever leaves the server stands on it when they come back.
    get_in(&mut site.client, &boat);
    assert!(rides(&site));
    site.game.borrow_mut().leave(0);
    assert_eq!(boats(&site).len(), 1);
    site.client = TestClient::enter(&site.game, "Tester_1");
    assert_near(place(&site, 0), [rest[0], rest[1] + 0.5625, rest[2]]);

    // If the power goes out, they are in the boat, and not below it.
    site.client.stand(edge, 0.0, 0.0);
    get_in(&mut site.client, &boat);
    assert!(rides(&site));
    tidy(&site, 80);
    let game = start(&flash);
    let _client = TestClient::enter(&game, "Tester_1");
    let at = game.borrow().players[0].as_ref().unwrap().at;
    assert_near(at, rest);
}

#[test]
fn the_dead_do_not_ride() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    site.client.use_item(0.0, DOWN);
    site.client.wait(60);
    let boat = boat(&site);
    get_in(&mut site.client, &boat);
    site.client.wait(1);
    site.game.borrow_mut().give_up(0);
    let packets = site.client.wait(1);
    assert_eq!(crews(&packets, &boat), [vec![]]);
    const RESPAWN: i32 = 0;
    (site.client).write(serverbound::CLIENT_COMMAND, |p| p.varint(RESPAWN));
    assert!(with(&site, 0, |player| player.seat.is_none()));
}

#[test]
fn creative_players_remove_boats() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    site.client.command("gamemode creative");
    site.client.use_item(0.0, DOWN);
    assert_eq!(site.count(OAK_BOAT), 1);
    site.client.wait(60);
    let boat = boat(&site);
    hit(&mut site.client, &boat);
    assert!(boats(&site).is_empty());
    assert!(items(&site).is_empty());
}

#[test]
fn there_are_not_too_many_boats() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    site.client.command("gamemode creative");
    let (x, y, z) = site.floor;
    for i in 0..=MAX_BOATS as i32 {
        let (dx, dz) = (i % 3 * 2 - 2, i / 3 * 2 + 7);
        let from = [
            f64::from(x + dx) + 0.5,
            f64::from(y) + 1.0,
            f64::from(z + dz) + 0.5,
        ];
        site.client.stand(from, 0.0, 90.0);
        site.client.use_item(0.0, 90.0);
    }
    assert_eq!(boats(&site).len(), MAX_BOATS);
    let packets = site.client.read();
    let hint = b"There are too many boats already";
    let has_hint = |p: &Packet| p.1.windows(hint.len()).any(|part| part == hint);
    assert!(packets.iter().any(has_hint));
}

#[test]
fn falling_boats_do_not_dive() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    let (x, y, z) = site.floor;
    // It stands on a block high above the water, which goes away.
    let high = (x, y + 20, z + 8);
    put(&site.game, high, block::STONE);
    let from = [f64::from(x) + 0.5, f64::from(y) + 22.0, f64::from(z) + 7.0];
    site.client.command("gamemode creative");
    site.client.stand(from, 0.0, 45.0);
    site.client.use_item(0.0, 65.0);
    site.client.wait(3);
    assert_eq!(boat(&site).spot.exact()[1], f64::from(y) + 21.0);
    site.client.dig(high);
    site.client.wait(150);
    let at = boat(&site).spot.exact();
    assert!(
        (at[1] - f64::from(y) - SURFACE + DRAUGHT).abs() < 0.03,
        "{at:?}"
    );

    // Someone goes under water with it.
    let boat = boat(&site);
    let edge = above(site.beside(0, 0, 4));
    site.client.stand(edge, 0.0, 0.0);
    get_in(&mut site.client, &boat);
    steer(&mut site.client, [at[0], f64::from(y) - 0.9, at[2]], 0.0);
    site.client.wait(50);
    assert!(with(&site, 0, |player| player.seat.is_some()));
    site.client.wait(15);
    assert!(with(&site, 0, |player| player.seat.is_none()));
    site.client.wait(100);
    let bottom = self::boat(&site).spot.exact()[1];
    assert_eq!(bottom, f64::from(y) - 1.0, "it stays at the bottom");
}

#[test]
fn currents_take_boats_along() {
    let mut site = pool(&Ram::new(), OAK_BOAT);
    // The water flows west.
    for dx in -4..=4 {
        for dz in 6..=14 {
            let level = (4 - dx).clamp(0, 7) as u16;
            put(&site.game, site.beside(dx, 0, dz), block::WATER + level);
            put(&site.game, site.beside(dx, -1, dz), block::STONE);
        }
    }
    site.client.use_item(0.0, 32.0);
    let start = boat(&site).spot.exact();
    site.client.wait(200);
    let end = boat(&site).spot.exact();
    let wall = f64::from(site.floor.0) - 4.0;
    assert!(
        (end[0] - wall - 0.6875).abs() < 0.05,
        "{start:?} {end:?} {wall}"
    );
    let quiet = site.client.wait(60);
    assert!(places(&quiet, boat(&site).id.into()).is_empty());
}

#[test]
fn explosions_break_boats() {
    for (dz, survives) in [(9, false), (20, true)] {
        let mut site = pool(&Ram::new(), OAK_BOAT);
        site.client.use_item(0.0, DOWN);
        site.client.wait(60);
        site.client.command("gamemode creative");
        let tnt = site.beside(3, 1, dz);
        put(&site.game, tnt, block::TNT);
        site.client.stand(above(tnt), 0.0, 0.0);
        site.give(HAND, FLINT_AND_STEEL, 1);
        site.client.click(tnt, UP, [0.5, 1.0, 0.5]);
        site.client.wait(100);
        assert_eq!(boats(&site).len(), usize::from(survives), "{dz}");
    }
}

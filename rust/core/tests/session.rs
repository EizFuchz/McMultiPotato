//! Joining, chunks, keep-alives and bad input.

mod common;

use std::{collections::BTreeSet, ops::RangeInclusive};

use common::client::{Packet, Ram, TestClient, start};
use mc_core::{
    bytes::{Put, Reader},
    generated::ids::{BLOCK_STATES, PROTOCOL, packet},
    session::{Host, Invalid, Output, VIEW_DISTANCE},
};

/// The chunks along each side of the square around a player who is in chunk 0.
const SIDE: RangeInclusive<i32> = -VIEW_DISTANCE..=VIEW_DISTANCE;
const CHUNKS: usize = ((2 * VIEW_DISTANCE + 1) * (2 * VIEW_DISTANCE + 1)) as usize;

fn check_configuration(packets: &[Packet]) {
    use packet::configuration::clientbound::*;
    let ids: Vec<i32> = packets.iter().map(|p| p.0).collect();
    assert_eq!(
        ids[..3],
        [CUSTOM_PAYLOAD, UPDATE_ENABLED_FEATURES, SELECT_KNOWN_PACKS]
    );
    assert_eq!(ids[ids.len() - 2..], [UPDATE_TAGS, FINISH_CONFIGURATION]);

    let mut registries = Vec::new();
    for (id, contents) in &packets[3..packets.len() - 2] {
        assert_eq!(*id, REGISTRY_DATA);
        let mut data = Reader(contents);
        let name = data.string().unwrap().to_owned();
        let entries: Vec<String> = (0..data.varint().unwrap())
            .map(|_| {
                let entry = data.string().unwrap().to_owned();
                assert_eq!(data.u8(), Some(0));
                entry
            })
            .collect();
        assert!(data.0.is_empty());
        registries.push((name, entries));
    }
    assert_eq!(registries.len(), 31);
    let biomes = &registries
        .iter()
        .find(|r| r.0 == "minecraft:worldgen/biome");
    let plains = mc_core::generated::ids::biome::PLAINS as usize;
    assert_eq!(biomes.unwrap().1[plains], "minecraft:plains");

    let mut tags = Reader(&packets[packets.len() - 2].1);
    for _ in 0..tags.varint().unwrap() {
        let registry = tags.string().unwrap();
        let size = registries.iter().find(|r| r.0 == registry);
        let size = size.map_or(BLOCK_STATES as usize, |r| r.1.len());
        for _ in 0..tags.varint().unwrap() {
            assert!(tags.string().unwrap().starts_with("minecraft:"));
            for _ in 0..tags.varint().unwrap() {
                assert!((tags.varint().unwrap() as usize) < size);
            }
        }
    }
    assert!(tags.0.is_empty());
}

#[test]
fn server_list_entry() {
    let mut client = TestClient::new();
    client.handshake(PROTOCOL, 1);
    client.write(packet::status::serverbound::STATUS_REQUEST, |_| {});
    let status = client.read();
    assert_eq!(status[0].0, packet::status::clientbound::STATUS_RESPONSE);
    let json = Reader(&status[0].1).string().unwrap().to_owned();
    assert!(json.contains(r#""protocol":777"#) && json.contains(r#""max":4,"online":0"#));
    let version = env!("CARGO_PKG_VERSION");
    let expected = format!(r#""description":"localhost · v{version}"}}"#);
    assert!(json.ends_with(&expected), "{json}");
    let board = Host::Esp32([255, 255, 255, 255].into());
    assert_eq!(board.to_string(), "ESP32 255.255.255.255");

    client.write(packet::status::serverbound::PING_REQUEST, |p| p.i64(-5));
    let pong = client.read();
    assert_eq!(pong.len(), 1);
    assert_eq!(Reader(&pong[0].1).i64(), Some(-5));
    assert!(client.closed);
}

#[test]
fn joins_and_gets_every_chunk_once() {
    let mut client = TestClient::new();
    let (configuration, first) = client.join();
    check_configuration(&configuration);
    let ids: Vec<i32> = first.iter().map(|p| p.0).collect();
    use packet::play::clientbound::*;
    assert_eq!(
        ids[..10],
        [
            LOGIN,
            PLAYER_INFO_UPDATE,
            SET_TIME,
            CHANGE_DIFFICULTY,
            COMMANDS,
            PLAYER_POSITION,
            GAME_EVENT,
            UPDATE_RECIPES,
            SYSTEM_CHAT,
            SET_HEALTH
        ]
    );
    assert!(!ids.contains(&KEEP_ALIVE), "the client can't answer it yet");
    let [chunk, book] = [LEVEL_CHUNK_WITH_LIGHT, RECIPE_BOOK_ADD]
        .map(|wanted| ids.iter().position(|&id| id == wanted).unwrap());
    assert!(chunk < book, "the world is more urgent");
    let chunks = client.collect_chunks(first);
    assert_eq!(chunks[0], (0, 0), "the player's own chunk comes first");
    assert_eq!(chunks.len(), CHUNKS);
    let expected = SIDE.flat_map(|x| SIDE.map(move |z| (x, z)));
    assert_eq!(BTreeSet::from_iter(chunks), expected.collect());
    println!("{} bytes for the whole join", client.bytes);
    assert!(client.bytes < CHUNKS * 3000 + 23_000 + 70_000);
}

#[test]
fn walking_loads_only_new_chunks() {
    use packet::play::clientbound::FORGET_LEVEL_CHUNK;
    let mut client = TestClient::new();
    let (_, first) = client.join();
    client.collect_chunks(first);

    client.move_to(-0.5, 8.5);
    let packets = client.read();
    let mut center = Reader(&packets[0].1);
    assert_eq!((center.varint(), center.varint()), (Some(-1), Some(0)));
    let forgotten = packets.iter().filter(|p| p.0 == FORGET_LEVEL_CHUNK);
    let forgotten = forgotten.map(|(_, contents)| {
        let position = Reader(contents).i64().unwrap();
        (position as i32, (position >> 32) as i32) // Z comes first
    });
    let expected = SIDE.map(|z| (VIEW_DISTANCE, z));
    assert_eq!(BTreeSet::from_iter(forgotten), expected.collect());
    let chunks = client.collect_chunks(packets);
    let expected = SIDE.map(|z| (-VIEW_DISTANCE - 1, z));
    assert_eq!(BTreeSet::from_iter(chunks), expected.collect());

    client.move_to(-0.7, 8.5);
    assert_eq!(client.read(), []);

    // Far away, and at the limits of the coordinates.
    client.move_to(f64::NAN, 0.0);
    assert_eq!(client.read(), []);
    for x in [1e6, 1e300, -1e300] {
        client.move_to(x, x);
        let packets = client.read();
        assert_eq!(client.collect_chunks(packets).len(), CHUNKS);
    }
}

#[test]
fn keeps_the_connection_alive_and_notices_silence() {
    let mut client = TestClient::new();
    let (_, first) = client.join();
    client.collect_chunks(first);
    for _ in 0..60 {
        client.now += 10_000;
        let packets = client.read();
        let ids = packets.iter().map(|packet| packet.0);
        let others = ids.filter(|&id| id != packet::play::clientbound::SET_TIME);
        assert!(others.eq([packet::play::clientbound::KEEP_ALIVE]));
        client.write(packet::play::serverbound::KEEP_ALIVE, |p| p.i64(0));
        client.read();
    }
    client.now += 29_000;
    client.read();
    assert!(!client.closed);
    client.now += 1_000;
    client.read();
    assert!(client.closed);
}

#[test]
fn refuses_other_versions() {
    let mut client = TestClient::new();
    client.handshake(779, 2);
    client.write(packet::login::serverbound::HELLO, |p| {
        p.string("Tester_1");
        p.put(&[7; 16]);
    });
    let packets = client.read();
    assert_eq!(packets.len(), 1);
    assert_eq!(packets[0].0, packet::login::clientbound::LOGIN_DISCONNECT);
    let reason = Reader(&packets[0].1).string().unwrap().to_owned();
    assert_eq!(reason, r#"{"text":"This server needs Minecraft 26.3"}"#);
    assert!(client.closed);
}

#[test]
fn accepts_data_in_any_pieces_and_skips_long_packets() {
    for piece in [1, 2, 3, 7, 100, 1023, 1024, 1025, 5000] {
        let mut client = TestClient::new();
        let (_, first) = client.join();
        client.collect_chunks(first);

        let mut data = Vec::new();
        for (x, long) in [(20.0, 1800), (40.0, 1100), (60.0, 1017), (80.0, 0)] {
            data.extend(
                client.frame(packet::play::serverbound::CUSTOM_PAYLOAD, |p| {
                    p.repeat(&[1], long);
                }),
            );
            data.extend(
                client.frame(packet::play::serverbound::MOVE_PLAYER_POS, |p| {
                    p.f64(x);
                    p.f64(-60.0);
                    p.f64(x);
                    p.u8(1);
                }),
            );
        }
        let mut centers = Vec::new();
        for part in data.chunks(piece) {
            client
                .session
                .receive(part, &mut client.game.borrow_mut())
                .unwrap();
            for (id, contents) in client.read() {
                if id == packet::play::clientbound::SET_CHUNK_CACHE_CENTER {
                    let mut center = Reader(&contents);
                    centers.push((center.varint().unwrap(), center.varint().unwrap()));
                }
            }
        }
        assert_eq!(centers.last(), Some(&(5, 5)), "pieces of {piece}");
        if piece < 20 {
            assert_eq!(centers, [(1, 1), (2, 2), (3, 3), (5, 5)]);
        }
    }
}

#[test]
fn survives_garbage() {
    // A simple generator of repeatable pseudo-random numbers.
    let mut seed = 1u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut refused = 0;
    let game = start(&Ram::new());
    for round in 0..3000 {
        let mut client = TestClient::on(&game, "Tester_1");
        if round % 3 > 0 {
            client.handshake(PROTOCOL, 2);
        }
        if round % 3 > 1 {
            client = TestClient::on(&game, "Tester_1");
            client.join();
        }
        for _ in 0..20 {
            let mut data: Vec<u8> = (0..random() % 80).map(|_| random() as u8).collect();
            if random() % 2 == 0 && !data.is_empty() {
                data[0] = data.len() as u8 - 1; // looks like a complete packet
            }
            if client.session.receive(&data, &mut game.borrow_mut()) == Err(Invalid) {
                refused += 1;
                break;
            }
            for _ in 0..3 {
                let (session, buffer) = (&mut client.session, &mut client.buffer);
                match session.send(0, &mut game.borrow_mut(), buffer) {
                    Output::Idle | Output::Close => break,
                    _ => {}
                }
            }
        }
    }
    assert!(refused > 1000);
}

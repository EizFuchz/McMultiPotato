//! Plays the client's part and decodes everything the server sends, following the protocol
//! documentation rather than the server's code.

mod common;

use std::collections::BTreeSet;

use common::{decode_chunk, unpack};
use mc_core::{
    bytes::{Put, Reader, Writer},
    generated::ids::{BLOCK_STATES, COMPRESSION_THRESHOLD, PROTOCOL, block, packet},
    session::{Invalid, Output, ServerInfo, Session, Workspace, World},
};

const INFO: ServerInfo = ServerInfo {
    online: 1,
    max_players: 4,
};

struct TestClient {
    session: Session,
    world: World,
    work: Box<Workspace>,
    now: u64,
    compressed: bool,
    received: Vec<u8>,
    bytes: usize,
    closed: bool,
}

/// A packet's ID and contents.
type Packet = (i32, Vec<u8>);

impl TestClient {
    fn new() -> Self {
        Self {
            session: Session::new(1),
            world: World::new(1),
            work: Box::new(Workspace::new()),
            now: 0,
            compressed: false,
            received: Vec::new(),
            bytes: 0,
            closed: false,
        }
    }

    fn frame(&self, id: i32, contents: impl FnOnce(&mut Writer)) -> Vec<u8> {
        let mut buffer = [0; 2048];
        let mut out = Writer::new(&mut buffer);
        if self.compressed {
            out.varint(0);
        }
        out.varint(id);
        contents(&mut out);
        assert!(!out.overflowed());
        let mut prefix = [0; 5];
        let mut frame = Writer::new(&mut prefix);
        frame.varint(out.len() as i32);
        [frame.written(), out.written()].concat()
    }

    fn write(&mut self, id: i32, contents: impl FnOnce(&mut Writer)) {
        let frame = self.frame(id, contents);
        self.session.receive(&frame).unwrap();
    }

    /// Everything the server sends until it waits for the client.
    fn read(&mut self) -> Vec<Packet> {
        let mut packets = Vec::new();
        while !self.closed {
            let (session, work) = (&mut self.session, &mut self.work);
            match session.send(self.now, INFO, &self.world, work) {
                Output::Buffer(n) => self.received.extend(&work.out[..n]),
                Output::Static(bytes) => self.received.extend(bytes),
                Output::Idle => break,
                Output::Close => self.closed = true,
            }
            self.bytes += self.received.len();
            let received = std::mem::take(&mut self.received);
            let mut rest = Reader(&received);
            while !rest.0.is_empty() {
                let len = rest.varint().unwrap() as usize;
                let frame = rest.take(len).expect("a packet was cut off");
                packets.push(self.unpack(frame));
                // the login switches to the other format in the middle of the data
                if !self.compressed && packets.last().unwrap().0 == LOGIN_COMPRESSION {
                    let threshold = Reader(&packets.last().unwrap().1).varint().unwrap();
                    assert_eq!(threshold as usize, COMPRESSION_THRESHOLD);
                    self.compressed = true;
                }
            }
        }
        packets
    }

    fn unpack(&self, frame: &[u8]) -> Packet {
        let contents = if self.compressed {
            unpack(frame, COMPRESSION_THRESHOLD)
        } else {
            frame.to_vec()
        };
        let mut reader = Reader(&contents);
        let id = reader.varint().unwrap();
        (id, reader.0.to_vec())
    }

    fn handshake(&mut self, protocol: i32, intent: i32) {
        self.write(packet::handshake::serverbound::INTENTION, |p| {
            p.varint(protocol);
            p.string("localhost");
            p.u16(25565);
            p.varint(intent);
        });
    }

    /// Goes through the login and returns the packets sent on entering the world.
    fn join(&mut self) -> Vec<Packet> {
        self.handshake(PROTOCOL, 2);
        assert_eq!(self.read(), []);
        self.write(packet::login::serverbound::HELLO, |p| {
            p.string("Tester_1");
            p.put(&[7; 16]);
        });
        let login = self.read();
        assert_eq!(login.len(), 2);
        assert_eq!(login[1].0, packet::login::clientbound::LOGIN_FINISHED);
        let mut success = Reader(&login[1].1);
        assert_eq!(success.uuid(), Some([7; 16]));
        assert_eq!(success.string(), Some("Tester_1"));
        assert_eq!(success.varint(), Some(0));
        assert!(success.uuid().is_some() && success.0.is_empty());

        self.write(packet::login::serverbound::LOGIN_ACKNOWLEDGED, |_| {});
        check_configuration(&self.read());
        self.write(
            packet::configuration::serverbound::FINISH_CONFIGURATION,
            |_| {},
        );
        assert!(self.session.is_playing());
        self.read()
    }

    fn move_to(&mut self, x: f64, z: f64) {
        self.write(packet::play::serverbound::MOVE_PLAYER_POS, |p| {
            p.f64(x);
            p.f64(-60.0);
            p.f64(z);
            p.u8(1);
        });
    }

    /// Confirms batches until no more chunks come. Returns the coordinates of all chunks.
    fn collect_chunks(&mut self, first: Vec<Packet>) -> Vec<(i32, i32)> {
        use packet::play::clientbound::*;
        let mut chunks = Vec::new();
        let mut packets = first;
        let mut in_batch = None;
        while !packets.is_empty() {
            let mut finished = false;
            for (id, contents) in &packets {
                match *id {
                    CHUNK_BATCH_START => assert_eq!(in_batch.replace(0), None),
                    LEVEL_CHUNK_WITH_LIGHT => {
                        *in_batch.as_mut().expect("chunk outside a batch") += 1;
                        chunks.push(decode_chunk(contents, block::AIR, block::WATER).position);
                    }
                    CHUNK_BATCH_FINISHED => {
                        assert_eq!(Reader(contents).varint(), in_batch.take());
                        finished = true;
                    }
                    _ => {}
                }
            }
            if !finished {
                break;
            }
            self.write(packet::play::serverbound::CHUNK_BATCH_RECEIVED, |p| {
                p.f32(5.0)
            });
            packets = self.read();
        }
        assert_eq!(in_batch, None);
        chunks
    }
}

const LOGIN_COMPRESSION: i32 = packet::login::clientbound::LOGIN_COMPRESSION;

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
    assert!(json.contains(r#""protocol":777"#) && json.contains(r#""max":4,"online":1"#));
    assert!(json.ends_with(r#"Rust"}"#), "cut off: {json}");

    client.write(packet::status::serverbound::PING_REQUEST, |p| p.i64(-5));
    let pong = client.read();
    assert_eq!(pong.len(), 1);
    assert_eq!(Reader(&pong[0].1).i64(), Some(-5));
    assert!(client.closed);
}

#[test]
fn joins_and_gets_every_chunk_once() {
    let mut client = TestClient::new();
    let first = client.join();
    let ids: Vec<i32> = first.iter().map(|p| p.0).collect();
    use packet::play::clientbound::*;
    assert_eq!(
        ids[..6],
        [
            LOGIN,
            PLAYER_INFO_UPDATE,
            SET_TIME,
            PLAYER_POSITION,
            GAME_EVENT,
            SET_CHUNK_CACHE_CENTER
        ]
    );
    assert!(!ids.contains(&KEEP_ALIVE), "the client can't answer it yet");
    let chunks = client.collect_chunks(first);
    assert_eq!(chunks[0], (0, 0), "the player's own chunk comes first");
    assert_eq!(chunks.len(), 121);
    let expected = (-5..=5).flat_map(|x| (-5..=5).map(move |z| (x, z)));
    assert_eq!(BTreeSet::from_iter(chunks), expected.collect());
    println!("{} bytes for the whole join", client.bytes);
    assert!(client.bytes < 121 * 3000 + 23_000);
}

#[test]
fn walking_loads_only_new_chunks() {
    use packet::play::clientbound::FORGET_LEVEL_CHUNK;
    let mut client = TestClient::new();
    let first = client.join();
    client.collect_chunks(first);

    // Not yet: the client has not confirmed its position.
    client.move_to(40.0, 8.5);
    assert_eq!(client.read(), []);
    client.write(packet::play::serverbound::ACCEPT_TELEPORTATION, |_| {});

    client.move_to(-0.5, 8.5);
    let packets = client.read();
    let mut center = Reader(&packets[0].1);
    assert_eq!((center.varint(), center.varint()), (Some(-1), Some(0)));
    let forgotten = packets.iter().filter(|p| p.0 == FORGET_LEVEL_CHUNK);
    let forgotten = forgotten.map(|(_, contents)| {
        let position = Reader(contents).i64().unwrap();
        (position as i32, (position >> 32) as i32) // Z comes first
    });
    let expected = (-5..=5).map(|z| (5, z));
    assert_eq!(BTreeSet::from_iter(forgotten), expected.collect());
    let chunks = client.collect_chunks(packets);
    let expected = (-5..=5).map(|z| (-6, z));
    assert_eq!(BTreeSet::from_iter(chunks), expected.collect());

    client.move_to(-0.7, 8.5);
    assert_eq!(client.read(), []);

    // Far away, and at the limits of the coordinates.
    for x in [1e6, 1e300, -1e300, f64::NAN] {
        client.move_to(x, x);
        let packets = client.read();
        assert_eq!(client.collect_chunks(packets).len(), 121);
    }
}

#[test]
fn keeps_the_connection_alive_and_notices_silence() {
    let mut client = TestClient::new();
    let first = client.join();
    client.collect_chunks(first);
    for _ in 0..60 {
        client.now += 10_000;
        let packets = client.read();
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].0, packet::play::clientbound::KEEP_ALIVE);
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
    for piece in [1, 2, 3, 7, 100, 511, 512, 513, 5000] {
        let mut client = TestClient::new();
        let first = client.join();
        client.collect_chunks(first);
        client.write(packet::play::serverbound::ACCEPT_TELEPORTATION, |_| {});

        let mut data = Vec::new();
        for (x, long) in [(20.0, 1800), (40.0, 600), (60.0, 505), (80.0, 0)] {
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
                }),
            );
        }
        let mut centers = Vec::new();
        for part in data.chunks(piece) {
            client.session.receive(part).unwrap();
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
    for round in 0..3000 {
        let mut client = TestClient::new();
        if round % 3 > 0 {
            client.handshake(PROTOCOL, 2);
        }
        if round % 3 > 1 {
            client = TestClient::new();
            client.join();
        }
        for _ in 0..20 {
            let mut data: Vec<u8> = (0..random() % 80).map(|_| random() as u8).collect();
            if random() % 2 == 0 && !data.is_empty() {
                data[0] = data.len() as u8 - 1; // looks like a complete packet
            }
            if client.session.receive(&data) == Err(Invalid) {
                refused += 1;
                break;
            }
            for _ in 0..3 {
                let (session, work) = (&mut client.session, &mut client.work);
                match session.send(0, INFO, &client.world, work) {
                    Output::Idle | Output::Close => break,
                    _ => {}
                }
            }
        }
    }
    assert!(refused > 1000);
}

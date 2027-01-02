//! Plays the client's part and decodes everything the server sends, following the protocol
//! documentation rather than the server's code.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
    rc::Rc,
};

use mc_core::{
    bytes::{Put, Reader, Writer},
    chunk::{self, Scratch},
    clock::Clock,
    edits::{Edits, Failed, Flash, Index, SECTOR_BYTES},
    game::{Game, Parts},
    generated::ids::{COMPRESSION_THRESHOLD, PROTOCOL, block, packet},
    mining::Random,
    session::{Host, Output, SEND_BUFFER, Session},
    weather::Wish,
};

const LOGIN_COMPRESSION: i32 = packet::login::clientbound::LOGIN_COMPRESSION;

fn pack_position((x, y, z): (i32, i32, i32)) -> i64 {
    (i64::from(x) & 0x3FF_FFFF) << 38 | (i64::from(z) & 0x3FF_FFFF) << 12 | i64::from(y) & 0xFFF
}

fn unpack_position(p: i64) -> (i32, i32, i32) {
    (
        (p >> 38) as i32,
        (p << 52 >> 52) as i32,
        (p << 26 >> 38) as i32,
    )
}

/// Flash memory that needs no real chip.
#[derive(Clone)]
pub struct Ram(Rc<RefCell<Vec<u32>>>);

impl Ram {
    const SECTORS: u16 = 64;

    pub fn new() -> Self {
        let words = usize::from(Self::SECTORS) * SECTOR_BYTES as usize / 4;
        Self(Rc::new(RefCell::new(vec![u32::MAX; words])))
    }
}

impl Flash for Ram {
    fn read(&mut self, offset: u32, words: &mut [u32]) -> Result<(), Failed> {
        let start = offset as usize / 4;
        words.copy_from_slice(&self.0.borrow()[start..start + words.len()]);
        Ok(())
    }
    fn write(&mut self, offset: u32, words: &[u32]) -> Result<(), Failed> {
        let stored = &mut self.0.borrow_mut()[offset as usize / 4..];
        stored.iter_mut().zip(words).for_each(|(s, w)| *s &= w);
        Ok(())
    }
    fn erase_sector(&mut self, offset: u32) -> Result<(), Failed> {
        let start = offset as usize / 4;
        self.0.borrow_mut()[start..start + SECTOR_BYTES as usize / 4].fill(u32::MAX);
        Ok(())
    }
}

pub type SharedGame = Rc<RefCell<Game<'static, Ram>>>;

/// Starts a server with what is stored in `flash`, but without animals and monsters.
pub fn start(flash: &Ram) -> SharedGame {
    let game = start_with_animals(flash);
    game.borrow_mut().mobs.limit = 0;
    game.borrow_mut().mobs.monster_limit = 0;
    game
}

pub fn start_with_animals(flash: &Ram) -> SharedGame {
    let index = Box::leak(Box::new(Index::new()));
    let edits = Edits::open(flash.clone(), Ram::SECTORS, 1, index).unwrap();
    let parts = Box::leak(Box::new(Parts::new()));
    let mut game = Game::new(1, edits, parts);
    if game.clock == Clock::new() {
        // It stays dry in a new world until a test wants something else.
        const FOR_EVER: Option<u32> = Some(1 << 28);
        let random = &mut Random::new(1);
        game.clock.set_weather(Wish::Clear, FOR_EVER, random);
    }
    Rc::new(RefCell::new(game))
}

pub struct TestClient {
    pub game: SharedGame,
    pub session: Session,
    pub buffer: [u8; SEND_BUFFER],
    scratch: Box<Scratch>,
    pub now: u64,
    compressed: bool,
    received: Vec<u8>,
    pub bytes: usize,
    pub closed: bool,
    name: String,
    /// The blocks that differ from the generated world, as far as the client knows.
    pub changes: BTreeMap<(i32, i32, i32), u16>,
    /// The chunks that the client has.
    pub loaded: BTreeSet<(i32, i32)>,
    /// The entities that the client has, and the kind of each.
    pub entities: BTreeMap<i32, i32>,
    /// What holds the lead of some of them.
    pub links: BTreeMap<i32, i32>,
    /// The names of some of them.
    pub names: BTreeMap<i32, String>,
    action: i32,
    /// The number of the window that is open, or 0.
    pub window: i32,
}

/// A packet's ID and contents.
pub type Packet = (i32, Vec<u8>);

impl TestClient {
    /// A client that is alone on a new server.
    pub fn new() -> Self {
        Self::on(&start(&Ram::new()), "Tester_1")
    }

    pub fn on(game: &SharedGame, name: &str) -> Self {
        Self {
            game: game.clone(),
            session: Session::new(Host::Pc(Ipv4Addr::LOCALHOST.into())),
            buffer: [0; _],
            scratch: Box::new(Scratch::new()),
            now: 0,
            compressed: false,
            received: Vec::new(),
            bytes: 0,
            closed: false,
            name: name.to_owned(),
            changes: BTreeMap::new(),
            loaded: BTreeSet::new(),
            entities: BTreeMap::new(),
            links: BTreeMap::new(),
            names: BTreeMap::new(),
            action: 0,
            window: 0,
        }
    }

    pub fn frame(&self, id: i32, contents: impl FnOnce(&mut Writer)) -> Vec<u8> {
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

    pub fn write(&mut self, id: i32, contents: impl FnOnce(&mut Writer)) {
        let frame = self.frame(id, contents);
        self.session
            .receive(&frame, &mut self.game.borrow_mut())
            .unwrap();
    }

    /// Everything the server sends until it waits for the client.
    pub fn read(&mut self) -> Vec<Packet> {
        let mut packets = Vec::new();
        while !self.closed {
            let (game, buffer) = (&mut *self.game.borrow_mut(), &mut self.buffer);
            match self.session.send(self.now, game, buffer) {
                Output::Buffer(n) => self.received.extend(&buffer[..n]),
                Output::Chunk(x, z) => {
                    let mut out = Writer::new(buffer);
                    chunk::write(&mut out, &mut self.scratch, &game.world.terrain, x, z);
                    self.received.extend(&*out.written());
                }
                Output::Static(bytes) => self.received.extend(bytes),
                Output::Idle => {
                    assert_eq!(self.received, [], "a packet was cut off");
                    break;
                }
                Output::Close => self.closed = true,
            }
            let received = std::mem::take(&mut self.received);
            let mut rest = Reader(&received);
            while !rest.0.is_empty() {
                let mut reader = Reader(rest.0);
                let len = reader.varint().unwrap() as usize;
                let Some(frame) = reader.take(len) else {
                    self.received = rest.0.to_vec(); // the packet goes on
                    break;
                };
                self.bytes += rest.0.len() - reader.0.len();
                rest = reader;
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
            .iter()
            .for_each(|packet| self.follow_changes(packet));
        packets
    }

    fn follow_changes(&mut self, (id, contents): &Packet) {
        use packet::play::clientbound::*;
        if !self.session.is_playing() {
            return;
        }
        let mut p = Reader(contents);
        match *id {
            ANIMATE => {
                // Real clients leave if anyone but a player wakes up.
                const WAKES_UP: u8 = 0;
                const CRITICAL_HITS: [u8; 2] = [1, 2];
                let id = p.varint().unwrap();
                let action = p.u8().unwrap();
                let game = self.game.borrow();
                let is_mob = game
                    .mobs
                    .list()
                    .iter()
                    .flatten()
                    .any(|mob| i32::from(mob.id) == id);
                assert!(CRITICAL_HITS.contains(&action) || action == WAKES_UP && !is_mob);
            }
            LEVEL_CHUNK_WITH_LIGHT => {
                let position = p.i64().unwrap();
                let chunk = ((position >> 32) as i32, position as i32);
                self.forget(chunk);
                self.loaded.insert(chunk);
            }
            FORGET_LEVEL_CHUNK => {
                let position = p.i64().unwrap();
                self.forget((position as i32, (position >> 32) as i32));
            }
            // The entities stay, because it is the same world, but all chunks are sent again.
            RESPAWN => {
                self.loaded.clear();
                self.changes.clear();
            }
            ADD_ENTITY => {
                let id = p.varint().unwrap();
                p.uuid().unwrap();
                self.entities.insert(id, p.varint().unwrap());
                self.links.remove(&id);
                self.names.remove(&id);
            }
            SET_ENTITY_LINK => {
                let (id, holder) = (p.i32().unwrap(), p.i32().unwrap());
                assert!(self.entities.contains_key(&id) && p.0.is_empty());
                self.links.insert(id, holder);
            }
            SET_ENTITY_DATA => {
                // Names come in a packet of their own, as text.
                let id = p.varint().unwrap();
                if let Some([2, 6, 1, 8, high, low]) = p.take(6) {
                    let name = p.take(u16::from_be_bytes([*high, *low]).into());
                    // The format writes the rarest characters in its own way.
                    let name = String::from_utf8_lossy(name.unwrap());
                    self.names.insert(id, name.into_owned());
                }
            }
            REMOVE_ENTITIES => {
                for _ in 0..p.varint().unwrap() {
                    self.entities.remove(&p.varint().unwrap());
                }
            }
            BLOCK_UPDATE => {
                let at = unpack_position(p.i64().unwrap());
                self.changes.insert(at, p.varint().unwrap() as u16);
                assert!(p.0.is_empty());
            }
            SECTION_BLOCKS_UPDATE => {
                let section = p.i64().unwrap();
                let (x, z) = ((section >> 42) as i32, (section << 22 >> 42) as i32);
                let y = (section << 44 >> 44) as i32;
                for _ in 0..p.varint().unwrap() {
                    let block = p.varint().unwrap() as u32;
                    let part = |shift: u32| (block >> shift & 15) as i32;
                    let at = (x * 16 + part(8), y * 16 + part(0), z * 16 + part(4));
                    self.changes.insert(at, (block >> 12) as u16);
                }
                assert!(p.0.is_empty());
            }
            _ => {}
        }
    }

    fn forget(&mut self, chunk: (i32, i32)) {
        self.loaded.remove(&chunk);
        self.changes
            .retain(|&(x, _, z), _| (x >> 4, z >> 4) != chunk);
    }

    pub fn hold(&mut self, item: i32) {
        self.write(packet::play::serverbound::SET_CREATIVE_MODE_SLOT, |p| {
            p.i16(36);
            p.varint(1);
            p.varint(item);
            p.put(&[0, 0]);
        });
    }

    /// Clicks on a block and returns the number of the action.
    pub fn click(&mut self, at: (i32, i32, i32), face: i32, cursor: [f32; 3]) -> i32 {
        self.action += 1;
        let action = self.action;
        self.write(packet::play::serverbound::USE_ITEM_ON, |p| {
            p.varint(0);
            p.i64(pack_position(at));
            p.varint(face);
            cursor.iter().for_each(|&c| p.f32(c));
            p.put(&[0, 0]);
            p.varint(action);
        });
        action
    }

    pub fn dig(&mut self, at: (i32, i32, i32)) -> i32 {
        self.action += 1;
        let action = self.action;
        self.write(packet::play::serverbound::PLAYER_ACTION, |p| {
            p.varint(0);
            p.i64(pack_position(at));
            p.u8(1);
            p.varint(action);
        });
        action
    }

    /// Sends any other action that has to do with a block.
    pub fn act(&mut self, kind: i32, at: (i32, i32, i32)) {
        self.action += 1;
        let action = self.action;
        self.write(packet::play::serverbound::PLAYER_ACTION, |p| {
            p.varint(kind);
            p.i64(pack_position(at));
            p.u8(1);
            p.varint(action);
        });
    }

    /// Uses the item in the hand without a block.
    pub fn use_item(&mut self, yaw: f32, pitch: f32) {
        self.action += 1;
        let action = self.action;
        self.write(packet::play::serverbound::USE_ITEM, |p| {
            p.varint(0);
            p.varint(action);
            p.f32(yaw);
            p.f32(pitch);
        });
    }

    pub fn command(&mut self, text: &str) {
        self.write(packet::play::serverbound::CHAT_COMMAND, |p| p.string(text));
    }

    /// Lets game time pass, in steps of 50 ms. Returns everything the server sent.
    pub fn wait(&mut self, ticks: u32) -> Vec<Packet> {
        let mut packets = Vec::new();
        for _ in 0..ticks {
            self.now += 50;
            packets.extend(self.read());
            self.write(packet::play::serverbound::KEEP_ALIVE, |p| p.i64(0));
        }
        packets
    }

    /// Lets many ticks pass quickly, and returns what the client was told meanwhile.
    pub fn skip(&mut self, ticks: u32) -> Vec<Packet> {
        let mut packets = Vec::new();
        for i in 0..ticks / 10 {
            self.now += 500;
            // Each call only catches up with a few ticks.
            for _ in 0..10 {
                self.game.borrow_mut().advance(self.now).unwrap();
            }
            if i % 20 == 0 {
                self.write(packet::play::serverbound::KEEP_ALIVE, |p| p.i64(0));
                packets.extend(self.read());
            }
        }
        packets
    }

    pub fn stand(&mut self, at: [f64; 3], yaw: f32, pitch: f32) {
        self.write(packet::play::serverbound::MOVE_PLAYER_POS_ROT, |p| {
            at.iter().for_each(|&c| p.f64(c));
            p.f32(yaw);
            p.f32(pitch);
            p.u8(1);
        });
    }

    fn unpack(&self, frame: &[u8]) -> Packet {
        let contents = if self.compressed {
            super::unpack(frame, COMPRESSION_THRESHOLD)
        } else {
            frame.to_vec()
        };
        let mut reader = Reader(&contents);
        let id = reader.varint().unwrap();
        (id, reader.0.to_vec())
    }

    pub fn handshake(&mut self, protocol: i32, intent: i32) {
        self.write(packet::handshake::serverbound::INTENTION, |p| {
            p.varint(protocol);
            p.string("localhost");
            p.u16(25565);
            p.varint(intent);
        });
    }

    /// Joins, and confirms where the player stands and that the world is there. From then on,
    /// everything can hurt the player, unlike in reality.
    pub fn join(&mut self) -> (Vec<Packet>, Vec<Packet>) {
        use packet::play::serverbound::*;
        let packets = self.join_unchecked();
        self.write(ACCEPT_TELEPORTATION, |p| p.varint(1));
        self.write(PLAYER_LOADED, |_| {});
        let mut game = self.game.borrow_mut();
        let players = game.players.iter_mut().flatten();
        players
            .filter(|player| player.name.as_str() == self.name)
            .for_each(|player| player.safe_until = None);
        drop(game);
        packets
    }

    /// Goes through the login. Returns the configuration, and what comes on entering the world.
    pub fn join_unchecked(&mut self) -> (Vec<Packet>, Vec<Packet>) {
        self.handshake(PROTOCOL, 2);
        assert_eq!(self.read(), []);
        let (name, uuid) = (self.name.clone(), [self.name.as_bytes()[7]; 16]);
        self.write(packet::login::serverbound::HELLO, |p| {
            p.string(&name);
            p.put(&uuid);
        });
        let login = self.read();
        assert_eq!(login.len(), 2);
        assert_eq!(login[1].0, packet::login::clientbound::LOGIN_FINISHED);
        let mut success = Reader(&login[1].1);
        assert_eq!(success.uuid(), Some(uuid));
        assert_eq!(success.string(), Some(name.as_str()));
        assert_eq!(success.varint(), Some(0));
        assert!(success.uuid().is_some() && success.0.is_empty());

        self.write(packet::login::serverbound::LOGIN_ACKNOWLEDGED, |_| {});
        let configuration = self.read();
        self.write(
            packet::configuration::serverbound::FINISH_CONFIGURATION,
            |_| {},
        );
        let first = self.read();
        (configuration, first)
    }

    /// Joins and receives all chunks.
    pub fn enter(game: &SharedGame, name: &str) -> Self {
        let mut client = Self::on(game, name);
        let (_, first) = client.join();
        client.collect_chunks(first);
        client
    }

    pub fn move_to(&mut self, x: f64, z: f64) {
        self.write(packet::play::serverbound::MOVE_PLAYER_POS, |p| {
            p.f64(x);
            p.f64(-60.0);
            p.f64(z);
            p.u8(1);
        });
    }

    /// Confirms batches until no more chunks come. Returns the coordinates of all chunks.
    pub fn collect_chunks(&mut self, first: Vec<Packet>) -> Vec<(i32, i32)> {
        use packet::play::clientbound::*;
        let mut chunks = Vec::new();
        let mut packets = first;
        let mut in_batch = None;
        while !packets.is_empty() {
            let mut finished = 0;
            for (id, contents) in &packets {
                match *id {
                    CHUNK_BATCH_START => assert_eq!(in_batch.replace(0), None),
                    LEVEL_CHUNK_WITH_LIGHT => {
                        *in_batch.as_mut().expect("chunk outside a batch") += 1;
                        chunks.push(super::decode_chunk(contents, block::AIR).position);
                    }
                    CHUNK_BATCH_FINISHED => {
                        assert_eq!(Reader(contents).varint(), in_batch.take());
                        finished += 1;
                    }
                    _ => {}
                }
            }
            if finished == 0 {
                break;
            }
            assert!(finished <= 4, "too many batches at once");
            for _ in 0..finished {
                self.write(packet::play::serverbound::CHUNK_BATCH_RECEIVED, |p| {
                    p.f32(5.0)
                });
            }
            packets = self.read();
        }
        assert_eq!(in_batch, None);
        chunks
    }
}

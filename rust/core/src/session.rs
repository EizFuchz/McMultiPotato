//! One client's connection, from the first byte until it leaves.
//!
//! Knows nothing about sockets. The caller passes received bytes to [`Session::receive`], and then
//! calls [`Session::send`] until it returns [`Output::Idle`]. All sessions share one [`Game`].

use core::{
    fmt::{self, Write as _},
    net::IpAddr,
    ops::RangeInclusive,
};

use crate::{
    blocks::{Direction, Pos, is_sign, item_for},
    body::MAX_AIR,
    book::{self, Recipe},
    bows::PEARL_PAUSE,
    bytes::{Put, Reader, Text, Word, Writer},
    campfires::Campfires,
    charms::Charms,
    commands::{self, write_commands},
    edits::{Edits, Failed, Flash, place},
    effects::Effects,
    experience::Experience,
    extras::{self, Extra},
    feats::Notebook,
    fighting::DISARMED,
    game::{Game, MAX_PLAYERS, Mode, Name, Player, chat_message, pack, unpack},
    generated::{
        CONFIGURATION, RECIPES,
        blocks::WITH_CONTENTS,
        ids::{
            COMPRESSION_THRESHOLD, PROTOCOL, VERSION,
            block::{GLOWSTONE, STONE},
            effect, item, packet,
            registry::{
                self, ATTRIBUTE_ARMOR, ATTRIBUTE_ATTACK_SPEED, ATTRIBUTE_MINING_EFFICIENCY,
                ATTRIBUTE_MOVEMENT_EFFICIENCY, ATTRIBUTE_MOVEMENT_SPEED, ATTRIBUTE_SNEAKING_SPEED,
                ATTRIBUTE_SUBMERGED_MINING_SPEED, ATTRIBUTE_WATER_MOVEMENT_EFFICIENCY,
            },
        },
    },
    goats::TOOTS,
    inventory::{CURSOR, Click, Inventory, RESULT, SLOTS, Stack, Window},
    items::Item,
    leads::holder_of,
    mobs::Mob,
    ornaments::KnownOrnaments,
    others::{
        self, Items, KnownBoats, KnownFalling, KnownMobs, KnownOrbs, KnownShots, Others, USES,
        Viewer, list_player, write_pose, write_speed,
    },
    pets::mark,
    potions::{holds_potion, most_damage, read_potion},
    signs::Sign,
    tables, varint,
    world::World,
};

/// Enough for the largest chunk. The tests check that this leaves room to spare.
pub const SEND_BUFFER: usize = 4 * 1024;
/// Longer packets are skipped. None of the ones the server needs come close.
const MAX_RECEIVED: usize = 1024;
/// The protocol's own limit.
const MAX_PACKET: i32 = (1 << 21) - 1;

/// How far players see, in chunks.
pub const VIEW_DISTANCE: i32 = 8;
/// Chunks along each side of the square around the player.
pub(crate) const WINDOW: i32 = 2 * VIEW_DISTANCE + 1;
/// Chunks are sent in batches, which the client confirms. It uses them to measure its speed.
const MAX_BATCH: u8 = 16;
/// How many batches can be on their way, once the client has confirmed the first one.
const MAX_BATCHES: u8 = 4;

const KEEP_ALIVE_MS: u64 = 10_000;
/// A client that is silent for this long is gone. It must exceed [`KEEP_ALIVE_MS`].
const SILENCE_MS: u64 = 30_000;

/// The client puts a new chunk's light aside, and applies it over the next frames. This is enough
/// time for that, even at 12 frames per second.
const LIGHT_MS: u64 = 2_000;

/// Players can't go further from the middle of the world than this.
pub(crate) const WORLD_LIMIT: f64 = 29_999_984.0;
/// How often others are seen to move.
const LOOK_MS: u64 = 50;

/// What the caller has to do next.
#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    /// Send this many bytes from the start of the buffer, then call again.
    Buffer(usize),
    /// Send the chunk with these coordinates, as [`crate::chunk::write`] makes it, then call again.
    /// That takes a while, but does not need anything that players share.
    Chunk(i32, i32),
    /// Send these bytes, then call again.
    Static(&'static [u8]),
    /// Nothing to send. Call again after receiving something, and every 50 ms.
    Idle,
    /// Close the connection.
    Close,
}

/// The client broke the protocol. Close the connection.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;

/// Where the server runs, as shown in the server list.
#[derive(Clone, Copy, Debug)]
pub enum Host {
    Esp32(IpAddr),
    Pc(IpAddr),
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Esp32(address) => write!(f, "ESP32 {address}"),
            Self::Pc(address) if address.is_loopback() => f.write_str("localhost"),
            Self::Pc(address) => write!(f, "PC {address}"),
        }
    }
}

pub struct Session {
    frames: Frames,
    client: Client,
}

impl Session {
    pub fn new(host: Host) -> Self {
        Self {
            frames: Frames::new(),
            client: Client {
                host,
                state: State::Handshake,
                compressed: false,
                closing: false,
                reply: None,
                heard: false,
                last_heard: None,
                uuid: [0; 16],
                name: Name::default(),
            },
        }
    }

    /// Gives up the player's place. Call this when the connection has ended.
    pub fn leave<F: Flash>(&mut self, game: &mut Game<F>) {
        if let State::Play(play) = &self.client.state
            && play.is_current(game)
        {
            game.leave(play.slot);
        }
        self.client.closing = true;
    }

    /// Whether the client is in the world.
    pub fn is_playing(&self) -> bool {
        matches!(self.client.state, State::Play(_))
    }

    /// The player's name, or an empty string before the login.
    pub fn name(&self) -> &str {
        self.client.name.as_str()
    }

    /// Takes any number of received bytes.
    pub fn receive<F: Flash>(&mut self, data: &[u8], game: &mut Game<F>) -> Result<(), Invalid> {
        self.client.heard = true;
        self.frames
            .receive(data, |frame| self.client.handle(frame, game))
    }

    /// Says what to send next. `now` is in milliseconds since any fixed moment.
    pub fn send<F: Flash>(
        &mut self,
        now: u64,
        game: &mut Game<F>,
        buffer: &mut [u8; SEND_BUFFER],
    ) -> Output {
        self.client.pass_time(now, game);
        let mut out = Writer::new(buffer);
        if let Some(Reply::Join) = self.client.reply {
            self.client.join(game, &mut out);
        }
        let output = self.client.send(now, game, &mut out);
        if out.overflowed() {
            debug_assert!(false, "the send buffer is too small");
            return Output::Close;
        }
        output
    }
}

/// Splits the received bytes into packets.
struct Frames {
    buffer: [u8; MAX_RECEIVED],
    len: usize,
    /// Bytes still to come of a packet that is too long.
    skip: usize,
}

impl Frames {
    const fn new() -> Self {
        Self {
            buffer: [0; MAX_RECEIVED],
            len: 0,
            skip: 0,
        }
    }

    fn receive(
        &mut self,
        mut data: &[u8],
        mut handle: impl FnMut(&[u8]) -> Result<(), Invalid>,
    ) -> Result<(), Invalid> {
        while !data.is_empty() {
            let skipped = self.skip.min(data.len());
            self.skip -= skipped;
            data = &data[skipped..];

            let copied = data.len().min(MAX_RECEIVED - self.len);
            self.buffer[self.len..self.len + copied].copy_from_slice(&data[..copied]);
            self.len += copied;
            data = &data[copied..];

            let mut start = 0;
            loop {
                let rest = &self.buffer[start..self.len];
                let (size, prefix) = match varint::read(rest) {
                    Ok((size @ 1..=MAX_PACKET, prefix)) => (size as usize, prefix),
                    Err(varint::ReadError::Incomplete) => break,
                    _ => return Err(Invalid),
                };
                let total = prefix + size;
                if total > MAX_RECEIVED {
                    self.skip = total - rest.len();
                    start = self.len;
                    break;
                }
                let Some(frame) = rest.get(prefix..total) else {
                    break;
                };
                handle(frame)?;
                start += total;
            }
            self.buffer.copy_within(start..self.len, 0);
            self.len -= start;
        }
        Ok(())
    }
}

struct Client {
    host: Host,
    state: State,
    /// Whether packets use the format with compression, see [`Writer::packet`].
    compressed: bool,
    closing: bool,
    /// The answer to the client's last request. Clients wait for it before they go on.
    reply: Option<Reply>,
    heard: bool,
    last_heard: Option<u64>,
    uuid: [u8; 16],
    name: Name,
}

#[expect(clippy::large_enum_variant, reason = "there is no heap to move it to")]
enum State {
    Handshake,
    Status,
    Login,
    Configuration,
    /// The client is ready, but has no place in the game yet.
    Joining,
    Play(Play),
}

#[derive(Clone, Copy)]
enum Reply {
    Status,
    Pong(i64),
    LoginSuccess,
    Configuration,
    Join,
    /// What the client has to know about recipes, right after it has joined.
    Recipes,
    WrongVersion,
}

/// A client that is in the world.
struct Play {
    /// The place in [`Game::players`], and the number of the player's entity.
    slot: usize,
    id: i32,
    /// Whether the client has confirmed where it stands. Until then it reports old positions.
    placed: bool,
    chunks: Chunks,
    feats: Notebook,
    /// Where the recipe book goes on, until the client has all of it. It starts when there is
    /// nothing else to do, so that the player sees the world earlier.
    book: Option<usize>,
    /// Starts with the time of joining.
    last_keep_alive: Option<u64>,
    /// Up to where the player has read the news.
    news: u32,
    others: Others,
    next_look: u64,
    /// The last action of the client that has been handled.
    done: Option<i32>,
    /// Whether the client has to be told which place in the hotbar is selected.
    new_selection: bool,
    /// The window and the recipe to show in it, because something for it is missing.
    ghost: Option<(i32, usize)>,
    /// Whether a change could not be stored.
    failed: Option<Failed>,
    items: Items,
    orbs: KnownOrbs,
    falling: KnownFalling,
    mobs: KnownMobs,
    shots: KnownShots,
    boats: KnownBoats,
    ornaments: KnownOrnaments,
    shown: Shown,
    /// The player came back to life, and the client doesn't know yet.
    respawned: bool,
    /// Counts how often the server moved the player.
    teleports: i32,
    window: OpenWindow,
    /// The last update of the inventory and of the open window. Clients say which one they know.
    updates: [i32; 2],
    /// The action that emptied a bucket. The client then tries to use the bucket once more.
    emptied: Option<i32>,
}

/// What the client was told about its player.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    mode: Mode,
    dead: bool,
    /// Health, food, and whether there is saturation.
    health: Option<(f32, u8, bool)>,
    experience: Experience,
    effects: Effects,
    gold: f32,
    /// How strong speed and slowness are.
    pace_on_foot: [u8; 2],
    charms: Charms,
    air: i16,
    /// See [`Player::flags`], without what the client knows on its own.
    looks: u8,
    /// See [`Player::use_flags`].
    uses: u8,
    asleep: bool,
    armour: u8,
    /// How many hits per 10 seconds are possible.
    pace: f32,
}

impl Client {
    fn handle<F: Flash>(&mut self, mut frame: &[u8], game: &mut Game<F>) -> Result<(), Invalid> {
        if self.compressed {
            let mut reader = Reader(frame);
            if reader.varint().ok_or(Invalid)? != 0 {
                // Only packets above the threshold are compressed, and no useful one is that long.
                return Ok(());
            }
            frame = reader.0;
        }
        let mut packet = Reader(frame);
        let id = packet.varint().ok_or(Invalid)?;
        match self.state {
            State::Handshake => self.handshake(id, packet),
            State::Status => self.status(id, packet),
            State::Login => self.login(id, packet),
            State::Configuration => {
                if id == packet::configuration::serverbound::FINISH_CONFIGURATION {
                    self.state = State::Joining;
                    self.reply = Some(Reply::Join);
                }
                Some(())
            }
            State::Joining => Some(()),
            State::Play(ref mut play) => play.handle(id, packet, game),
        }
        .ok_or(Invalid)
    }

    fn handshake(&mut self, id: i32, mut packet: Reader) -> Option<()> {
        if id != packet::handshake::serverbound::INTENTION {
            return None;
        }
        let protocol = packet.varint()?;
        packet.string()?; // the address the client used
        packet.u16()?;
        self.state = match packet.varint()? {
            1 => State::Status,
            2 => {
                if protocol != PROTOCOL {
                    self.reply = Some(Reply::WrongVersion);
                }
                State::Login
            }
            _ => return None,
        };
        Some(())
    }

    fn status(&mut self, id: i32, mut packet: Reader) -> Option<()> {
        use packet::status::serverbound::*;
        self.reply = Some(match id {
            STATUS_REQUEST => Reply::Status,
            PING_REQUEST => Reply::Pong(packet.i64()?),
            _ => return None,
        });
        Some(())
    }

    fn login(&mut self, id: i32, mut packet: Reader) -> Option<()> {
        use packet::login::serverbound::*;
        if matches!(self.reply, Some(Reply::WrongVersion)) {
            return Some(());
        }
        match id {
            HELLO => {
                self.name = Name::new(packet.string()?)?;
                self.uuid = packet.uuid()?;
                self.reply = Some(Reply::LoginSuccess);
            }
            LOGIN_ACKNOWLEDGED if self.compressed => {
                self.state = State::Configuration;
                self.reply = Some(Reply::Configuration);
            }
            _ => return None,
        }
        Some(())
    }

    /// Lets game time pass. That is separate because it needs a lot of the stack, and so does
    /// everything that is sent.
    fn pass_time<F: Flash>(&mut self, now: u64, game: &mut Game<F>) {
        if let State::Play(play) = &mut self.state
            && play.is_current(game)
            && let Err(failed) = game.advance(now)
        {
            play.failed = Some(failed);
        }
    }

    #[inline(never)]
    fn send<F: Flash>(&mut self, now: u64, game: &mut Game<F>, out: &mut Writer) -> Output {
        if !out.is_empty() {
            return Output::Buffer(out.len()); // from `join`
        }
        if self.closing {
            return Output::Close;
        }
        if core::mem::take(&mut self.heard) || self.last_heard.is_none() {
            self.last_heard = Some(now);
        }
        if self.last_heard.is_some_and(|t| now >= t + SILENCE_MS) {
            return Output::Close;
        }

        match self.reply.take() {
            Some(Reply::Configuration) => return Output::Static(CONFIGURATION),
            Some(Reply::Recipes) => return Output::Static(RECIPES),
            Some(Reply::LoginSuccess) if !game.welcomes(&self.name) => {
                out.packet(false, |p| {
                    p.varint(packet::login::clientbound::LOGIN_DISCONNECT);
                    p.string(r#"{"translate":"multiplayer.disconnect.not_whitelisted"}"#);
                });
                self.closing = true;
            }
            Some(reply) => self.write_reply(reply, game.online(), out),
            None => {
                if let State::Play(play) = &mut self.state {
                    if !play.is_current(game) {
                        return Output::Close; // someone with the same name has joined
                    }
                    if let Some(number) = play.book.filter(|&number| number > 0) {
                        play.book = book::send(number, out); // nothing else fits in between
                        return Output::Buffer(out.len());
                    }
                    play.send(now, game, out);
                    if out.is_empty()
                        && let Some((x, z)) =
                            play.chunks.send(now, &mut game.world, game.campfires, out)
                    {
                        return Output::Chunk(x, z);
                    }
                    if out.is_empty()
                        && let Some(number) = play.book
                    {
                        play.book = book::send(number, out);
                    }
                }
            }
        }
        match out.len() {
            0 => Output::Idle,
            n => Output::Buffer(n),
        }
    }

    /// Lets a player into the game. On its own, because that stores someone with the same name first,
    /// which needs a lot of the stack.
    #[inline(never)]
    fn join<F: Flash>(&mut self, game: &mut Game<F>, out: &mut Writer) {
        let news = game.news.now(); // includes that this player has joined
        if let Some(slot) = game.join(&self.name, self.uuid) {
            write_join(slot, game, out);
            self.start_play(slot, news, game);
            self.reply = Some(Reply::Recipes);
        } else {
            out.packet(true, |p| {
                p.varint(packet::play::clientbound::DISCONNECT);
                p.text(&["The server is full"]);
            });
            self.reply = None;
            self.closing = true;
        }
    }

    /// On its own, because what a client knows needs a lot of the stack before it is in its place.
    #[inline(never)]
    fn start_play<F>(&mut self, slot: usize, news: u32, game: &mut Game<F>) {
        self.state = State::Play(Play::new(slot, news, game));
    }

    fn write_reply(&mut self, reply: Reply, online: usize, out: &mut Writer) {
        use packet::{login, status};
        match reply {
            Reply::Status => out.packet(false, |p| {
                const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
                let host = self.host;
                let mut json = Text::<256>::new();
                let _ = write!(
                    json,
                    r#"{{"version":{{"name":"{VERSION}","protocol":{PROTOCOL}}},"players":{{"max":{MAX_PLAYERS},"online":{online}}},"description":"{host} · v{SERVER_VERSION}"}}"#
                );
                p.varint(status::clientbound::STATUS_RESPONSE);
                p.string(json.text());
            }),
            Reply::Pong(value) => {
                out.packet(false, |p| {
                    p.varint(status::clientbound::PONG_RESPONSE);
                    p.i64(value);
                });
                self.closing = true;
            }
            Reply::WrongVersion => {
                out.packet(false, |p| {
                    let mut json = Text::<256>::new();
                    let _ = write!(
                        json,
                        r#"{{"text":"This server needs Minecraft {VERSION}"}}"#
                    );
                    p.varint(login::clientbound::LOGIN_DISCONNECT);
                    p.string(json.text());
                });
                self.closing = true;
            }
            Reply::LoginSuccess => {
                out.packet(false, |p| {
                    p.varint(login::clientbound::LOGIN_COMPRESSION);
                    p.varint(COMPRESSION_THRESHOLD as i32);
                });
                self.compressed = true;
                out.packet(true, |p| {
                    p.varint(login::clientbound::LOGIN_FINISHED);
                    p.put(&self.uuid);
                    p.string(self.name.as_str());
                    p.varint(0); // no properties, such as a skin
                    p.put(&self.uuid); // identifies the session
                });
            }
            Reply::Join | Reply::Configuration | Reply::Recipes => unreachable!("handled before"),
        }
    }
}

/// Everything the client needs before the first chunk.
fn write_join<F>(slot: usize, game: &Game<F>, out: &mut Writer) {
    let Some(player) = &game.players[slot] else {
        return;
    };
    use packet::play::clientbound::*;
    out.packet(true, |p| {
        p.varint(LOGIN);
        p.i32(player.id);
        p.bool(false); // hardcore
        p.varint(1);
        p.string(OVERWORLD); // all dimensions
        p.varint(MAX_PLAYERS as i32);
        p.varint(VIEW_DISTANCE);
        p.varint(VIEW_DISTANCE); // simulation distance
        p.bool(false); // reduced debug info
        p.bool(true); // respawn screen
        p.bool(false); // limited crafting
        write_spawn(p, player.mode);
        p.bool(false); // online mode
        p.bool(false); // enforces secure chat
    });
    if player.flying {
        const INVULNERABLE: u8 = 1;
        const FLYING: u8 = 2;
        const CAN_FLY: u8 = 4;
        const CREATIVE: u8 = 8;
        out.packet(true, |p| {
            p.varint(PLAYER_ABILITIES);
            p.u8(INVULNERABLE | FLYING | CAN_FLY | CREATIVE);
            p.f32(0.05); // normal speed of flying
            p.f32(0.1); // and of walking
        });
    }
    list_player(out, player);
    out.packet(true, |p| game.clock.tell(p));
    game.clock.weather.tell(out);
    out.packet(true, |p| game.clock.tell_difficulty(p));
    write_commands(out);
    write_position(player, 1, true, out);
    wait_for_chunks(out);
}

const OVERWORLD: &str = "minecraft:overworld";

/// Writes what the client needs to know about the world a player appears in.
fn write_spawn(p: &mut Writer, mode: Mode) {
    p.varint(registry::DIMENSION_OVERWORLD);
    p.string(OVERWORLD); // this dimension
    p.i64(0); // hashed seed
    p.varint(mode.number());
    p.varint(0); // no previous game mode
    p.bool(false); // debug world
    p.bool(false); // flat world
    p.bool(false); // no death location
    p.varint(0); // portal cooldown
    p.varint(63); // sea level
}

/// Moves the client's player. The client confirms this with the number.
fn write_position(player: &Player, number: i32, has_turned: bool, out: &mut Writer) {
    use packet::play::clientbound::*;
    out.packet(true, |p| {
        p.varint(PLAYER_POSITION);
        p.varint(number);
        player.at.iter().for_each(|&c| p.f64(c));
        for _ in 0..3 {
            p.f64(0.0); // velocity
        }
        // These bits say that the client adds the direction to its own.
        const RELATIVE: i32 = 1 << 3 | 1 << 4;
        let [yaw, pitch] = match has_turned {
            true => [player.yaw, player.pitch],
            false => [0.0; 2],
        };
        p.f32(yaw);
        p.f32(pitch);
        p.i32(if has_turned { 0 } else { RELATIVE });
    });
}

/// Reads how far above the feet of something a player touches it. Packets have this as a direction
/// in three parts of 15 bits each, and how long it is.
fn read_height(packet: &mut Reader) -> Option<f32> {
    const PART: u32 = (1 << 15) - 1;
    const MORE: u8 = 4;
    let low = packet.u8()?;
    if low == 0 {
        return Some(0.0);
    }
    packet.u8()?; // it belongs to the first part
    let high = packet.i32()? as u32;
    let mut length = i64::from(low & 3);
    if low & MORE != 0 {
        length |= i64::from(packet.varint()? as u32) << 2;
    }
    // The second part begins at bit 18, and these are the bits from 16 on.
    let part = (high >> 2 & PART).min(PART - 1);
    Some((part as f32 * 2.0 / (PART - 1) as f32 - 1.0) * length as f32)
}

/// Reads where something is. `Some(None)` if it is nowhere.
fn read_place(packet: &mut Reader) -> Option<Option<[f64; 3]>> {
    let at = [packet.f64()?, packet.f64()?, packet.f64()?];
    let is_somewhere = !at.iter().any(|c| c.is_nan());
    Some(is_somewhere.then(|| at.map(|c| c.clamp(-WORLD_LIMIT, WORLD_LIMIT))))
}

/// Lets the client show the world as soon as it knows the chunks around its player.
fn wait_for_chunks(out: &mut Writer) {
    use packet::play::clientbound::*;
    out.packet(true, |p| {
        const START_WAITING_FOR_CHUNKS: u8 = 13;
        p.varint(GAME_EVENT);
        p.u8(START_WAITING_FOR_CHUNKS);
        p.f32(0.0);
    });
}

impl Shown {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            dead: false,
            health: None,
            experience: Experience::default(),
            effects: Effects::default(),
            gold: 0.0,
            pace_on_foot: [0; 2],
            charms: Charms::default(),
            air: MAX_AIR,
            looks: 0,
            uses: 0,
            asleep: false,
            armour: 0,
            pace: PACE,
        }
    }
}

impl Play {
    fn new<F>(slot: usize, news: u32, game: &mut Game<F>) -> Self {
        let mut player = game.players[slot].as_mut();
        if let Some(player) = &mut player {
            player.inventory.tell_new();
        }
        let [x, _, z] = player.as_ref().map_or([0.0; 3], |player| player.at);
        Self {
            slot,
            id: player.as_ref().map_or(0, |player| player.id),
            placed: false,
            chunks: Chunks::around(chunk_of(x), chunk_of(z)),
            feats: Notebook::default(),
            book: Some(0),
            last_keep_alive: None,
            news,
            others: Others::new(),
            next_look: 0,
            done: None,
            new_selection: player.as_ref().is_some_and(|p| p.inventory.selected() != 0),
            ghost: None,
            failed: None,
            items: Items::new(),
            orbs: KnownOrbs::new(),
            falling: KnownFalling::new(),
            mobs: KnownMobs::new(),
            shots: KnownShots::new(),
            boats: KnownBoats::new(),
            ornaments: KnownOrnaments::new(),
            shown: Shown::new(player.map_or(Mode::Creative, |player| player.mode)),
            respawned: false,
            teleports: 1,
            window: OpenWindow::default(),
            updates: [0; 2],
            emptied: None,
        }
    }

    /// Whether the place in the game still belongs to this connection.
    fn is_current<F>(&self, game: &Game<F>) -> bool {
        let player = game.players[self.slot].as_ref();
        player.is_some_and(|player| player.id == self.id)
    }

    fn handle<F: Flash>(&mut self, id: i32, packet: Reader, game: &mut Game<F>) -> Option<()> {
        if !self.is_current(game) {
            return Some(());
        }
        self.act(id, packet, game)
    }

    fn act<F: Flash>(&mut self, id: i32, mut packet: Reader, game: &mut Game<F>) -> Option<()> {
        use packet::play::serverbound::*;
        const SNEAK_KEY: u8 = 0x20;
        let player = game.players[self.slot].as_mut()?;
        let creative = player.mode == Mode::Creative;
        if player.death.is_some() && !matches!(id, CHAT | CHAT_COMMAND | CLIENT_COMMAND) {
            return Some(());
        }
        match id {
            ACCEPT_TELEPORTATION => self.placed = packet.varint()? == self.teleports,
            MOVE_PLAYER_POS | MOVE_PLAYER_POS_ROT | MOVE_PLAYER_ROT | MOVE_PLAYER_STATUS_ONLY
                if self.placed && !player.has_moved && player.sleeping.is_none() =>
            {
                let mut new_place = None;
                if matches!(id, MOVE_PLAYER_POS | MOVE_PLAYER_POS_ROT) {
                    let Some(at) = read_place(&mut packet)? else {
                        return Some(());
                    };
                    // A player in a boat or on a horse moves along with it.
                    if player.seat.is_none() {
                        new_place = Some(at);
                        self.chunks.target = (chunk_of(at[0]), chunk_of(at[2]));
                    }
                }
                if matches!(id, MOVE_PLAYER_ROT | MOVE_PLAYER_POS_ROT) {
                    player.look(packet.f32()?, packet.f32()?);
                }
                const ON_GROUND: u8 = 1;
                let on_ground = packet.u8()? & ON_GROUND != 0;
                if let Err(failed) = game.move_to(self.slot, new_place, on_ground) {
                    self.failed = Some(failed);
                }
            }
            MOVE_VEHICLE if player.seat.is_some() => {
                let at = read_place(&mut packet)?;
                let (yaw, _pitch, on_ground) = (packet.f32()?, packet.f32()?, packet.u8()? != 0);
                if let Some(at) = at.filter(|_| yaw.is_finite()) {
                    game.steer(self.slot, at, yaw);
                    let result = game.lead(self.slot, at, yaw, on_ground);
                    self.failed = result.err().or(self.failed.take());
                }
            }
            PADDLE_BOAT => {
                let mut moves = || Some(packet.u8()? != 0);
                game.paddle(self.slot, [moves()?, moves()?]);
            }
            PLAYER_LOADED => player.has_loaded(game.ticks),
            PLAYER_ABILITIES => player.flying = creative && packet.u8()? & 2 != 0,
            PLAYER_COMMAND => {
                packet.varint()?; // the player
                match packet.varint()? {
                    0 => {
                        let result = game.get_up(self.slot);
                        self.failed = result.err().or(self.failed.take());
                    }
                    1 => player.sprinting = true,
                    2 => player.sprinting = false,
                    3 => game.leap(self.slot),
                    5 => {
                        let result = game.open_own_tack(self.slot);
                        self.failed = result.err().or(self.failed.take());
                    }
                    _ => {}
                }
            }
            PLAYER_INPUT => {
                player.sneaking = packet.u8()? & SNEAK_KEY != 0;
                if player.sneaking && player.seat.is_some() {
                    game.get_off(self.slot);
                }
            }
            CHUNK_BATCH_RECEIVED => {
                self.chunks.unconfirmed = self.chunks.unconfirmed.saturating_sub(1);
                self.chunks.max_unconfirmed = MAX_BATCHES;
            }
            PLAYER_ACTION => {
                const START_DIGGING: i32 = 0;
                const STOP_DIGGING: i32 = 2;
                const FINISH_DIGGING: i32 = 3;
                const DROP_ALL: i32 = 4;
                const DROP_ONE: i32 = 5;
                const STOP_USING: i32 = 6;
                const SWAP_HANDS: i32 = 7;
                const STAB: i32 = 8;
                let action = packet.varint()?;
                let at = unpack(packet.i64()?);
                packet.u8()?; // the side
                let number = packet.varint()?;
                match action {
                    START_DIGGING => {
                        let result = game.dig(self.slot, at);
                        self.finish(result, number);
                    }
                    FINISH_DIGGING => {
                        let result = game.finish_digging(self.slot, at);
                        self.finish(result, number);
                    }
                    STOP_DIGGING => game.stop_digging(self.slot),
                    DROP_ALL | DROP_ONE => game.with_inventory(self.slot, |inventory, thrown| {
                        thrown(inventory.drop_held(action == DROP_ALL));
                    }),
                    STOP_USING => game.stop_using(self.slot),
                    SWAP_HANDS => player.inventory.swap_hands(),
                    STAB => {
                        let result = game.stab(self.slot);
                        self.failed = result.err().or(self.failed.take());
                    }
                    _ => {}
                }
            }
            USE_ITEM_ON => {
                let other_hand = packet.varint()? != 0;
                let at = unpack(packet.i64()?);
                let face = Direction::new(packet.varint()?)?;
                let cursor = [packet.f32()?, packet.f32()?, packet.f32()?];
                packet.take(2)?; // inside a block, at the world border
                let number = packet.varint()?;
                let result = game.click(self.slot, other_hand, at, face, cursor);
                let player = game.players[self.slot].as_mut()?;
                self.emptied = core::mem::take(&mut player.has_poured).then_some(number);
                self.finish(result, number);
            }
            USE_ITEM => {
                let other_hand = packet.varint()? != 0;
                let number = packet.varint()?;
                player.look(packet.f32()?, packet.f32()?);
                let result = match self.emptied.take() {
                    Some(emptied) if emptied.wrapping_add(1) == number => Ok(()),
                    _ => game.use_item(self.slot, other_hand),
                };
                self.finish(result, number);
            }
            SIGN_UPDATE => {
                const FRONT: i32 = 1;
                let at = unpack(packet.i64()?);
                let mut lines = [""; 4];
                for line in &mut lines {
                    *line = packet.string()?;
                }
                let front = packet.varint()? == FRONT;
                let result = game.finish_sign(self.slot, (at, front), lines.into_iter());
                self.failed = result.err().or(self.failed.take());
            }
            CONTAINER_CLICK => self.click(packet, game)?,
            CONTAINER_BUTTON_CLICK => {
                let (window, button) = (packet.varint()?, packet.varint()?);
                if window == self.window.number
                    && !player.has_new_window
                    && let Ok(choice) = usize::try_from(button)
                {
                    let result = game.choose(self.slot, choice);
                    self.failed = result.err().or(self.failed.take());
                }
            }
            RENAME_ITEM => game.rename(self.slot, packet.string()?),
            PLACE_RECIPE => {
                let (window, number) = (packet.varint()?, packet.varint()?);
                let all = packet.u8()? != 0;
                let is_open = match player.inventory.window {
                    Window::Own => window == 0,
                    _ => window == self.window.number && !player.has_new_window,
                };
                if let Some(recipe) = usize::try_from(number).ok().and_then(Recipe::get)
                    && is_open
                    && player.death.is_none()
                    && !game.lay_out(self.slot, &recipe, all)
                {
                    self.ghost = Some((window, recipe.number));
                }
            }
            CONTAINER_CLOSE => {
                self.window.number = 0;
                if let Err(failed) = game.close(self.slot) {
                    self.failed = Some(failed);
                }
            }
            CLIENT_COMMAND => {
                const RESPAWN: i32 = 0;
                if packet.varint()? == RESPAWN && game.respawn(self.slot) {
                    let [x, _, z] = game.players[self.slot].as_ref()?.at;
                    self.chunks.target = (chunk_of(x), chunk_of(z));
                    self.respawned = true;
                    self.placed = false;
                }
            }
            CHAT_COMMAND => {
                let result = commands::run(game, self.slot, packet.string()?);
                self.failed = result.err().or(self.failed.take());
            }
            SET_CARRIED_ITEM => player.inventory.select(packet.i16()?.into()),
            SET_CREATIVE_MODE_SLOT if creative => {
                let slot = packet.i16()?;
                let (stack, extra) = read_stack(&mut packet)?;
                let stack = match game.world.edits.with_extra(stack, &extra) {
                    Ok(special) => special.unwrap_or(stack),
                    Err(failed) => {
                        self.failed = Some(failed);
                        stack
                    }
                };
                if slot >= 0 {
                    player.inventory.set(slot.into(), stack);
                } else {
                    game.with_inventory(self.slot, |_, thrown| thrown(stack));
                }
            }
            PICK_ITEM_FROM_BLOCK => {
                use crate::blocks::Blocks as _;
                let at = unpack(packet.i64()?);
                if let Some(item) = item_for(game.world.block(at)) {
                    player.inventory.pick(item, creative);
                    self.new_selection = true;
                }
            }
            ATTACK => {
                let result = game.attack(self.slot, packet.varint()?);
                self.failed = result.err().or(self.failed.take());
            }
            INTERACT => {
                let entity = packet.varint()?;
                let other_hand = packet.varint()? != 0;
                let result = match game.ornament_within_reach(self.slot, entity) {
                    Some(place) => {
                        let height = read_height(&mut packet)?;
                        game.touch(self.slot, other_hand, place, height)
                    }
                    None => game.interact(self.slot, entity, other_hand),
                };
                self.failed = result.err().or(self.failed.take());
            }
            PICK_ITEM_FROM_ENTITY => {
                let entity = packet.varint()?;
                let ornament = game.copy_of_ornament(entity);
                let entity = u16::try_from(entity).ok()?;
                let boat = game.boats.place_of(entity);
                let boat = boat.and_then(|place| game.boats.list()[place]);
                let egg = game.mobs.get(entity).map(|mob| mob.species.egg());
                let item = egg.or(boat.map(|boat| boat.item())).or(ornament);
                let player = &mut game.players[self.slot];
                if let (Some(item), Some(player)) = (item, player) {
                    player.inventory.pick(item.into(), creative);
                    self.new_selection = true;
                }
            }
            PUNCH => {
                player.has_swung(game.ticks);
                game.swing(self.id, Some(self.slot));
            }
            CHAT => {
                let name = player.name;
                let message = packet.string()?;
                if message.chars().count() <= 256 {
                    game.say(&["<", name.as_str(), "> ", message]);
                }
            }
            _ => {}
        }
        Some(())
    }

    /// Handles a click in the inventory or an open window.
    fn click<F: Flash>(&mut self, mut packet: Reader, game: &mut Game<F>) -> Option<()> {
        const BESIDE: i16 = -999;
        let container = packet.varint()?;
        let update = packet.varint()?;
        let slot = packet.i16()?;
        let button = packet.u8()?;
        let mode = packet.varint()?;
        let click = Click::new(mode, button.into());
        let player = game.players[self.slot].as_ref()?;
        let window = player.inventory.window;
        let is_open = match window {
            Window::Own => container == 0,
            _ => container != 0 && container == self.window.number && !player.has_new_window,
        };
        if !is_open || player.death.is_some() {
            return Some(());
        }
        if let Some(click) = click
            && (slot >= 0 || slot == BESIDE)
        {
            let result = game.click_slot(self.slot, usize::try_from(slot).ok(), click);
            self.failed = result.err().or(self.failed.take());
        }
        // The client has guessed what changed. Only what it got wrong has to be sent.
        let inventory = &mut game.players[self.slot].as_mut()?.inventory;
        let is_current = update == self.updates[usize::from(window != Window::Own)];
        for _ in 0..packet.varint()? {
            let slot = packet.i16()?;
            let guess = Guess::read(&mut packet)?;
            let place = usize::try_from(slot)
                .ok()
                .and_then(|slot| window.place(slot));
            if let Some(place) = place {
                guess.compare(inventory, place);
            }
        }
        Guess::read(&mut packet)?.compare(inventory, CURSOR);
        if !is_current {
            // It didn't know the latest changes, so nobody knows what it shows now.
            inventory.tell_all();
        }
        Some(())
    }

    /// Remembers to confirm an action, once everything it changed has been sent.
    fn finish(&mut self, result: Result<(), Failed>, action: i32) {
        self.done = self.done.max(Some(action));
        if let Err(failed) = result {
            self.failed = Some(failed);
        }
    }

    /// Writes everything except chunks.
    fn send<F: Flash>(&mut self, now: u64, game: &mut Game<F>, out: &mut Writer) {
        use packet::play::clientbound::*;
        // The first one waits a full interval too. The client answers these right away, even in the
        // moment after joining when it can't send yet, and then it gives up the connection.
        let last = *self.last_keep_alive.get_or_insert(now);
        if now >= last + KEEP_ALIVE_MS {
            self.last_keep_alive = Some(now);
            out.packet(true, |p| {
                p.varint(KEEP_ALIVE);
                p.i64(now as i64);
            });
        }
        if game.news.read(&mut self.news, self.slot, out).is_err() {
            // Some blocks may have changed, so everything has to be sent again.
            self.news = game.news.now();
            self.chunks.sent = Square::default();
        }
        if self.news == game.news.now()
            && let Some(action) = self.done.take()
        {
            // The client now replaces its own guess with what the server sent.
            out.packet(true, |p| {
                p.varint(BLOCK_CHANGED_ACK);
                p.varint(action);
            });
        }
        if let Some(failed) = self.failed.take() {
            let reason = match failed {
                Failed::Full => "There is no space left to save changes",
                Failed::Broken => "The change could not be saved",
            };
            out.packet(true, |p| chat_message(p, &[reason]));
        }
        if let Some(player) = &game.players[self.slot]
            && player.seat.is_some()
        {
            self.chunks.target = (chunk_of(player.at[0]), chunk_of(player.at[2]));
        }
        let (x, z) = self.chunks.target;
        let is_visible = |at: Pos| {
            let (dx, dz) = ((at.x >> 4) - x, (at.z >> 4) - z);
            dx.abs().max(dz.abs()) <= VIEW_DISTANCE
        };
        let (ornaments, edits) = (&*game.ornaments, &mut game.world.edits);
        let result = self.ornaments.send(ornaments, edits, is_visible, out);
        self.failed = result.err().or(self.failed.take());
        let (slot, players, others) = (self.slot, &*game.players, &self.others);
        let knows_seats = (self.boats).send(slot, players, others, game.boats, is_visible, out)
            & (self.mobs).send_riders(slot, players, others, game.mobs, out);
        if let Some(player) = &mut game.players[self.slot] {
            if let Some(hint) = player.hint.take() {
                out.packet(true, |p| chat_message(p, &[hint]));
            }
            if let Some(notice) = player.notice.take() {
                out.packet(true, |p| {
                    p.varint(SYSTEM_CHAT);
                    p.translated(&["block.minecraft.bed.", notice], &[]);
                    p.bool(true); // above the hotbar
                });
            }
            if core::mem::take(&mut player.has_new_home) {
                out.packet(true, |p| {
                    p.varint(SYSTEM_CHAT);
                    p.translated(&["block.minecraft.set_spawn"], &[]);
                    p.bool(false); // not above the hotbar
                });
            }
            if core::mem::take(&mut player.has_lost_home) {
                out.packet(true, |p| {
                    const HAS_NO_HOME: u8 = 0;
                    p.varint(GAME_EVENT);
                    p.u8(HAS_NO_HOME);
                    p.f32(0.0);
                });
            }
            // The client has to know the sign first.
            if let (true, None, Some((at, front))) =
                (player.has_new_sign, self.done, player.writing)
            {
                player.has_new_sign = false;
                out.packet(true, |p| {
                    p.varint(OPEN_SIGN_EDITOR);
                    p.i64(pack(at));
                    p.varint(front.into());
                });
            }
            if core::mem::take(&mut self.respawned) {
                self.respawn(player, out);
            } else if knows_seats && core::mem::take(&mut player.has_moved) {
                // Clients ignore this as long as they think that their player sits on something.
                self.chunks.target = (chunk_of(player.at[0]), chunk_of(player.at[2]));
                self.placed = false;
                self.teleports += 1;
                let has_turned = core::mem::take(&mut player.has_turned);
                write_position(player, self.teleports, has_turned, out);
            }
            self.show_body(player, &mut game.world.edits, out);
            self.show_window(player, out);
            self.show_inventory(&mut player.inventory, &mut game.world.edits, out);
            let opened = player.opened.as_ref();
            if let Some(progress) = opened.and_then(|opened| game.containers.progress(opened)) {
                self.window.show_progress(progress, out);
            } else {
                self.window.show_offers(player, out);
            }
            self.falling.send(&player.at, &game.falling, out);
            let (own, others) = (player.id, &self.others);
            let knows = |id: u16| own == id.into() || others.sees(id.into());
            self.shots.send(&player.at, game.shots, knows, out);
        }
        if now >= self.next_look && out.space() >= 1024 {
            self.next_look = now + LOOK_MS;
            let (x, z) = self.chunks.target;
            let is_visible = |at: &[f64; 3]| {
                let (dx, dz) = (chunk_of(at[0]) - x, chunk_of(at[2]) - z);
                dx.abs().max(dz.abs()) <= VIEW_DISTANCE
            };
            let has_bar = game.clock.locator_bar;
            (self.others).send(self.slot, game.players, is_visible, has_bar, out);
            let is_visible = |at: Pos| {
                let (dx, dz) = ((at.x >> 4) - x, (at.z >> 4) - z);
                dx.abs().max(dz.abs()) <= VIEW_DISTANCE
            };
            if let Some(player) = &game.players[self.slot] {
                let viewer = Viewer {
                    mark: mark(&player.name),
                    uuid: player.uuid,
                };
                let (players, ornaments) = (&*game.players, &*game.ornaments);
                let edits = &mut game.world.edits;
                let show_tag = |mob: &Mob, is_new: bool, out: &mut Writer| {
                    let holder = holder_of(mob, players, ornaments);
                    others::show_tag(mob, is_new, holder, edits, out);
                };
                (self.mobs).send(game.mobs, &viewer, is_visible, show_tag, out);
                self.items.send(&player.at, game.pile, out);
                self.orbs.send(&player.at, game.orbs, out);
            }
        }
        // These are long, and everything else is more urgent.
        if let Some(player) = &game.players[self.slot]
            && self.book.is_none()
        {
            self.feats.send(player.feats, out);
        }
    }

    /// Lets the client's player come back to life.
    fn respawn(&mut self, player: &mut Player, out: &mut Writer) {
        out.packet(true, |p| {
            p.varint(packet::play::clientbound::RESPAWN);
            write_spawn(p, player.mode);
            p.u8(0); // keeps nothing of the old player
        });
        player.has_moved = false;
        self.teleports += 1;
        write_position(player, self.teleports, true, out);
        wait_for_chunks(out);
        self.shown = Shown::new(player.mode);
        player.inventory.tell_new();
        self.new_selection = player.inventory.selected() != 0;
        self.updates = [0; 2];
        self.window.number = 0;
    }

    /// Tells the client what changed about its player.
    fn show_body<F: Flash>(&mut self, player: &mut Player, edits: &mut Edits<F>, out: &mut Writer) {
        use packet::play::clientbound::*;
        let shown = &mut self.shown;
        if shown.mode != player.mode {
            shown.mode = player.mode;
            out.packet(true, |p| {
                const CHANGE_MODE: u8 = 3;
                p.varint(GAME_EVENT);
                p.u8(CHANGE_MODE);
                p.f32(player.mode.number() as f32);
            });
        }
        if let (Some(death), false) = (&player.death, shown.dead) {
            shown.dead = true;
            out.packet(true, |p| {
                /// The number that the client shows then.
                const SCORE: [u8; 2] = [18, 1];
                p.varint(SET_ENTITY_DATA);
                p.varint(player.id);
                p.put(&SCORE);
                p.varint(death.score as i32);
                p.u8(0xFF); // the end
            });
            let names = death.names(edits);
            out.packet(true, |p| {
                p.varint(PLAYER_COMBAT_KILL);
                p.varint(player.id);
                death.tell(Word::Name(player.name.as_str()), &names, p);
            });
        }
        if let Some(impact) = player.stance.impact.take() {
            if let Some(tilt) = impact.tilt {
                out.packet(true, |p| {
                    p.varint(HURT_ANIMATION);
                    p.varint(player.id);
                    p.f32(tilt);
                });
            }
            out.packet(true, |p| {
                p.varint(SET_ENTITY_MOTION);
                p.varint(player.id);
                write_speed(impact.speed, p);
            });
        }
        if core::mem::take(&mut player.stance.is_disarmed) {
            out.packet(true, |p| {
                p.varint(COOLDOWN);
                p.string("minecraft:shield");
                p.varint(DISARMED.into());
            });
        }
        if core::mem::take(&mut player.stance.has_thrown_pearl) {
            out.packet(true, |p| {
                p.varint(COOLDOWN);
                p.string("minecraft:ender_pearl");
                p.varint(PEARL_PAUSE.into());
            });
        }
        if core::mem::take(&mut player.stance.has_tooted) {
            out.packet(true, |p| {
                p.varint(COOLDOWN);
                p.string("minecraft:goat_horn");
                p.varint(TOOTS.into());
            });
        }
        if core::mem::take(&mut player.stance.has_hit) {
            out.packet(true, |p| {
                const HIT: u8 = 6;
                p.varint(GAME_EVENT);
                p.u8(HIT);
                p.f32(0.0);
            });
        }
        let armour = player.inventory.armour().points;
        let pace = f32::from(Item::of(player.inventory.held().item).pace) * player.haste();
        if (shown.armour, shown.pace) != (armour, pace) {
            (shown.armour, shown.pace) = (armour, pace);
            out.packet(true, |p| write_attributes(player.id, armour, pace, p));
        }
        let uses = player.use_flags();
        if shown.uses != uses {
            shown.uses = uses;
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(player.id);
                p.put(&[USES, 0, uses, 0xFF]);
            });
        }
        let asleep = player.sleeping.is_some();
        if shown.asleep != asleep {
            shown.asleep = asleep;
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(player.id);
                write_pose(player, p);
                p.u8(0xFF); // the end
            });
        }
        let has_stopped = core::mem::take(&mut player.stance.has_stopped);
        let body = &player.body;
        let health = Some((body.health, body.food, body.saturation > 0.0));
        if shown.health != health {
            shown.health = health;
            out.packet(true, |p| {
                p.varint(SET_HEALTH);
                p.f32(body.health);
                p.varint(body.food.into());
                p.f32(body.saturation);
            });
        }
        if shown.experience != player.experience {
            shown.experience = player.experience;
            out.packet(true, |p| {
                p.varint(SET_EXPERIENCE);
                p.f32(player.experience.progress);
                p.varint(player.experience.level.into());
                p.varint(player.experience.total as i32);
            });
        }
        const KNOWN: u8 = 1 << 1 | 1 << 3; // the client decides whether it sneaks or runs
        let looks = player.flags() & !KNOWN;
        if has_stopped || (shown.air, shown.looks) != (body.air, looks) {
            (shown.air, shown.looks) = (body.air, looks);
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(player.id);
                p.put(&[0, 0, player.flags()]);
                p.put(&[1, 1]);
                p.varint(body.air.into());
                p.u8(0xFF); // the end
            });
        }
        let has_same = (shown.effects, shown.charms) == (player.effects, player.charms);
        if !has_same || shown.gold != body.gold {
            shown.show_effects(player, out);
        }
        if core::mem::take(&mut player.has_eaten) {
            out.packet(true, |p| {
                const HAS_EATEN: u8 = 9;
                p.varint(ENTITY_EVENT);
                p.i32(player.id);
                p.u8(HAS_EATEN);
            });
        }
    }

    /// Opens or closes the client's window.
    fn show_window(&mut self, player: &mut Player, out: &mut Writer) {
        use packet::play::clientbound::*;
        let is_new = core::mem::take(&mut player.has_new_window);
        if let Some(horse) = player.grooms {
            if is_new {
                let number = self.window.open();
                self.updates[1] = 0;
                out.packet(true, |p| {
                    p.varint(MOUNT_SCREEN_OPEN);
                    p.varint(number);
                    p.varint(0); // no columns for a chest
                    p.i32(horse.into());
                });
            }
        } else if is_new && let Some(opened) = &player.opened {
            let number = self.window.open();
            self.updates[1] = 0;
            let (menu, title) = opened.screen();
            out.packet(true, |p| {
                p.varint(OPEN_SCREEN);
                p.varint(number);
                p.varint(menu);
                p.translated(&[title], &[]);
            });
        } else if player.opened.is_none() && self.window.number != 0 {
            out.packet(true, |p| {
                p.varint(CONTAINER_CLOSE);
                p.varint(self.window.number);
            });
            self.window.number = 0;
        }
    }

    /// Tells the client what changed in its inventory.
    fn show_inventory<F: Flash>(
        &mut self,
        inventory: &mut Inventory,
        edits: &mut Edits<F>,
        out: &mut Writer,
    ) {
        use packet::play::clientbound::*;
        /// Much more than one place needs, so that something fits behind them too.
        const SPACE: usize = 1024;
        let window = inventory.window;
        if core::mem::take(&mut self.new_selection) {
            out.packet(true, |p| {
                p.varint(SET_HELD_SLOT);
                p.varint(inventory.selected().into());
            });
        }
        let mut new = core::mem::take(&mut inventory.news);
        while new != 0 {
            if out.space() < SPACE {
                inventory.news = new; // the rest follows right after this
                return;
            }
            let place = new.trailing_zeros() as usize;
            new &= new - 1;
            let stack = inventory.get(place);
            let extra = match place == RESULT && inventory.is_preview() {
                true => tables::work(inventory, edits).map_or(Extra::default(), |work| work.extra),
                false => edits.extra(stack),
            };
            // What the open window doesn't show is still in the inventory.
            let (window, slot) = match window.slot(place) {
                Some(slot) => (window, slot),
                None if place < SLOTS => (Window::Own, place),
                None if place == CURSOR => {
                    out.packet(true, |p| {
                        p.varint(SET_CURSOR_ITEM);
                        stack.write_with(&extra, p);
                    });
                    continue;
                }
                None => continue,
            };
            let (number, update) = match window {
                Window::Own => (0, &mut self.updates[0]),
                _ => (self.window.number, &mut self.updates[1]),
            };
            *update = (*update + 1) & 0x7FFF;
            out.packet(true, |p| {
                p.varint(CONTAINER_SET_SLOT);
                p.varint(number);
                p.varint(*update);
                p.i16(slot as i16);
                stack.write_with(&extra, p);
            });
        }
        // Clients forget it as soon as something in the grid changes.
        if let Some((number, recipe)) = self.ghost.take()
            && let Some(recipe) = Recipe::get(recipe)
        {
            out.packet(true, |p| {
                p.varint(PLACE_GHOST_RECIPE);
                p.varint(number);
                recipe.show(p);
            });
        }
    }
}

/// How many hits per 10 seconds are possible with the bare hand.
const PACE: f32 = 40.0;

/// Tells a client what it can't work out from the player's items on its own: how full the bar for
/// armour is, and how fast the player can hit.
fn write_attributes(id: i32, armour: u8, pace: f32, p: &mut Writer) {
    p.varint(packet::play::clientbound::UPDATE_ATTRIBUTES);
    p.varint(id);
    p.varint(2);
    p.varint(ATTRIBUTE_ARMOR);
    p.f64(armour.into());
    p.varint(0); // nothing that changes it
    p.varint(ATTRIBUTE_ATTACK_SPEED);
    // The client adds this to what it says about each weapon, so it has to be the usual number.
    p.f64(f64::from(PACE) / 10.0);
    p.varint(1);
    p.string("minecraft:base_attack_speed");
    p.f64(f64::from(pace - PACE) / 10.0);
    p.varint(0); // is added
}

impl Shown {
    /// Tells the client which effects its player has, and what enchantments change.
    #[inline(never)]
    fn show_effects(&mut self, player: &Player, out: &mut Writer) {
        use packet::play::clientbound::*;
        let new = &player.effects;
        for (old, new) in self.effects.0.iter().zip(&new.0) {
            let is_over = old.left > 0 && !player.effects.has(old.kind);
            if is_over {
                out.packet(true, |p| {
                    p.varint(REMOVE_MOB_EFFECT);
                    p.varint(player.id);
                    p.varint(old.kind.into());
                });
            }
            let is_same = (old.kind, old.level) == (new.kind, new.level) && old.left >= new.left;
            if new.left > 0 && !is_same {
                out.packet(true, |p| {
                    const SHOWN: u8 = 1 << 1 | 1 << 2;
                    p.varint(UPDATE_MOB_EFFECT);
                    p.varint(player.id);
                    p.varint(new.kind.into());
                    p.varint(i32::from(new.level) - 1);
                    p.varint(new.left.into());
                    p.u8(SHOWN);
                });
            }
        }
        self.effects = *new;
        if self.gold != player.body.gold {
            self.gold = player.body.gold;
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(player.id);
                p.put(&[17, 3]);
                p.f32(self.gold);
                p.u8(0xFF); // the end
            });
        }
        let pace = [effect::SPEED, effect::SLOWNESS].map(|kind| new.level(kind));
        let haste = player.charms.haste();
        if (self.pace_on_foot, self.charms.haste()) != (pace, haste) {
            self.pace_on_foot = pace;
            out.packet(true, |p| {
                p.varint(UPDATE_ATTRIBUTES);
                p.varint(player.id);
                p.varint(1);
                write_pace(pace, haste, player.sprinting, p);
            });
        }
        // What the client works out on its own.
        let all = [&self.charms, &player.charms].map(|all| {
            let is_free = u8::from(all.is_on_souls);
            let (mines, dives) = (all.efficiency, all.aqua_affinity);
            [mines, dives, all.depth_strider, all.swift_sneak, is_free]
        });
        if all[0] != all[1] {
            out.packet(true, |p| write_charms(player.id, all[1], p));
        }
        self.charms = player.charms;
    }
}

/// Tells a client how fast its player walks and runs.
fn write_pace([speed, slowness]: [u8; 2], haste: f64, is_running: bool, p: &mut Writer) {
    /// The client multiplies the speed with 1 more than this, one after the other.
    const MULTIPLIED: i32 = 2;
    // This replaces what the client knows, so running has to be there as well.
    let changes = [
        ("minecraft:sprinting", 0.3 * f64::from(u8::from(is_running))),
        ("minecraft:effect.speed", 0.2 * f64::from(speed)),
        ("minecraft:effect.slowness", -0.15 * f64::from(slowness)),
    ];
    let changes = || changes.iter().filter(|(_, share)| *share != 0.0);
    p.varint(ATTRIBUTE_MOVEMENT_SPEED);
    p.f64(0.1 + haste);
    p.varint(changes().count() as i32);
    for (name, share) in changes() {
        p.string(name);
        p.f64(*share);
        p.varint(MULTIPLIED);
    }
}

/// Tells a client what the enchantments of its player change that it works out on its own.
fn write_charms(id: i32, [efficiency, aqua, depth, sneak, free]: [u8; 5], p: &mut Writer) {
    let level = |level: u8| f64::from(level);
    let mining = match efficiency {
        0 => 0.0,
        efficiency => level(efficiency) * level(efficiency) + 1.0,
    };
    let all = [
        (ATTRIBUTE_MINING_EFFICIENCY, mining),
        (ATTRIBUTE_SUBMERGED_MINING_SPEED, 0.2 + 0.8 * level(aqua)),
        (ATTRIBUTE_WATER_MOVEMENT_EFFICIENCY, level(depth) / 3.0),
        (ATTRIBUTE_SNEAKING_SPEED, 0.3 + 0.15 * level(sneak)),
        (ATTRIBUTE_MOVEMENT_EFFICIENCY, level(free)),
    ];
    p.varint(packet::play::clientbound::UPDATE_ATTRIBUTES);
    p.varint(id);
    p.varint(all.len() as i32);
    for (attribute, value) in all {
        p.varint(attribute);
        p.f64(value);
        p.varint(0); // nothing that changes it
    }
}

/// The window that the client shows, besides its inventory.
#[derive(Default)]
struct OpenWindow {
    /// The number clients know it by, or 0 if there is none.
    number: i32,
    last_number: i32,
    /// What the client knows about the furnace.
    progress: [u16; 10],
}

impl OpenWindow {
    /// Gives a new window a number.
    fn open(&mut self) -> i32 {
        self.last_number = self.last_number % 100 + 1;
        self.number = self.last_number;
        self.progress = [0; 10];
        self.number
    }

    /// Tells the client how a furnace is doing, but not in every tick, because it is only shown
    /// roughly.
    fn show_progress(&mut self, new: [u16; 4], out: &mut Writer) {
        const STEP: u16 = 4;
        let old = self.progress;
        let changed = |i: usize| new[i] != old[i];
        let is_old = |i: usize| new[i].abs_diff(old[i]) >= STEP || changed(i) && new[i] == 0;
        if !((0..4).any(is_old) || changed(1) || changed(3)) {
            return;
        }
        self.show_numbers(&new, out);
    }

    /// Tells the client what an anvil wants, or what an enchanting table offers.
    fn show_offers(&mut self, player: &Player, out: &mut Writer) {
        let inventory = &player.inventory;
        match inventory.window {
            Window::Anvil => self.show_numbers(&[inventory.cost], out),
            Window::Enchanting => {
                /// Stands for no enchantment.
                const NONE: u16 = u16::MAX;
                let mut numbers = [0; 10];
                // The client only needs it for the strange letters.
                numbers[3] = player.seed as u16 & !15;
                for (i, offer) in inventory.offers.iter().enumerate() {
                    let clue = offer.clue.map(|(kind, level)| (kind.into(), level.into()));
                    numbers[i] = offer.power.into();
                    (numbers[4 + i], numbers[7 + i]) = clue.unwrap_or((NONE, NONE));
                }
                self.show_numbers(&numbers, out);
            }
            _ => {}
        }
    }

    /// Sends those numbers of the window that have changed.
    fn show_numbers(&mut self, new: &[u16], out: &mut Writer) {
        for (i, (new, old)) in new.iter().zip(&mut self.progress).enumerate() {
            if new == old {
                continue;
            }
            *old = *new;
            out.packet(true, |p| {
                p.varint(packet::play::clientbound::CONTAINER_SET_DATA);
                p.varint(self.number);
                p.i16(i as i16);
                p.i16(*new as i16);
            });
        }
    }
}

/// Reads a stack that a player in creative mode has made up, and what is special about it. Much of
/// what clients can say about it is ignored.
fn read_stack(packet: &mut Reader) -> Option<(Stack, Extra)> {
    let count = packet.varint()?;
    let mut extra = Extra::default();
    if count <= 0 {
        return Some((Stack::default(), extra));
    }
    let mut stack = Stack::new(packet.varint()?, count);
    let added = packet.varint()?;
    packet.varint()?; // how many are removed
    for _ in 0..added {
        let kind = packet.varint()?;
        let size = usize::try_from(packet.varint()?).ok()?;
        let mut value = Reader(packet.take(size)?);
        let damage = match kind {
            registry::COMPONENT_DAMAGE if !holds_potion(stack.item) => value.varint(),
            registry::COMPONENT_INSTRUMENT if stack.item == item::GOAT_HORN => value.varint(),
            registry::COMPONENT_PAINTING if stack.item == item::PAINTING => value.varint(),
            registry::COMPONENT_POTION_CONTENTS if holds_potion(stack.item) => {
                read_potion(&mut value).map(i32::from)
            }
            _ => {
                extras::read(kind, &mut value, &mut extra)?;
                continue;
            }
        };
        let most = most_damage(stack.item);
        stack.damage = damage.unwrap_or(0).clamp(0, most.into()) as u16;
    }
    if stack.item != item::CROSSBOW {
        extra.loaded = 0;
    }
    Some((stack, extra))
}

/// What the client expects to be in a slot after a click.
struct Guess {
    item: i32,
    count: i32,
    is_damaged: bool,
    is_special: bool,
}

impl Guess {
    fn read(packet: &mut Reader) -> Option<Self> {
        let mut guess = Self {
            item: 0,
            count: 0,
            is_damaged: false,
            is_special: false,
        };
        if packet.u8()? == 0 {
            return Some(guess);
        }
        guess.item = packet.varint()?;
        guess.count = packet.varint()?;
        for _ in 0..packet.varint()? {
            // The value is only there as a checksum. The kind is enough, because clicks don't change
            // the damage of anything.
            let kind = packet.varint()?;
            let is_damage = matches!(
                kind,
                registry::COMPONENT_DAMAGE
                    | registry::COMPONENT_INSTRUMENT
                    | registry::COMPONENT_PAINTING
                    | registry::COMPONENT_POTION_CONTENTS
            );
            guess.is_damaged |= is_damage;
            guess.is_special |= !is_damage;
            packet.i32()?;
        }
        for _ in 0..packet.varint()? {
            packet.varint()?;
        }
        Some(guess)
    }

    /// Notes whether the client has to be told what is really there.
    fn compare(&self, inventory: &mut Inventory, place: usize) {
        let stack = inventory.get(place);
        let is_right = (self.item, self.count) == (stack.item.into(), stack.count.into())
            && self.is_damaged == (stack.damage > 0)
            && self.is_special == (stack.extra > 0);
        if is_right {
            inventory.news &= !(1 << place);
        } else {
            inventory.news |= 1 << place;
        }
    }
}

/// The square of chunks around a player, and which of them the client already has.
struct Chunks {
    /// The middle of the square, as the client knows it. `None` before it has been told.
    center: Option<(i32, i32)>,
    /// The chunk the player is in.
    target: (i32, i32),
    sent: Square,
    /// Chunks in the current batch.
    batch: Option<u8>,
    /// Batches that the client has not confirmed yet.
    unconfirmed: u8,
    max_unconfirmed: u8,
    /// A chunk that was sent, if players changed something there.
    changed: Option<Changed>,
    relight: Relight,
}

/// Chunks whose light the client has to work out again.
///
/// Changes only affect the light if the client has applied the light of their chunk before, and of
/// those around it. Otherwise holes stay dark and torches don't shine.
#[derive(Default)]
struct Relight {
    /// The client may still have to apply the light of some chunks there.
    new: Square,
    /// The client has received everything there, but gets a little time.
    waiting: Square,
    ready: Square,
    next_round: u64,
}

impl Relight {
    /// Notes that a chunk was sent. This matters for its neighbours too, because light crosses
    /// borders. At the edge of the square, that has to wait until all the neighbours are there.
    fn sent(&mut self, (x, z): (i32, i32)) {
        for near_z in z - 1..=z + 1 {
            for near_x in x - 1..=x + 1 {
                if near_x.abs().max(near_z.abs()) < VIEW_DISTANCE {
                    self.new.insert((near_x, near_z));
                }
            }
        }
    }

    /// Call this only while the client has confirmed everything.
    fn pass_time(&mut self, now: u64) {
        if now >= self.next_round {
            self.next_round = now + LIGHT_MS;
            self.ready.add(&self.waiting);
            self.waiting = core::mem::take(&mut self.new);
        }
    }

    fn follow(&mut self, by: (i32, i32)) {
        for square in [&mut self.new, &mut self.waiting, &mut self.ready] {
            *square = square.moved(by);
        }
    }
}

/// What still has to be sent of the changes in a chunk.
///
/// The changes follow the chunk instead of being part of it. That way the client works out the
/// light itself, just as it does when someone builds.
struct Changed {
    chunk: (i32, i32),
    /// Whether this is only about the light.
    relight: bool,
    /// One bit for each section with changes.
    sections: u32,
    /// The first layer to send of the lowest of these sections.
    layer: usize,
    /// Whether there are signs or campfires in this section, and from which position on they still
    /// have to be sent.
    things: Option<u32>,
}

/// A set of chunks in the square around a player, as offsets from the middle.
#[derive(Default)]
struct Square([u32; ((WINDOW * WINDOW) as usize).div_ceil(32)]);

impl Square {
    /// All offsets in the square.
    fn all() -> impl Iterator<Item = (i32, i32)> {
        let side = || -VIEW_DISTANCE..=VIEW_DISTANCE;
        side().flat_map(move |z| side().map(move |x| (x, z)))
    }

    /// Where the bit for an offset is.
    fn place((x, z): (i32, i32)) -> (usize, u32) {
        let number = (z + VIEW_DISTANCE) * WINDOW + x + VIEW_DISTANCE;
        (number as usize / 32, 1 << (number % 32))
    }

    fn contains(&self, offset: (i32, i32)) -> bool {
        let (word, bit) = Self::place(offset);
        self.0[word] & bit != 0
    }

    fn insert(&mut self, offset: (i32, i32)) {
        let (word, bit) = Self::place(offset);
        self.0[word] |= bit;
    }

    /// Returns whether it was in the set.
    fn remove(&mut self, offset: (i32, i32)) -> bool {
        let (word, bit) = Self::place(offset);
        let was_there = self.0[word] & bit != 0;
        self.0[word] &= !bit;
        was_there
    }

    fn add(&mut self, other: &Self) {
        self.0.iter_mut().zip(&other.0).for_each(|(a, b)| *a |= b);
    }

    /// The same chunks after the middle has moved. Leaves out those that are now outside.
    fn moved(&self, (x, z): (i32, i32)) -> Self {
        let mut moved = Self::default();
        Self::all()
            .filter(|&offset| self.contains(offset))
            .map(|(old_x, old_z)| (old_x - x, old_z - z))
            .filter(|(x, z)| x.abs().max(z.abs()) <= VIEW_DISTANCE)
            .for_each(|offset| moved.insert(offset));
        moved
    }
}

impl Chunks {
    fn around(x: i32, z: i32) -> Self {
        Self {
            center: None,
            target: (x, z),
            sent: Square::default(),
            batch: None,
            unconfirmed: 0,
            max_unconfirmed: 1,
            changed: None,
            relight: Relight::default(),
        }
    }

    /// Moves the square to the player, and tells the client which chunks it no longer needs.
    fn follow(&mut self, out: &mut Writer) {
        use packet::play::clientbound::*;
        if self.center == Some(self.target) {
            return;
        }
        let (x, z) = self.target;
        out.packet(true, |p| {
            p.varint(SET_CHUNK_CACHE_CENTER);
            p.varint(x);
            p.varint(z);
        });
        if let Some((old_x, old_z)) = self.center {
            for (ox, oz) in Square::all().filter(|&offset| self.sent.contains(offset)) {
                let (chunk_x, chunk_z) = (old_x + ox, old_z + oz);
                if (chunk_x - x).abs().max((chunk_z - z).abs()) > VIEW_DISTANCE {
                    out.packet(true, |p| {
                        p.varint(FORGET_LEVEL_CHUNK);
                        p.i32(chunk_z); // yes, in this order
                        p.i32(chunk_x);
                    });
                }
            }
            let by = (x - old_x, z - old_z);
            self.sent = self.sent.moved(by);
            self.relight.follow(by);
        }
        self.center = Some(self.target);
    }

    /// Returns the next chunk to send, if there is one and the client is ready for it. Otherwise
    /// writes what has to come before or after chunks.
    fn send<F: Flash>(
        &mut self,
        now: u64,
        world: &mut World<F>,
        campfires: &Campfires,
        out: &mut Writer,
    ) -> Option<(i32, i32)> {
        use packet::play::clientbound::*;
        if self.changed.is_some() {
            self.send_changed(world, campfires, out);
            if !out.is_empty() {
                return None;
            }
        }
        self.follow(out);
        if !out.is_empty() || self.unconfirmed >= self.max_unconfirmed {
            return None;
        }
        let nearest = Square::all()
            .filter(|&offset| !self.sent.contains(offset))
            .min_by_key(|(x, z)| x * x + z * z);
        match (nearest, self.batch) {
            (Some(_), None) => {
                out.packet(true, |p| p.varint(CHUNK_BATCH_START));
                self.batch = Some(0);
            }
            (Some((x, z)), Some(count)) if count < MAX_BATCH => {
                let (cx, cz) = self.target;
                let chunk = (cx + x, cz + z);
                // Later changes reach the client as news.
                self.changed = Changed::find(world, chunk, false);
                self.sent.insert((x, z));
                self.relight.sent((x, z));
                self.batch = Some(count + 1);
                return Some(chunk);
            }
            (_, Some(count)) => {
                out.packet(true, |p| {
                    p.varint(CHUNK_BATCH_FINISHED);
                    p.varint(count.into());
                });
                self.batch = None;
                self.unconfirmed += 1;
            }
            (None, None) => {
                if self.unconfirmed == 0 {
                    self.relight.pass_time(now);
                }
                let (cx, cz) = self.target;
                let mut ready = Square::all().filter(|&offset| self.relight.ready.remove(offset));
                self.changed =
                    ready.find_map(|(x, z)| Changed::find(world, (cx + x, cz + z), true));
                self.send_changed(world, campfires, out);
            }
        }
        None
    }

    fn send_changed<F: Flash>(
        &mut self,
        world: &mut World<F>,
        campfires: &Campfires,
        out: &mut Writer,
    ) {
        while out.is_empty()
            && let Some(changed) = &mut self.changed
        {
            let result = match changed.things {
                Some(first) => changed.send_thing(first, world, campfires, out),
                None => changed.send(world, out),
            };
            if result.is_err() || changed.sections == 0 {
                self.changed = None;
            }
        }
    }
}

impl Changed {
    fn find<F: Flash>(world: &mut World<F>, chunk: (i32, i32), relight: bool) -> Option<Self> {
        let mut sections = 0;
        let found = world
            .edits
            .for_each(chunk, |position, _| sections |= 1 << (position / 4096));
        (found.is_ok() && sections != 0).then_some(Self {
            chunk,
            relight,
            sections,
            layer: 0,
            things: None,
        })
    }

    /// Moves on to the next section.
    fn go_on(&mut self) {
        self.sections &= self.sections - 1;
        self.layer = 0;
        self.things = None;
    }

    /// Writes what is on the next sign or campfire of a section, beginning with a position. The
    /// client forgets that whenever it gets the block itself.
    fn send_thing<F: Flash>(
        &mut self,
        first: u32,
        world: &mut World<F>,
        campfires: &Campfires,
        out: &mut Writer,
    ) -> Result<(), Failed> {
        let section = self.sections.trailing_zeros();
        let mut positions = Positions::new(section);
        let mut next: Option<(u32, u16)> = None;
        world
            .edits
            .for_each_at(self.chunk, heights(section), |position, state| {
                if positions.insert(position)
                    && position >= first
                    && next.is_none_or(|next| position < next.0)
                    && has_contents(state)
                {
                    next = Some((position, state));
                }
            })?;
        let Some((position, state)) = next else {
            self.go_on();
            return Ok(());
        };
        self.things = Some(position + 1);
        let (x, y, z) = place(self.chunk, position);
        let at = Pos { x, y, z };
        if is_sign(state) {
            let sign = Sign::load(&mut world.edits, at)?;
            out.packet(true, |p| sign.show(at, state, p));
        } else if let Some(show) = campfires.show(at) {
            out.packet(true, show);
        }
        Ok(())
    }

    /// Writes the changes in as many layers of a section as fit into one packet.
    fn send<F: Flash>(&mut self, world: &mut World<F>, out: &mut Writer) -> Result<(), Failed> {
        // The client only works out the light for blocks that really change. So they turn into others
        // first, two because some let just as much light through as one of these, or shine just as
        // bright. Nobody sees that, because it is all in one packet.
        let detour: &[u16] = if self.relight {
            &[GLOWSTONE, STONE]
        } else {
            &[]
        };
        let steps = detour.len() + 1;
        // Each one takes up to 4 bytes.
        let most = (SEND_BUFFER - 32) / 4 / steps;
        let section = self.sections.trailing_zeros();
        let first = self.layer;

        // Only the newest change at each position counts, and it comes first.
        let mut positions = Positions::new(section);
        let layer = |position: u32| position as usize % 4096 / 256;
        let mut counts = [0; 16];
        let mut has_things = false;
        world
            .edits
            .for_each_at(self.chunk, heights(section), |position, state| {
                if positions.insert(position) {
                    counts[layer(position)] += 1;
                    has_things |= has_contents(state);
                }
            })?;
        let mut end = first;
        let mut count = 0;
        while end < 16 && count + counts[end] <= most {
            count += counts[end];
            end += 1;
        }

        let mut positions = Positions::new(section);
        let mut result = Ok(());
        if count > 0 {
            out.packet(true, |p| {
                p.varint(packet::play::clientbound::SECTION_BLOCKS_UPDATE);
                let bits = |value: i32, count: u32| i64::from(value) & ((1 << count) - 1);
                let y = section as i32 + (crate::terrain::MIN_Y >> 4);
                let (x, z) = self.chunk;
                p.i64(bits(x, 22) << 42 | bits(z, 22) << 20 | bits(y, 20));
                p.varint((count * steps) as i32);
                result =
                    world
                        .edits
                        .for_each_at(self.chunk, heights(section), |position, state| {
                            if positions.insert(position) && (first..end).contains(&layer(position))
                            {
                                let (x, z, y) =
                                    (position & 15, position >> 4 & 15, position >> 8 & 15);
                                for &state in detour.iter().chain([&state]) {
                                    p.varint((u32::from(state) << 12 | x << 8 | z << 4 | y) as i32);
                                }
                            }
                        });
            });
        }
        if end < 16 {
            self.layer = end;
        } else if has_things {
            self.things = Some(0);
        } else {
            self.go_on();
        }
        result
    }
}

/// Whether clients have to be told more about a block than its state.
fn has_contents(state: u16) -> bool {
    // This has to be fast, because it is about every stored change.
    let is_in = |&(first, end): &(u16, u16)| (first..end).contains(&state);
    WITH_CONTENTS.iter().any(is_in)
}

/// A set of block positions in one section of a chunk.
struct Positions {
    section: u32,
    bits: [u32; 128],
}

impl Positions {
    fn new(section: u32) -> Self {
        Self {
            section,
            bits: [0; 128],
        }
    }

    /// Returns whether the position is in the section and was not in the set before.
    fn insert(&mut self, position: u32) -> bool {
        let word = &mut self.bits[position as usize % 4096 / 32];
        let bit = 1 << (position % 32);
        let is_new = position / 4096 == self.section && *word & bit == 0;
        if is_new {
            *word |= bit;
        }
        is_new
    }
}

/// The layers of a section, counted from the bottom of the world.
fn heights(section: u32) -> RangeInclusive<i32> {
    let first = crate::terrain::MIN_Y + 16 * section as i32;
    first..=first + 15
}

/// The chunk coordinate that contains block coordinate `position`.
fn chunk_of(position: f64) -> i32 {
    let position = position.clamp(-WORLD_LIMIT, WORLD_LIMIT);
    let truncated = position as i32;
    let block = truncated - i32::from(f64::from(truncated) > position);
    block >> 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campfires::is_campfire;

    #[test]
    fn all_signs_and_campfires_have_contents() {
        for state in 0..crate::generated::ids::BLOCK_STATES as u16 {
            assert_eq!(has_contents(state), is_sign(state) || is_campfire(state));
        }
    }
}

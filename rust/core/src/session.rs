//! One client's connection, from the first byte until it leaves.
//!
//! Knows nothing about sockets. The caller passes received bytes to [`Session::receive`], and then
//! calls [`Session::send`] until it returns [`Output::Idle`].

use core::fmt::Write as _;

use crate::{
    bytes::{Put, Reader, Writer},
    chunk,
    generated::{
        CONFIGURATION,
        ids::{COMPRESSION_THRESHOLD, PROTOCOL, VERSION, packet, registry},
    },
    varint,
};

/// The buffer for [`Session::send`] must have at least this size.
pub const MIN_SEND_BUFFER: usize = 1536;
/// Longer packets are skipped. None of the ones the server needs come close.
const MAX_RECEIVED: usize = 512;
/// The protocol's own limit.
const MAX_PACKET: i32 = (1 << 21) - 1;

/// How far players see, in chunks.
const VIEW_DISTANCE: i32 = 5;
/// Chunks along each side of the square around the player.
const WINDOW: i32 = 2 * VIEW_DISTANCE + 1;
const MAX_BATCH: u8 = 16;

const KEEP_ALIVE_MS: u64 = 10_000;
/// A client that is silent for this long is gone. It must exceed [`KEEP_ALIVE_MS`].
const SILENCE_MS: u64 = 30_000;

const SPAWN: (f64, f64, f64) = (8.5, chunk::FLOOR_Y as f64, 8.5);
const ADVENTURE_MODE: i32 = 2;
const NOON: i32 = 6000;

/// What the caller has to do next.
#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    /// Send this many bytes from the start of the buffer, then call again.
    Buffer(usize),
    /// Send these bytes, then call again.
    Static(&'static [u8]),
    /// Nothing to send. Call again after receiving something, and at least once a second.
    Idle,
    /// Close the connection.
    Close,
}

/// The client broke the protocol. Close the connection.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;

/// Server-wide facts for the server list.
#[derive(Debug, Clone, Copy)]
pub struct ServerInfo {
    pub online: usize,
    pub max_players: usize,
}

pub struct Session {
    frames: Frames,
    client: Client,
}

impl Session {
    /// `id` must be unique among the players that are online.
    pub fn new(id: i32) -> Self {
        Self {
            frames: Frames::new(),
            client: Client {
                id,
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

    /// Whether the client is in the world.
    pub fn is_playing(&self) -> bool {
        matches!(self.client.state, State::Play(_))
    }

    /// The player's name, or an empty string before the login.
    pub fn name(&self) -> &str {
        self.client.name.as_str()
    }

    /// Takes any number of received bytes.
    pub fn receive(&mut self, data: &[u8]) -> Result<(), Invalid> {
        self.client.heard = true;
        self.frames.receive(data, |frame| self.client.handle(frame))
    }

    /// Produces the next bytes to send. `now` is in milliseconds since any fixed moment.
    ///
    /// `buffer` needs at least [`MIN_SEND_BUFFER`] bytes.
    pub fn send(&mut self, now: u64, info: ServerInfo, buffer: &mut [u8]) -> Output {
        let mut out = Writer::new(buffer);
        let output = self.client.send(now, info, &mut out);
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
    id: i32,
    state: State,
    /// Whether packets use the format with compression.
    compressed: bool,
    closing: bool,
    /// The answer to the client's last request. Clients wait for it before they go on.
    reply: Option<Reply>,
    heard: bool,
    last_heard: Option<u64>,
    uuid: [u8; 16],
    name: Name,
}

enum State {
    Handshake,
    Status,
    Login,
    Configuration,
    Play(Play),
}

#[derive(Clone, Copy)]
enum Reply {
    Status,
    Pong(i64),
    LoginSuccess,
    Configuration,
    Join,
    WrongVersion,
}

/// A client that is in the world.
struct Play {
    /// Whether the client has confirmed where it stands. Until then it reports old positions.
    placed: bool,
    chunks: Chunks,
    last_keep_alive: Option<u64>,
}

impl Client {
    fn handle(&mut self, mut frame: &[u8]) -> Result<(), Invalid> {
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
                    self.state = State::Play(Play {
                        placed: false,
                        chunks: Chunks::around(chunk_of(SPAWN.0), chunk_of(SPAWN.2)),
                        last_keep_alive: None,
                    });
                    self.reply = Some(Reply::Join);
                }
                Some(())
            }
            State::Play(ref mut play) => play.handle(id, packet),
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

    fn send(&mut self, now: u64, info: ServerInfo, out: &mut Writer) -> Output {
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
            Some(reply) => self.write_reply(reply, info, out),
            None => {
                if let State::Play(play) = &mut self.state {
                    play.send(now, out);
                }
            }
        }
        match out.len() {
            0 => Output::Idle,
            n => Output::Buffer(n),
        }
    }

    fn write_reply(&mut self, reply: Reply, info: ServerInfo, out: &mut Writer) {
        use packet::{login, status};
        match reply {
            Reply::Status => packet(out, false, |p| {
                let mut json = Text::default();
                let _ = write!(
                    json,
                    r#"{{"version":{{"name":"{VERSION}","protocol":{PROTOCOL}}},"players":{{"max":{},"online":{}}},"description":"Minecraft on an ESP32, written in Rust"}}"#,
                    info.max_players, info.online
                );
                p.varint(status::clientbound::STATUS_RESPONSE);
                p.string(json.as_str());
            }),
            Reply::Pong(value) => {
                packet(out, false, |p| {
                    p.varint(status::clientbound::PONG_RESPONSE);
                    p.i64(value);
                });
                self.closing = true;
            }
            Reply::WrongVersion => {
                packet(out, false, |p| {
                    let mut json = Text::default();
                    let _ = write!(
                        json,
                        r#"{{"text":"This server needs Minecraft {VERSION}"}}"#
                    );
                    p.varint(login::clientbound::LOGIN_DISCONNECT);
                    p.string(json.as_str());
                });
                self.closing = true;
            }
            Reply::LoginSuccess => {
                packet(out, false, |p| {
                    p.varint(login::clientbound::LOGIN_COMPRESSION);
                    p.varint(COMPRESSION_THRESHOLD as i32);
                });
                self.compressed = true;
                packet(out, true, |p| {
                    p.varint(login::clientbound::LOGIN_FINISHED);
                    p.put(&self.uuid);
                    p.string(self.name.as_str());
                    p.varint(0); // no properties, such as a skin
                    p.put(&self.uuid); // identifies the session
                });
            }
            Reply::Join => self.write_join(info, out),
            Reply::Configuration => unreachable!("sent from flash"),
        }
    }

    /// Everything the client needs before the first chunk.
    fn write_join(&self, info: ServerInfo, out: &mut Writer) {
        use packet::play::clientbound::*;
        const OVERWORLD: &str = "minecraft:overworld";
        packet(out, true, |p| {
            p.varint(LOGIN);
            p.i32(self.id);
            p.bool(false); // hardcore
            p.varint(1);
            p.string(OVERWORLD); // all dimensions
            p.varint(info.max_players as i32);
            p.varint(VIEW_DISTANCE);
            p.varint(VIEW_DISTANCE); // simulation distance
            p.bool(false); // reduced debug info
            p.bool(true); // respawn screen
            p.bool(false); // limited crafting
            p.varint(registry::DIMENSION_OVERWORLD);
            p.string(OVERWORLD); // this dimension
            p.i64(0); // hashed seed
            p.varint(ADVENTURE_MODE);
            p.varint(0); // no previous game mode
            p.bool(false); // debug world
            p.bool(true); // flat world
            p.bool(false); // no death location
            p.varint(0); // portal cooldown
            p.varint(63); // sea level
            p.bool(false); // online mode
            p.bool(false); // enforces secure chat
        });
        packet(out, true, |p| {
            const ADD_PLAYER: u8 = 0x01;
            const GAME_MODE: u8 = 0x04;
            const LISTED: u8 = 0x08;
            p.varint(PLAYER_INFO_UPDATE);
            p.u8(ADD_PLAYER | GAME_MODE | LISTED);
            p.varint(1);
            p.put(&self.uuid);
            p.string(self.name.as_str());
            p.varint(0); // no properties
            p.varint(ADVENTURE_MODE);
            p.bool(true);
        });
        packet(out, true, |p| {
            p.varint(SET_TIME);
            p.i64(0); // age of the world
            p.varint(1);
            p.varint(registry::CLOCK_OVERWORLD);
            p.varint(NOON);
            p.f32(0.0);
            p.f32(0.0); // the clock stands still
        });
        packet(out, true, |p| {
            p.varint(PLAYER_POSITION);
            p.varint(1); // number of this teleport
            for value in [SPAWN.0, SPAWN.1, SPAWN.2, 0.0, 0.0, 0.0] {
                p.f64(value); // position, then velocity
            }
            p.f32(0.0); // yaw
            p.f32(0.0); // pitch
            p.i32(0); // all values are absolute
        });
        packet(out, true, |p| {
            const START_WAITING_FOR_CHUNKS: u8 = 13;
            p.varint(GAME_EVENT);
            p.u8(START_WAITING_FOR_CHUNKS);
            p.f32(0.0);
        });
    }
}

impl Play {
    fn handle(&mut self, id: i32, mut packet: Reader) -> Option<()> {
        use packet::play::serverbound::*;
        match id {
            ACCEPT_TELEPORTATION => self.placed = true,
            MOVE_PLAYER_POS | MOVE_PLAYER_POS_ROT if self.placed => {
                let (x, _y, z) = (packet.f64()?, packet.f64()?, packet.f64()?);
                self.chunks.move_to(chunk_of(x), chunk_of(z));
            }
            CHUNK_BATCH_RECEIVED => self.chunks.awaiting_client = false,
            _ => {}
        }
        Some(())
    }

    fn send(&mut self, now: u64, out: &mut Writer) {
        let due = self
            .last_keep_alive
            .is_none_or(|t| now >= t + KEEP_ALIVE_MS);
        if due {
            self.last_keep_alive = Some(now);
            packet(out, true, |p| {
                p.varint(packet::play::clientbound::KEEP_ALIVE);
                p.i64(now as i64);
            });
        } else {
            self.chunks.send(out);
        }
    }
}

/// The square of chunks around a player, and which of them the client already has.
struct Chunks {
    center: (i32, i32),
    /// Whether the client has to be told about the center.
    moved: bool,
    /// One bit per chunk, row by row.
    sent: u128,
    /// Chunks in the current batch. The client uses batches to measure its speed.
    batch: Option<u8>,
    awaiting_client: bool,
}

const _: () = assert!(WINDOW * WINDOW <= u128::BITS as i32);

impl Chunks {
    fn around(x: i32, z: i32) -> Self {
        Self {
            center: (x, z),
            moved: true,
            sent: 0,
            batch: None,
            awaiting_client: false,
        }
    }

    /// The offsets from the center to every chunk in the square, with their bits in `sent`.
    fn window() -> impl Iterator<Item = ((i32, i32), u128)> {
        (0..WINDOW * WINDOW).map(|i| {
            let offset = (i % WINDOW - VIEW_DISTANCE, i / WINDOW - VIEW_DISTANCE);
            (offset, 1 << i)
        })
    }

    fn move_to(&mut self, x: i32, z: i32) {
        let (dx, dz) = (x.wrapping_sub(self.center.0), z.wrapping_sub(self.center.1));
        if (dx, dz) == (0, 0) {
            return;
        }
        let mut sent = 0;
        for ((ox, oz), bit) in Self::window() {
            let (old_x, old_z) = (ox.wrapping_add(dx), oz.wrapping_add(dz));
            let range = -VIEW_DISTANCE..=VIEW_DISTANCE;
            if range.contains(&old_x) && range.contains(&old_z) {
                let old = (old_z + VIEW_DISTANCE) * WINDOW + old_x + VIEW_DISTANCE;
                if self.sent & 1 << old != 0 {
                    sent |= bit;
                }
            }
        }
        self.sent = sent;
        self.center = (x, z);
        self.moved = true;
    }

    /// Writes the next chunk, if there is one and the client is ready for it.
    fn send(&mut self, out: &mut Writer) {
        use packet::play::clientbound::*;
        if core::mem::take(&mut self.moved) {
            packet(out, true, |p| {
                p.varint(SET_CHUNK_CACHE_CENTER);
                p.varint(self.center.0);
                p.varint(self.center.1);
            });
        }
        if self.awaiting_client {
            return;
        }
        let nearest = Self::window()
            .filter(|(_, bit)| self.sent & bit == 0)
            .min_by_key(|((x, z), _)| x * x + z * z);
        match (nearest, self.batch) {
            (Some(((x, z), bit)), batch) if batch.is_none_or(|n| n < MAX_BATCH) => {
                if batch.is_none() {
                    packet(out, true, |p| p.varint(CHUNK_BATCH_START));
                }
                let (cx, cz) = self.center;
                chunk::write(out, cx.wrapping_add(x), cz.wrapping_add(z));
                self.sent |= bit;
                self.batch = Some(batch.unwrap_or(0) + 1);
            }
            (_, Some(count)) => {
                packet(out, true, |p| {
                    p.varint(CHUNK_BATCH_FINISHED);
                    p.varint(count.into());
                });
                self.batch = None;
                self.awaiting_client = true;
            }
            _ => {}
        }
    }
}

/// The chunk coordinate that contains block coordinate `position`.
fn chunk_of(position: f64) -> i32 {
    let truncated = position as i32;
    let block = truncated.saturating_sub(i32::from(f64::from(truncated) > position));
    block >> 4
}

/// Writes one uncompressed packet. `compressed` picks the format, see [`Client::compressed`].
fn packet(out: &mut Writer, compressed: bool, contents: impl FnOnce(&mut Writer)) {
    let start = out.len();
    if compressed {
        out.u8(0); // this packet is not compressed
    }
    contents(out);
    let mut len = [0; varint::MAX_LEN];
    let n = varint::write((out.len() - start) as i32, &mut len);
    out.insert(start, &len[..n]);
}

/// A player name: 1 to 16 letters, digits and underscores.
#[derive(Default)]
struct Name {
    bytes: [u8; 16],
    len: usize,
}

impl Name {
    fn new(text: &str) -> Option<Self> {
        let valid = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        if text.is_empty() || text.len() > 16 || !text.bytes().all(valid) {
            return None;
        }
        let mut name = Self::default();
        name.bytes[..text.len()].copy_from_slice(text.as_bytes());
        name.len = text.len();
        Some(name)
    }

    fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

/// A short formatted text. Anything that does not fit is cut off.
struct Text {
    bytes: [u8; 256],
    len: usize,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            bytes: [0; 256],
            len: 0,
        }
    }
}

impl Text {
    fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

impl core::fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        let space = self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?;
        space.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

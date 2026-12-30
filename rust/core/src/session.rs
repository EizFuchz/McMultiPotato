//! One client's connection, from the first byte until it leaves.
//!
//! Knows nothing about sockets. The caller passes received bytes to [`Session::receive`], and then
//! calls [`Session::send`] until it returns [`Output::Idle`]. All sessions share one [`Game`].

use core::{
    fmt::{self, Write as _},
    net::IpAddr,
};

use crate::{
    blocks::{Direction, item_for},
    bytes::{Put, Reader, Writer},
    chunk,
    edits::{Failed, Flash},
    game::{Game, MAX_PLAYERS, Name, World, chat_message, unpack},
    generated::{
        CONFIGURATION,
        ids::{COMPRESSION_THRESHOLD, PROTOCOL, VERSION, packet, registry},
    },
    others::{Others, item, list_player},
    varint,
};

/// Enough for the largest chunk. The tests check that this leaves room to spare.
pub const SEND_BUFFER: usize = 4 * 1024;
/// Longer packets are skipped. None of the ones the server needs come close.
const MAX_RECEIVED: usize = 1024;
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

/// Players can't go further from the middle of the world than this.
const WORLD_LIMIT: f64 = 29_999_984.0;
pub const CREATIVE_MODE: i32 = 1;
const NOON: i32 = 6000;
/// How often others are seen to move.
const LOOK_MS: u64 = 50;

/// Memory for producing the bytes to send. All sessions can share one.
pub struct Workspace {
    /// [`Session::send`] leaves its result here.
    pub out: [u8; SEND_BUFFER],
    chunk: chunk::Scratch,
}

impl Workspace {
    pub const fn new() -> Self {
        Self {
            out: [0; SEND_BUFFER],
            chunk: chunk::Scratch::new(),
        }
    }
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

/// What the caller has to do next.
#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    /// Send this many bytes from the start of [`Workspace::out`], then call again.
    Buffer(usize),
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

    /// Number of chunks sent so far.
    pub fn chunks_sent(&self) -> u32 {
        match &self.client.state {
            State::Play(play) => play.chunks.total,
            _ => 0,
        }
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

    /// Produces the next bytes to send. `now` is in milliseconds since any fixed moment.
    pub fn send<F: Flash>(&mut self, now: u64, game: &mut Game<F>, work: &mut Workspace) -> Output {
        let mut out = Writer::new(&mut work.out);
        let output = self.client.send(now, game, &mut work.chunk, &mut out);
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
    /// Starts with the time of joining.
    last_keep_alive: Option<u64>,
    /// Up to where the player has read the news.
    news: u32,
    others: Others,
    next_look: u64,
    /// The last action of the client that has been handled.
    done: Option<i32>,
    /// The items in the hotbar, and after them the one in the other hand. 0 is none.
    items: [i32; 10],
    selected: usize,
    /// Whether the client has to be told about a new item in the selected place.
    picked: bool,
    /// Whether a change could not be stored.
    failed: Option<Failed>,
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

    fn send<F: Flash>(
        &mut self,
        now: u64,
        game: &mut Game<F>,
        scratch: &mut chunk::Scratch,
        out: &mut Writer,
    ) -> Output {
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
            Some(Reply::Join) => {
                let news = game.news.now(); // includes that this player has joined
                if let Some(slot) = game.join(&self.name, self.uuid) {
                    write_join(slot, game, out);
                    self.state = State::Play(Play::new(slot, news, game));
                } else {
                    out.packet(true, |p| {
                        p.varint(packet::play::clientbound::DISCONNECT);
                        p.text(&["The server is full"]);
                    });
                    self.closing = true;
                }
            }
            Some(reply) => self.write_reply(reply, game.online(), out),
            None => {
                if let State::Play(play) = &mut self.state {
                    if !play.is_current(game) {
                        return Output::Close; // someone with the same name has joined
                    }
                    play.send(now, game, scratch, out);
                }
            }
        }
        match out.len() {
            0 => Output::Idle,
            n => Output::Buffer(n),
        }
    }

    fn write_reply(&mut self, reply: Reply, online: usize, out: &mut Writer) {
        use packet::{login, status};
        match reply {
            Reply::Status => out.packet(false, |p| {
                const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
                let host = self.host;
                let mut json = Text::default();
                let _ = write!(
                    json,
                    r#"{{"version":{{"name":"{VERSION}","protocol":{PROTOCOL}}},"players":{{"max":{MAX_PLAYERS},"online":{online}}},"description":"{host} · v{SERVER_VERSION}"}}"#
                );
                p.varint(status::clientbound::STATUS_RESPONSE);
                p.string(json.as_str());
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
            Reply::Join | Reply::Configuration => unreachable!("handled by `send`"),
        }
    }
}

/// Everything the client needs before the first chunk.
fn write_join<F>(slot: usize, game: &Game<F>, out: &mut Writer) {
    let Some(player) = &game.players[slot] else {
        return;
    };
    use packet::play::clientbound::*;
    const OVERWORLD: &str = "minecraft:overworld";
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
        p.varint(registry::DIMENSION_OVERWORLD);
        p.string(OVERWORLD); // this dimension
        p.i64(0); // hashed seed
        p.varint(CREATIVE_MODE);
        p.varint(0); // no previous game mode
        p.bool(false); // debug world
        p.bool(false); // flat world
        p.bool(false); // no death location
        p.varint(0); // portal cooldown
        p.varint(63); // sea level
        p.bool(false); // online mode
        p.bool(false); // enforces secure chat
    });
    list_player(out, player);
    out.packet(true, |p| {
        p.varint(SET_TIME);
        p.i64(0); // age of the world
        p.varint(1);
        p.varint(registry::CLOCK_OVERWORLD);
        p.varint(NOON);
        p.f32(0.0);
        p.f32(0.0); // the clock stands still
    });
    out.packet(true, |p| {
        p.varint(PLAYER_POSITION);
        p.varint(1); // number of this teleport
        player.at.iter().for_each(|&c| p.f64(c));
        for _ in 0..3 {
            p.f64(0.0); // velocity
        }
        p.f32(0.0); // yaw
        p.f32(0.0); // pitch
        p.i32(0); // all values are absolute
    });
    out.packet(true, |p| {
        const START_WAITING_FOR_CHUNKS: u8 = 13;
        p.varint(GAME_EVENT);
        p.u8(START_WAITING_FOR_CHUNKS);
        p.f32(0.0);
    });
}

impl Play {
    fn new<F>(slot: usize, news: u32, game: &Game<F>) -> Self {
        Self {
            slot,
            id: game.players[slot].as_ref().map_or(0, |player| player.id),
            placed: false,
            chunks: Chunks::around(game.spawn.0 >> 4, game.spawn.2 >> 4),
            last_keep_alive: None,
            news,
            others: Others::new(),
            next_look: 0,
            done: None,
            items: [0; 10],
            selected: 0,
            picked: false,
            failed: None,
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
        self.act(id, packet, game)?;
        // The item in the hand can change in several ways.
        if let Some(player) = &mut game.players[self.slot] {
            player.held = self.items[self.selected];
        }
        Some(())
    }

    fn act<F: Flash>(&mut self, id: i32, mut packet: Reader, game: &mut Game<F>) -> Option<()> {
        use packet::play::serverbound::*;
        const SNEAK_KEY: u8 = 0x20;
        let player = game.players[self.slot].as_mut()?;
        match id {
            ACCEPT_TELEPORTATION => self.placed = true,
            MOVE_PLAYER_POS | MOVE_PLAYER_POS_ROT | MOVE_PLAYER_ROT if self.placed => {
                if id != MOVE_PLAYER_ROT {
                    let mut at = [packet.f64()?, packet.f64()?, packet.f64()?];
                    if at.iter().any(|c| c.is_nan()) {
                        return Some(());
                    }
                    at.iter_mut()
                        .for_each(|c| *c = c.clamp(-WORLD_LIMIT, WORLD_LIMIT));
                    player.at = at;
                    self.chunks.target = (chunk_of(at[0]), chunk_of(at[2]));
                }
                if id != MOVE_PLAYER_POS {
                    let (yaw, pitch) = (packet.f32()?, packet.f32()?);
                    if yaw.is_finite() && pitch.is_finite() {
                        (player.yaw, player.pitch) = (yaw, pitch);
                    }
                }
            }
            PLAYER_INPUT => player.sneaking = packet.u8()? & SNEAK_KEY != 0,
            CHUNK_BATCH_RECEIVED => self.chunks.awaiting_client = false,
            PLAYER_ACTION => {
                const START_DIGGING: i32 = 0;
                let action = packet.varint()?;
                let at = unpack(packet.i64()?);
                packet.u8()?; // the side
                if action == START_DIGGING {
                    // In creative mode, blocks break right away.
                    let result = game.dig(self.slot, at);
                    self.finish(result, packet.varint()?);
                }
            }
            USE_ITEM_ON => {
                let hand = packet.varint()?;
                let at = unpack(packet.i64()?);
                let face = Direction::new(packet.varint()?)?;
                let cursor = [packet.f32()?, packet.f32()?, packet.f32()?];
                packet.take(2)?; // inside a block, at the world border
                let place = if hand == 0 { self.selected } else { 9 };
                let result = game.click(self.slot, self.items[place], at, face, cursor);
                self.finish(result, packet.varint()?);
            }
            USE_ITEM => {
                packet.varint()?; // the hand
                self.finish(Ok(()), packet.varint()?);
            }
            SET_CARRIED_ITEM => {
                let selected = usize::try_from(packet.i16()?).ok()?;
                self.selected = selected.min(8);
            }
            SET_CREATIVE_MODE_SLOT => {
                let place = match packet.i16()? {
                    slot @ 36..=45 => slot as usize - 36,
                    _ => return Some(()), // only the hands matter
                };
                let count = packet.varint()?;
                self.items[place] = if count > 0 { packet.varint()? } else { 0 };
            }
            PICK_ITEM_FROM_BLOCK => {
                use crate::blocks::Blocks as _;
                let at = unpack(packet.i64()?);
                if let Some(item) = item_for(game.world.block(at)) {
                    match self.items[..9].iter().position(|&i| i == item) {
                        Some(place) => self.selected = place,
                        None => self.items[self.selected] = item,
                    }
                    self.picked = true;
                }
            }
            PUNCH => {
                let entity = self.id;
                game.news.publish(Some(self.slot), |p| {
                    const WHACK: i32 = 1;
                    const TICKS: i32 = 6;
                    p.varint(packet::play::clientbound::SWING_ANIMATION);
                    p.varint(entity);
                    p.varint(0); // main hand
                    p.varint(WHACK);
                    p.varint(TICKS);
                });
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

    /// Remembers to confirm an action, once everything it changed has been sent.
    fn finish(&mut self, result: Result<(), Failed>, action: i32) {
        self.done = self.done.max(Some(action));
        if let Err(failed) = result {
            self.failed = Some(failed);
        }
    }

    fn send<F: Flash>(
        &mut self,
        now: u64,
        game: &mut Game<F>,
        scratch: &mut chunk::Scratch,
        out: &mut Writer,
    ) {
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
            self.chunks.sent = 0;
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
        if core::mem::take(&mut self.picked) {
            let place = self.selected as i32;
            out.packet(true, |p| {
                p.varint(SET_PLAYER_INVENTORY);
                p.varint(place);
                item(p, self.items[self.selected]);
            });
            out.packet(true, |p| {
                p.varint(SET_HELD_SLOT);
                p.varint(place);
            });
        }
        if now >= self.next_look && out.space() >= 1024 {
            self.next_look = now + LOOK_MS;
            let (x, z) = self.chunks.target;
            let is_visible = |at: &[f64; 3]| {
                let (dx, dz) = (chunk_of(at[0]) - x, chunk_of(at[2]) - z);
                dx.abs().max(dz.abs()) <= VIEW_DISTANCE
            };
            self.others.send(self.slot, &game.players, is_visible, out);
        }
        if out.is_empty() {
            self.chunks.send(&mut game.world, scratch, out);
        }
    }
}

/// The square of chunks around a player, and which of them the client already has.
struct Chunks {
    /// The middle of the square, as the client knows it. `None` before it has been told.
    center: Option<(i32, i32)>,
    /// The chunk the player is in.
    target: (i32, i32),
    /// One bit per chunk, row by row.
    sent: u128,
    /// Chunks in the current batch. The client uses batches to measure its speed.
    batch: Option<u8>,
    awaiting_client: bool,
    /// Chunks sent since the player joined.
    total: u32,
    /// The chunk that was sent last, if players changed something there.
    changed: Option<Changed>,
}

/// What still has to be sent of the changes in a chunk.
///
/// The changes follow the chunk instead of being part of it. That way the client works out the
/// light itself, just as it does when someone builds.
struct Changed {
    chunk: (i32, i32),
    /// One bit for each section with changes.
    sections: u32,
    /// The first layer to send of the lowest of these sections.
    layer: usize,
}

const _: () = assert!(WINDOW * WINDOW <= u128::BITS as i32);

impl Chunks {
    fn around(x: i32, z: i32) -> Self {
        Self {
            center: None,
            target: (x, z),
            sent: 0,
            batch: None,
            awaiting_client: false,
            total: 0,
            changed: None,
        }
    }

    /// The offsets from the center to every chunk in the square, with their bits in `sent`.
    fn window() -> impl Iterator<Item = ((i32, i32), u128)> {
        (0..WINDOW * WINDOW).map(|i| {
            let offset = (i % WINDOW - VIEW_DISTANCE, i / WINDOW - VIEW_DISTANCE);
            (offset, 1 << i)
        })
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
        let mut sent = 0;
        if let Some((old_x, old_z)) = self.center {
            for ((ox, oz), _) in Self::window().filter(|(_, bit)| self.sent & bit != 0) {
                let (new_x, new_z) = (old_x + ox - x, old_z + oz - z);
                if new_x.abs().max(new_z.abs()) <= VIEW_DISTANCE {
                    sent |= 1 << ((new_z + VIEW_DISTANCE) * WINDOW + new_x + VIEW_DISTANCE);
                } else {
                    out.packet(true, |p| {
                        p.varint(FORGET_LEVEL_CHUNK);
                        p.i32(old_z + oz); // yes, in this order
                        p.i32(old_x + ox);
                    });
                }
            }
        }
        self.sent = sent;
        self.center = Some(self.target);
    }

    /// Writes the next chunk, if there is one and the client is ready for it.
    fn send<F: Flash>(
        &mut self,
        world: &mut World<F>,
        scratch: &mut chunk::Scratch,
        out: &mut Writer,
    ) {
        use packet::play::clientbound::*;
        if let Some(changed) = &mut self.changed {
            if changed.send(world, out).is_err() || changed.sections == 0 {
                self.changed = None;
            }
            return;
        }
        self.follow(out);
        if !out.is_empty() || self.awaiting_client {
            return;
        }
        let nearest = Self::window()
            .filter(|(_, bit)| self.sent & bit == 0)
            .min_by_key(|((x, z), _)| x * x + z * z);
        match (nearest, self.batch) {
            (Some(((x, z), bit)), batch) if batch.is_none_or(|n| n < MAX_BATCH) => {
                if batch.is_none() {
                    out.packet(true, |p| p.varint(CHUNK_BATCH_START));
                }
                let (cx, cz) = self.target;
                let chunk = (cx + x, cz + z);
                chunk::write(out, scratch, &world.terrain, chunk.0, chunk.1);
                self.changed = Changed::find(world, chunk);
                self.sent |= bit;
                self.total += 1;
                self.batch = Some(batch.unwrap_or(0) + 1);
            }
            (_, Some(count)) => {
                out.packet(true, |p| {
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
impl Changed {
    fn find<F: Flash>(world: &mut World<F>, chunk: (i32, i32)) -> Option<Self> {
        let mut sections = 0;
        let found = world
            .edits
            .for_each(chunk, |position, _| sections |= 1 << (position / 4096));
        (found.is_ok() && sections != 0).then_some(Self {
            chunk,
            sections,
            layer: 0,
        })
    }

    /// Writes the changes in as many layers of a section as fit into one packet.
    fn send<F: Flash>(&mut self, world: &mut World<F>, out: &mut Writer) -> Result<(), Failed> {
        /// Each one takes up to 4 bytes.
        const MOST: usize = (SEND_BUFFER - 32) / 4;
        let section = self.sections.trailing_zeros();
        let first = self.layer;

        // Only the newest change at each position counts, and it comes first.
        let mut positions = Positions::new(section);
        let layer = |position: u32| position as usize % 4096 / 256;
        let mut counts = [0; 16];
        world.edits.for_each(self.chunk, |position, _| {
            if positions.insert(position) {
                counts[layer(position)] += 1;
            }
        })?;
        let mut end = first;
        let mut count = 0;
        while end < 16 && count + counts[end] <= MOST {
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
                p.varint(count as i32);
                result = world.edits.for_each(self.chunk, |position, state| {
                    if positions.insert(position) && (first..end).contains(&layer(position)) {
                        let (x, z, y) = (position & 15, position >> 4 & 15, position >> 8 & 15);
                        p.varint((u32::from(state) << 12 | x << 8 | z << 4 | y) as i32);
                    }
                });
            });
        }
        if end == 16 {
            self.sections &= self.sections - 1;
            self.layer = 0;
        } else {
            self.layer = end;
        }
        result
    }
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

/// The chunk coordinate that contains block coordinate `position`.
fn chunk_of(position: f64) -> i32 {
    let position = position.clamp(-WORLD_LIMIT, WORLD_LIMIT);
    let truncated = position as i32;
    let block = truncated - i32::from(f64::from(truncated) > position);
    block >> 4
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

impl fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let space = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        space.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

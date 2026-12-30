//! What all players share: the world, who is there, and the news everyone gets.

use crate::{
    blocks::{Block, Blocks, Changes, Click, Direction, Draft, Pos, flags},
    bytes::{Put, Writer},
    edits::{Edits, Failed, Flash},
    generated::ids::{
        block::{AIR, DEEPSLATE, STONE},
        packet::play::clientbound,
    },
    inventory::Inventory,
    places::{self, Place},
    terrain::Terrain,
};

pub const MAX_PLAYERS: usize = 4;

/// The generated world with everything that was built in it.
pub struct World<'a, F> {
    pub terrain: Terrain,
    pub edits: Edits<'a, F>,
}

impl<F: Flash> Blocks for World<'_, F> {
    fn block(&mut self, at: Pos) -> u16 {
        if !at.is_in_world() {
            return AIR;
        }
        match self.edits.get(at.x, at.y, at.z) {
            Ok(Some(state)) => state,
            _ => self.terrain.block(at.x, at.y, at.z),
        }
    }
}

pub struct Player {
    /// The number of the player's entity.
    pub id: i32,
    pub uuid: [u8; 16],
    pub name: Name,
    /// The middle of the player's feet.
    pub at: [f64; 3],
    /// In degrees.
    pub yaw: f32,
    pub pitch: f32,
    pub sneaking: bool,
    pub flying: bool,
    pub inventory: Inventory,
}

impl Player {
    /// Stores what the player should find again after coming back.
    fn save<F: Flash>(&self, edits: &mut Edits<F>) -> Result<(), Failed> {
        let place = Place {
            at: self.at,
            yaw: self.yaw,
            pitch: self.pitch,
            flying: self.flying,
        };
        places::save(edits, &self.name, &place, &self.inventory)
    }

    /// Whether the player is close enough to a block to change it.
    fn reaches(&self, at: Pos) -> bool {
        let eyes = [self.at[0], self.at[1] + 1.62, self.at[2]];
        let middle = [at.x, at.y, at.z].map(|c| f64::from(c) + 0.5);
        let distance = |i: usize| (eyes[i] - middle[i]) * (eyes[i] - middle[i]);
        distance(0) + distance(1) + distance(2) < 8.0 * 8.0
    }

    /// Whether a solid block at this place would touch the player.
    fn is_in(&self, at: Pos) -> bool {
        const HALF_WIDTH: f64 = 0.3;
        const HEIGHT: f64 = 1.8;
        /// The last known position lags behind when someone jumps to put a block below.
        const JUMP: f64 = 0.3;
        let beside = |player: f64, block: i32| {
            let block = f64::from(block);
            player + HALF_WIDTH <= block || player - HALF_WIDTH >= block + 1.0
        };
        let (feet, bottom) = (self.at[1], f64::from(at.y));
        let clear = feet + JUMP >= bottom + 1.0 || feet + HEIGHT <= bottom;
        !(beside(self.at[0], at.x) || beside(self.at[2], at.z) || clear)
    }
}

pub struct Game<'a, F> {
    pub world: World<'a, F>,
    /// Where players appear: the block at their feet.
    pub spawn: (i32, i32, i32),
    pub players: [Option<Player>; MAX_PLAYERS],
    pub news: News,
    next_id: i32,
    /// How often [`Game::tidy_up`] was called.
    rounds: usize,
}

/// Rounds of tidying up until the place of the next player is stored.
const ROUNDS: usize = 16;

impl<'a, F: Flash> Game<'a, F> {
    pub fn new(seed: u32, edits: Edits<'a, F>) -> Self {
        let terrain = Terrain::new(seed);
        Self {
            spawn: terrain.spawn(),
            world: World { terrain, edits },
            players: [const { None }; MAX_PLAYERS],
            news: News::new(),
            next_id: 1,
            rounds: 0,
        }
    }

    pub fn online(&self) -> usize {
        self.players.iter().flatten().count()
    }

    /// Adds a player, and returns their place in `players`. `None` if the server is full.
    ///
    /// Someone with the same name loses their place, because that is most likely an old connection
    /// of the same person.
    pub fn join(&mut self, name: &Name, uuid: [u8; 16]) -> Option<usize> {
        let same = |p: &Option<Player>| p.as_ref().is_some_and(|p| p.name == *name);
        let slot = match self.players.iter().position(same) {
            Some(slot) => {
                self.leave(slot);
                slot
            }
            None => self.players.iter().position(Option::is_none)?,
        };
        let (place, inventory) = places::load(&mut self.world.edits, name);
        let place = place.unwrap_or_else(|| {
            let (x, y, z) = self.free_spawn();
            Place {
                at: [f64::from(x) + 0.5, y.into(), f64::from(z) + 0.5],
                yaw: 0.0,
                pitch: 0.0,
                flying: false,
            }
        });
        self.players[slot] = Some(Player {
            id: self.next_id,
            uuid,
            name: *name,
            at: place.at,
            yaw: place.yaw,
            pitch: place.pitch,
            sneaking: false,
            flying: place.flying,
            inventory,
        });
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.say(&[name.as_str(), " joined the game"]);
        Some(slot)
    }

    /// The spawn point, or the first place above it that has not been built over.
    fn free_spawn(&mut self) -> (i32, i32, i32) {
        let (x, mut y, z) = self.spawn;
        let mut blocked = |y| Block::of(self.world.block(Pos { x, y, z })).has(flags::SOLID);
        while blocked(y) || blocked(y + 1) {
            y += 1;
        }
        (x, y, z)
    }

    /// Does small tasks that can wait. Call this every 500 ms.
    pub fn tidy_up(&mut self) -> Result<(), Failed> {
        self.world.edits.tidy_up()?;
        // Players leave without a word when the power goes out, so they are stored now and then.
        self.rounds += 1;
        if self.rounds.is_multiple_of(ROUNDS)
            && let Some(player) = &self.players[self.rounds / ROUNDS % MAX_PLAYERS]
        {
            player.save(&mut self.world.edits)?;
        }
        Ok(())
    }

    pub fn leave(&mut self, slot: usize) {
        if let Some(player) = self.players[slot].take() {
            // If that fails, the player starts at the spawn point again.
            let _ = player.save(&mut self.world.edits);
            self.say(&[player.name.as_str(), " left the game"]);
        }
    }

    /// Shows a message in everyone's chat.
    pub fn say(&mut self, parts: &[&str]) {
        self.news.publish(None, |p| chat_message(p, parts));
    }

    /// Breaks a block if the player reaches it.
    pub fn dig(&mut self, slot: usize, at: Pos) -> Result<(), Failed> {
        let reaches = |p: &Player| p.reaches(at);
        if !self.players[slot].as_ref().is_some_and(reaches) || self.world.block(at) == AIR {
            return Ok(());
        }
        let mut draft = Draft::new(&mut self.world);
        draft.remove(at);
        let changes = draft.finish();
        self.apply(&changes)
    }

    /// Uses an item on a block: opens a door, or places a block.
    pub fn click(
        &mut self,
        slot: usize,
        item: i32,
        at: Pos,
        face: Direction,
        cursor: [f32; 3],
    ) -> Result<(), Failed> {
        let Some(player) = self.players[slot].as_ref().filter(|p| p.reaches(at)) else {
            return Ok(());
        };
        let click = Click {
            at,
            face,
            cursor,
            yaw: player.yaw,
            pitch: player.pitch,
        };
        // Sneaking players can place blocks against a door or chest.
        let interacts = !player.sneaking || item == 0;
        let mut draft = Draft::new(&mut self.world);
        if !interacts || !draft.interact(&click) {
            draft.place(item, &click);
        }
        let changes = draft.finish();
        let in_the_way = changes.iter().any(|(at, state)| {
            Block::of(state).has(flags::SOLID)
                && !Block::of(self.world.block(at)).has(flags::SOLID)
                && self.players.iter().flatten().any(|p| p.is_in(at))
        });
        if in_the_way {
            return Ok(());
        }
        self.apply(&changes)
    }

    /// Stores changes and tells everyone.
    fn apply(&mut self, changes: &Changes) -> Result<(), Failed> {
        for (at, state) in changes.iter() {
            let old = self.world.block(at);
            if old == state {
                continue;
            }
            self.set(at, state)?;
            let hides = |state| Block::of(state).has(flags::FULL);
            if hides(old) && !hides(state) {
                self.reveal_ores(at)?;
            }
        }
        Ok(())
    }

    /// Shows the ores next to a block that was removed.
    fn reveal_ores(&mut self, removed: Pos) -> Result<(), Failed> {
        for at in Direction::ALL.map(|direction| removed.next(direction)) {
            let Some(ore) = self.world.terrain.ore(at.x, at.y, at.z) else {
                continue;
            };
            let untouched = self.world.edits.get(at.x, at.y, at.z)?.is_none();
            if untouched && matches!(self.world.block(at), STONE | DEEPSLATE) {
                self.set(at, ore)?;
            }
        }
        Ok(())
    }

    fn set(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        self.world.edits.set(at.x, at.y, at.z, state)?;
        self.news.publish(None, |p| {
            p.varint(clientbound::BLOCK_UPDATE);
            p.i64(pack(at));
            p.varint(state.into());
        });
        Ok(())
    }
}

/// The protocol's format for the position of a block.
fn pack(at: Pos) -> i64 {
    let bits = |value: i32, count: u32| i64::from(value) & ((1 << count) - 1);
    bits(at.x, 26) << 38 | bits(at.z, 26) << 12 | bits(at.y, 12)
}

pub fn unpack(position: i64) -> Pos {
    Pos {
        x: (position >> 38) as i32,
        y: (position << 52 >> 52) as i32,
        z: (position << 26 >> 38) as i32,
    }
}

/// The contents of a packet that shows a message in the chat.
pub fn chat_message(p: &mut Writer, parts: &[&str]) {
    p.varint(clientbound::SYSTEM_CHAT);
    p.text(parts);
    p.bool(false); // not above the hotbar
}

/// Packets for everyone, ready to send.
///
/// Every connection reads them at its own pace. The oldest are overwritten when space runs out.
pub struct News {
    bytes: [u8; NEWS_BYTES],
    /// The number of bytes ever written.
    end: u32,
}

const NEWS_BYTES: usize = 2048;
/// Before each packet: who it is from, and its length.
const NEWS_HEAD: usize = 3;
/// Enough for a chat message of 256 characters.
const LONGEST_NEWS: usize = 860;
/// Stands for a packet that nobody is excluded from.
const NOBODY: u8 = u8::MAX;

/// Some news were overwritten before they were read.
#[derive(Debug, PartialEq, Eq)]
pub struct Missed;

impl News {
    const fn new() -> Self {
        Self {
            bytes: [0; NEWS_BYTES],
            end: 0,
        }
    }

    /// Where someone starts who only wants to know what happens from now on.
    pub fn now(&self) -> u32 {
        self.end
    }

    /// Adds a packet for everyone, except for the player it is `from`.
    pub fn publish(&mut self, from: Option<usize>, contents: impl FnOnce(&mut Writer)) {
        let mut bytes = [0; LONGEST_NEWS];
        let mut out = Writer::new(&mut bytes);
        out.u8(from.map_or(NOBODY, |slot| slot as u8));
        out.u16(0);
        out.packet(true, contents);
        if out.overflowed() {
            debug_assert!(false, "too long");
            return;
        }
        let len = out.len();
        let packet_len = (len - NEWS_HEAD) as u16;
        bytes[1..NEWS_HEAD].copy_from_slice(&packet_len.to_be_bytes());
        for &byte in &bytes[..len] {
            self.bytes[self.end as usize % NEWS_BYTES] = byte;
            self.end = self.end.wrapping_add(1);
        }
    }

    /// Copies the packets from `position` on, as far as they fit, and moves `position` along.
    pub fn read(&self, position: &mut u32, slot: usize, out: &mut Writer) -> Result<(), Missed> {
        if self.end.wrapping_sub(*position) as usize > NEWS_BYTES {
            return Err(Missed);
        }
        while *position != self.end {
            let byte = |i: usize| self.bytes[(*position as usize).wrapping_add(i) % NEWS_BYTES];
            let len = usize::from(u16::from_be_bytes([byte(1), byte(2)]));
            if byte(0) != slot as u8 {
                if len > out.space() {
                    break;
                }
                (0..len).for_each(|i| out.u8(byte(NEWS_HEAD + i)));
            }
            *position = position.wrapping_add((NEWS_HEAD + len) as u32);
        }
        Ok(())
    }
}

const _: () = assert!(NEWS_BYTES.is_power_of_two(), "the position wraps around");

/// A player name: 1 to 16 letters, digits and underscores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Name {
    bytes: [u8; 16],
    len: usize,
}

impl Name {
    pub fn new(text: &str) -> Option<Self> {
        let valid = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        if text.is_empty() || text.len() > 16 || !text.bytes().all(valid) {
            return None;
        }
        let mut name = Self::default();
        name.bytes[..text.len()].copy_from_slice(text.as_bytes());
        name.len = text.len();
        Some(name)
    }

    pub fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

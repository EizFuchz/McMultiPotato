//! Shows a client the other players, items on the ground, and blocks that fall.

use crate::{
    body::MAX_HEALTH,
    bytes::{Put, Writer},
    falling::{Falling, FallingBlocks, MAX_FALLING},
    game::{MAX_PLAYERS, Player},
    generated::ids::{
        packet::play::clientbound::*,
        registry::{ENTITY_FALLING_BLOCK, ENTITY_ITEM, ENTITY_PLAYER},
    },
    inventory::Stack,
    loose::{Loose, MAX_LOOSE, Pile},
};

/// Positions in the protocol's steps for small moves: 1/4096 of a block.
const STEPS: f64 = 4096.0;

/// What a client knows about the other players.
pub struct Others {
    known: [Option<Known>; MAX_PLAYERS],
}

struct Known {
    id: i32,
    uuid: [u8; 16],
    /// What the client sees of the player, unless they are too far away.
    seen: Option<Seen>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Seen {
    at: [i64; 3],
    /// In 1/256 of a full turn.
    yaw: u8,
    pitch: u8,
    flags: u8,
    sneaking: bool,
    dead: bool,
    life: u8,
    held: Stack,
}

impl Seen {
    fn new(player: &Player) -> Self {
        let angle = |degrees: f32| (degrees.clamp(-1e6, 1e6) * 256.0 / 360.0) as i32 as u8;
        Self {
            at: player.at.map(|c| (c * STEPS) as i64),
            yaw: angle(player.yaw),
            pitch: angle(player.pitch),
            flags: player.flags(),
            sneaking: player.sneaking,
            dead: player.death.is_some(),
            life: player.life,
            held: player.inventory.held(),
        }
    }
}

impl Others {
    pub const fn new() -> Self {
        Self {
            known: [const { None }; MAX_PLAYERS],
        }
    }

    /// Tells the client what changed since the last time. `is_visible` gets a player's position.
    pub fn send(
        &mut self,
        own_slot: usize,
        players: &[Option<Player>; MAX_PLAYERS],
        is_visible: impl Fn(&[f64; 3]) -> bool,
        out: &mut Writer,
    ) {
        for (slot, (known, player)) in self.known.iter_mut().zip(players).enumerate() {
            if slot == own_slot {
                continue;
            }
            if let Some(old) = known
                && player.as_ref().is_none_or(|p| p.id != old.id)
            {
                old.hide(out);
                out.packet(true, |p| {
                    p.varint(PLAYER_INFO_REMOVE);
                    p.varint(1);
                    p.put(&old.uuid);
                });
                *known = None;
            }
            let Some(player) = player else { continue };
            let known = known.get_or_insert_with(|| {
                list_player(out, player);
                Known {
                    id: player.id,
                    uuid: player.uuid,
                    seen: None,
                }
            });
            let now = Seen::new(player);
            if known.seen.is_some_and(|seen| seen.life != now.life) {
                known.hide(out);
            }
            if player.gone || !is_visible(&player.at) {
                known.hide(out);
            } else if known.seen != Some(now) {
                known.show(player, now, out);
            }
        }
    }
}

impl Known {
    fn hide(&mut self, out: &mut Writer) {
        if self.seen.take().is_some() {
            out.packet(true, |p| {
                p.varint(REMOVE_ENTITIES);
                p.varint(1);
                p.varint(self.id);
            });
        }
    }

    fn show(&mut self, player: &Player, now: Seen, out: &mut Writer) {
        let id = self.id;
        let old = self.seen.replace(now);
        match old {
            None => out.packet(true, |p| {
                p.varint(ADD_ENTITY);
                p.varint(id);
                p.put(&self.uuid);
                p.varint(ENTITY_PLAYER);
                player.at.iter().for_each(|&c| p.f64(c));
                p.u8(0); // stands still
                p.put(&[now.pitch, now.yaw, now.yaw]);
                p.varint(0); // only used by other entities
            }),
            Some(old) if (old.at, old.yaw, old.pitch) != (now.at, now.yaw, now.pitch) => {
                move_player(id, player, &old, &now, out);
            }
            _ => {}
        }
        let looks = |seen: &Seen| (seen.flags, seen.sneaking, seen.dead);
        if old.is_none_or(|old| looks(&old) != looks(&now)) {
            const POSE: u8 = 20;
            const STANDING: i32 = 0;
            const SNEAKING: i32 = 5;
            const HEALTH: u8 = 9;
            const ALL_SKIN_LAYERS: u8 = 0x7F;
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(id);
                p.put(&[0, 0, now.flags]);
                p.put(&[6, POSE]);
                p.varint(if now.sneaking { SNEAKING } else { STANDING });
                p.put(&[HEALTH, 3]);
                p.f32(if now.dead { 0.0 } else { MAX_HEALTH });
                p.put(&[16, 0, ALL_SKIN_LAYERS]);
                p.u8(0xFF); // the end
            });
        }
        if old.map_or(Stack::default(), |old| old.held) != now.held {
            const MAIN_HAND: u8 = 0;
            out.packet(true, |p| {
                p.varint(SET_EQUIPMENT);
                p.varint(id);
                p.u8(MAIN_HAND);
                now.held.write(p);
            });
        }
    }
}

fn move_player(id: i32, player: &Player, old: &Seen, now: &Seen, out: &mut Writer) {
    let delta = |i: usize| i16::try_from(now.at[i] - old.at[i]).ok();
    match (delta(0), delta(1), delta(2)) {
        (Some(x), Some(y), Some(z)) => out.packet(true, |p| {
            const ON_GROUND: i32 = 1;
            p.varint(MOVE_ENTITY_POS_ROT);
            p.varint(id);
            p.varint(ON_GROUND); // and no steps in between
            [x, y, z].iter().for_each(|&c| p.i16(c));
            p.put(&[now.yaw, now.pitch]);
        }),
        _ => out.packet(true, |p| {
            p.varint(ENTITY_POSITION_SYNC);
            p.varint(id);
            p.varint(0); // directly
            now.at.iter().for_each(|&c| p.f64(c as f64 / STEPS));
            p.f32(player.yaw);
            p.f32(player.pitch);
            p.bool(true); // on the ground
        }),
    }
    if old.yaw != now.yaw {
        out.packet(true, |p| {
            p.varint(ROTATE_HEAD);
            p.varint(id);
            p.u8(now.yaw);
        });
    }
}

/// Adds a player to the client's list, which it needs before the player can appear.
pub fn list_player(out: &mut Writer, player: &Player) {
    const ADD_PLAYER: u8 = 0x01;
    const GAME_MODE: u8 = 0x04;
    const LISTED: u8 = 0x08;
    out.packet(true, |p| {
        p.varint(PLAYER_INFO_UPDATE);
        p.u8(ADD_PLAYER | GAME_MODE | LISTED);
        p.varint(1);
        p.put(&player.uuid);
        p.string(player.name.as_str());
        p.varint(0); // no properties, such as a skin
        p.varint(player.mode.number());
        p.bool(true);
    });
}

/// Which items on the ground a client knows.
pub struct Items {
    /// The number of the entity, or 0, and the last revision the client has seen.
    known: [(u16, u8); MAX_LOOSE],
}

impl Items {
    pub const fn new() -> Self {
        Self {
            known: [(0, 0); MAX_LOOSE],
        }
    }

    /// Tells the client what changed since the last time, as far as there is space.
    pub fn send(&mut self, player: &[f64; 3], pile: &Pile, out: &mut Writer) {
        /// More than any of the items below needs.
        const SPACE: usize = 160;
        const DISTANCE: f64 = 64.0;
        for (known, item) in self.known.iter_mut().zip(pile.items()) {
            if out.space() < SPACE {
                return; // the rest follows next time
            }
            let near = |i: usize, item: &Loose| (item.at[i] - player[i]).abs() < DISTANCE;
            let item = item.as_ref().filter(|i| near(0, i) && near(2, i));
            let number = item.map_or(0, |item| item.id as u16);
            if known.0 != number && known.0 != 0 {
                disappear(known.0, out);
            }
            let Some(item) = item else {
                known.0 = 0;
                continue;
            };
            if known.0 != number {
                appear(item, out);
            } else if known.1 != item.revision {
                out.packet(true, |p| {
                    p.varint(ENTITY_POSITION_SYNC);
                    p.varint(item.id);
                    p.varint(0); // directly
                    item.at.iter().for_each(|&c| p.f64(c));
                    p.f32(0.0);
                    p.f32(0.0);
                    p.bool(true); // on the ground
                });
            } else {
                continue;
            }
            out.packet(true, |p| {
                const STACK: [u8; 2] = [8, 7];
                p.varint(SET_ENTITY_DATA);
                p.varint(item.id);
                p.put(&STACK);
                item.stack.write(p);
                p.u8(0xFF); // the end
            });
            *known = (number, item.revision);
        }
    }
}

/// Which falling blocks a client knows, by the numbers of the entities.
pub struct KnownFalling([u16; MAX_FALLING]);

impl KnownFalling {
    pub const fn new() -> Self {
        Self([0; MAX_FALLING])
    }

    /// Tells the client which ones are new or gone. It moves them on its own.
    pub fn send(&mut self, player: &[f64; 3], falling: &FallingBlocks, out: &mut Writer) {
        const SPACE: usize = 100;
        const DISTANCE: f64 = 64.0;
        for (known, block) in self.0.iter_mut().zip(falling.get()) {
            if out.space() < SPACE {
                return;
            }
            let near = |place: i32, player: f64| (f64::from(place) - player).abs() < DISTANCE;
            let is_near = |b: &&Falling| near(b.at.x, player[0]) && near(b.at.z, player[2]);
            let block = block.as_ref().filter(is_near);
            let number = block.map_or(0, |block| block.id);
            if *known == number {
                continue;
            }
            if *known != 0 {
                disappear(*known, out);
            }
            *known = number;
            if let Some(block) = block
                && number != 0
            {
                let at = [
                    f64::from(block.at.x) + 0.5,
                    f64::from(block.at.y) + f64::from(block.height),
                    f64::from(block.at.z) + 0.5,
                ];
                let speed = [0.0, -block.speed, 0.0];
                let (id, state) = (number.into(), block.state.into());
                add_entity(id, ENTITY_FALLING_BLOCK, &at, speed, state, out);
            }
        }
    }
}

fn appear(item: &Loose, out: &mut Writer) {
    add_entity(item.id, ENTITY_ITEM, &item.at, item.speed, 0, out);
}

fn disappear(number: u16, out: &mut Writer) {
    out.packet(true, |p| {
        p.varint(REMOVE_ENTITIES);
        p.varint(1);
        p.varint(number.into());
    });
}

fn add_entity(id: i32, kind: i32, at: &[f64; 3], speed: [f32; 3], details: i32, out: &mut Writer) {
    out.packet(true, |p| {
        p.varint(ADD_ENTITY);
        p.varint(id);
        p.put(&[0; 12]); // the rest of an ID that only has to be unique
        p.i32(id);
        p.varint(kind);
        at.iter().for_each(|&c| p.f64(c));
        write_speed(speed, p);
        p.put(&[0; 3]); // directions
        p.varint(details);
    });
}

/// Writes a speed of less than one block per tick, with 15 bits in each direction.
fn write_speed(speed: [f32; 3], p: &mut Writer) {
    const MOST: f32 = 32766.0;
    if speed.iter().all(|c| c.abs() < 0.0001) {
        return p.u8(0);
    }
    let pack = |c: f32| ((c.clamp(-1.0, 1.0) * 0.5 + 0.5) * MOST + 0.5) as u64;
    let [x, y, z] = speed.map(pack);
    let bits = 1 | x << 3 | y << 18 | z << 33; // the 1 is the scale
    p.put(&[bits as u8, (bits >> 8) as u8]);
    p.i32((bits >> 16) as i32);
}

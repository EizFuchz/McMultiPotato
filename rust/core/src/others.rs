//! Shows a client the other players.

use crate::{
    bytes::{Put, Writer},
    game::{MAX_PLAYERS, Player},
    generated::ids::{packet::play::clientbound::*, registry::ENTITY_PLAYER},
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
    sneaking: bool,
    held: i32,
}

impl Seen {
    fn new(player: &Player) -> Self {
        let angle = |degrees: f32| (degrees.clamp(-1e6, 1e6) * 256.0 / 360.0) as i32 as u8;
        Self {
            at: player.at.map(|c| (c * STEPS) as i64),
            yaw: angle(player.yaw),
            pitch: angle(player.pitch),
            sneaking: player.sneaking,
            held: player.held,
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
            if !is_visible(&player.at) {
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
        if old.is_none_or(|old| old.sneaking != now.sneaking) {
            const POSE: u8 = 20;
            const STANDING: i32 = 0;
            const SNEAKING: i32 = 5;
            const ALL_SKIN_LAYERS: u8 = 0x7F;
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(id);
                p.put(&[0, 0, u8::from(now.sneaking) << 1]); // dims the name
                p.put(&[6, POSE]);
                p.varint(if now.sneaking { SNEAKING } else { STANDING });
                p.put(&[16, 0, ALL_SKIN_LAYERS]);
                p.u8(0xFF); // the end
            });
        }
        if old.map_or(0, |old| old.held) != now.held {
            const MAIN_HAND: u8 = 0;
            out.packet(true, |p| {
                p.varint(SET_EQUIPMENT);
                p.varint(id);
                p.u8(MAIN_HAND);
                item(p, now.held);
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
        p.varint(crate::session::CREATIVE_MODE);
        p.bool(true);
    });
}

/// Writes one item, or none for 0.
pub fn item(p: &mut Writer, item: i32) {
    if item == 0 {
        p.varint(0);
    } else {
        p.varint(1);
        p.varint(item);
        p.put(&[0, 0]); // nothing special about it
    }
}

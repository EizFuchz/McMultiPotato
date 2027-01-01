//! The bar that shows a client in which directions the other players are.

use core::mem::discriminant;

use crate::{
    blocks::Pos,
    body::pos,
    bytes::{Put, Writer},
    game::Player,
    generated::ids::{
        effect::INVISIBILITY,
        item::{CARVED_PUMPKIN, PIGLIN_HEAD, SKELETON_SKULL},
        packet::play::clientbound::WAYPOINT,
    },
    inventory::HELMET,
    math::Turn,
};

/// Where a client shows another player. The farther away they are, the less it has to know.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Block(Pos),
    /// X and Z in chunks.
    Chunk(i32, i32),
    /// The direction in which the client's own player would have to look.
    Direction(Turn),
}

impl Mark {
    /// `is_near` tells whether the client knows the chunk that the other player is in.
    pub fn new(own: &[f64; 3], other: &[f64; 3], is_near: bool) -> Self {
        const FAR: f64 = 332.0;
        let way = [0, 1, 2].map(|i| other[i] - own[i]);
        let at = pos(*other);
        if way.iter().map(|c| c * c).sum::<f64>() > FAR * FAR {
            Self::Direction(Turn::along(way[0] as f32, way[2] as f32))
        } else if is_near {
            Self::Block(at)
        } else {
            Self::Chunk(at.x >> 4, at.z >> 4)
        }
    }

    /// Whether the client would show hardly any difference.
    fn is_like(self, other: Self) -> bool {
        const DEGREES: f32 = 0.5;
        match (self, other) {
            (Self::Direction(a), Self::Direction(b)) => a.to(b).abs() <= DEGREES,
            _ => self == other,
        }
    }
}

impl Player {
    /// Whether the others can see on their bar where this player is.
    pub(crate) fn is_on_bar(&self) -> bool {
        let worn = self.inventory.get(HELMET).item;
        let is_masked = worn == CARVED_PUMPKIN || (SKELETON_SKULL..=PIGLIN_HEAD).contains(&worn);
        !(self.gone || self.crouches() || is_masked || self.effects.has(INVISIBILITY))
    }
}

/// Tells a client where another player is now, if that is not what it knows. `None` is nowhere.
pub fn show(known: &mut Option<Mark>, now: Option<Mark>, uuid: &[u8; 16], out: &mut Writer) {
    const ADD: i32 = 0;
    const REMOVE: i32 = 1;
    const MOVE: i32 = 2;
    let action = match (*known, now) {
        (None, None) => return,
        (Some(old), Some(new)) if old.is_like(new) => return,
        (Some(_), None) => REMOVE,
        (Some(old), Some(new)) if discriminant(&old) == discriminant(&new) => MOVE,
        _ => ADD,
    };
    *known = now;
    out.packet(true, |p| {
        const BY_UUID: bool = true;
        p.varint(WAYPOINT);
        p.varint(action);
        p.bool(BY_UUID);
        p.put(uuid);
        p.string("minecraft:default");
        p.bool(false); // no colour, so the client takes one that belongs to the UUID
        match now {
            None => p.varint(0),
            Some(Mark::Block(at)) => [1, at.x, at.y, at.z].iter().for_each(|&n| p.varint(n)),
            Some(Mark::Chunk(x, z)) => [2, x, z].iter().for_each(|&n| p.varint(n)),
            Some(Mark::Direction(turn)) => {
                p.varint(3);
                p.f32(turn.in_degrees().to_radians());
            }
        }
    });
}

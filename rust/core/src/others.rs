//! Shows a client the other players, items on the ground, and blocks that fall.

use crate::{
    blocks::Pos,
    boats::{Boats, MAX_BOATS, SEATS, crew},
    body::{MAX_HEALTH, pos},
    bytes::{Put, Writer},
    clouds,
    drowned::SHAKES,
    edits::{Edits, Flash},
    effects,
    experience::{MAX_ORBS, Orb, Orbs},
    extras::LOADED,
    falling::{Falling, FallingBlocks, MAX_FALLING},
    game::{MAX_PLAYERS, Player, pack},
    generated::ids::{
        effect::{SLOWNESS, WEAKNESS},
        item::{BLUE_EGG, BROWN_EGG, LINGERING_POTION, SPLASH_POTION},
        packet::play::clientbound::*,
        registry::{
            ATTRIBUTE_JUMP_STRENGTH, ATTRIBUTE_MAX_HEALTH, ATTRIBUTE_MOVEMENT_SPEED,
            ENTITY_AREA_EFFECT_CLOUD, ENTITY_ARROW, ENTITY_EGG, ENTITY_ENDER_PEARL,
            ENTITY_EXPERIENCE_BOTTLE, ENTITY_EXPERIENCE_ORB, ENTITY_FALLING_BLOCK,
            ENTITY_FISHING_BOBBER, ENTITY_ITEM, ENTITY_LINGERING_POTION, ENTITY_PLAYER,
            ENTITY_SNOWBALL, ENTITY_SPECTRAL_ARROW, ENTITY_SPLASH_POTION, ENTITY_TNT,
            ENTITY_TRIDENT, PARTICLE_ENTITY_EFFECT,
        },
    },
    herds::{Climate, Species},
    inventory::{HELMET, OTHER_HAND, Stack},
    locator::{self, Mark},
    loose::{Loose, MAX_LOOSE, Pile},
    mobs::{MAX_MOBS, Mob, Mobs},
    monsters::mood,
    pets::most_health,
    shots::{Kind, MAX_SHOTS, Shot, Shots, Tip},
};

/// The number of the detail of an entity that says whether it uses an item.
pub const USES: u8 = 8;

/// How a player holds their body.
const POSE: u8 = 6;
/// The bed that a player sleeps in.
const BED: u8 = 14;

/// Writes the details of a player's entity that say whether they lie in bed.
pub fn write_pose(player: &Player, p: &mut Writer) {
    const POSES: u8 = 20;
    const PLACES: u8 = 11;
    const STANDING: i32 = 0;
    const SLEEPING: i32 = 2;
    const SNEAKING: i32 = 5;
    p.put(&[POSE, POSES]);
    let bed = player.sleeping.map(|sleep| sleep.at);
    p.varint(match bed {
        Some(_) => SLEEPING,
        None if player.crouches() => SNEAKING,
        None => STANDING,
    });
    p.put(&[BED, PLACES]);
    p.bool(bed.is_some());
    if let Some(at) = bed {
        p.i64(pack(at));
    }
}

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
    /// Where the client's bar shows the player.
    mark: Option<Mark>,
}

/// The place of a flag in [`Seen::gear`].
const LOADED_BIT: u32 = 14;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Seen {
    at: [i64; 3],
    /// In 1/256 of a full turn.
    yaw: u8,
    pitch: u8,
    flags: u8,
    /// Changes with the kinds of effects that someone has.
    feels: u8,
    crouches: bool,
    asleep: bool,
    dead: bool,
    life: u8,
    /// See [`Player::use_flags`].
    uses: u8,
    /// What is in the hands, then the armour from the boots up. See [`Seen::gear`].
    gear: [u16; 6],
}

impl Seen {
    fn new(player: &Player) -> Self {
        let angle = |degrees: f32| (degrees.clamp(-1e6, 1e6) * 256.0 / 360.0) as i32 as u8;
        Self {
            at: player.at.map(|c| (c * STEPS) as i64),
            yaw: angle(player.yaw),
            pitch: angle(player.pitch),
            flags: player.flags(),
            feels: (player.effects.kinds()).fold(0, |all, kind| all ^ (kind + 1).wrapping_mul(37)),
            crouches: player.crouches(),
            asleep: player.sleeping.is_some(),
            dead: player.death.is_some(),
            life: player.life,
            uses: player.use_flags(),
            gear: [
                player.inventory.hand(false),
                OTHER_HAND,
                HELMET + 3,
                HELMET + 2,
                HELMET + 1,
                HELMET,
            ]
            .map(|place| Self::gear(player.inventory.get(place))),
        }
    }

    /// Everything about an item that others see: the number, whether it is a loaded crossbow, and
    /// whether it is enchanted.
    fn gear(stack: Stack) -> u16 {
        const { assert!(crate::generated::blocks::ITEMS.len() <= 1 << LOADED_BIT) };
        let flags = u16::from(stack.is_loaded()) | u16::from(stack.is_enchanted()) << 1;
        stack.item | flags << LOADED_BIT
    }

    /// The item as far as others see it.
    fn stack(gear: u16) -> Stack {
        let is_loaded = gear >> LOADED_BIT & 1;
        Stack {
            extra: (LOADED * is_loaded) | (gear >> (LOADED_BIT + 1)),
            ..Stack::new((gear & ((1 << LOADED_BIT) - 1)).into(), 1)
        }
    }
}

impl Others {
    pub const fn new() -> Self {
        Self {
            known: [const { None }; MAX_PLAYERS],
        }
    }

    /// Whether the client sees one of the other players, by the number of the entity.
    pub fn sees(&self, id: i32) -> bool {
        let mut known = self.known.iter().flatten();
        known.any(|known| known.id == id && known.seen.is_some())
    }

    /// Tells the client what changed since the last time, as far as there is space. `is_visible`
    /// gets a player's position, and `has_bar` is about the one that shows where the others are.
    pub fn send(
        &mut self,
        own_slot: usize,
        players: &[Option<Player>; MAX_PLAYERS],
        is_visible: impl Fn(&[f64; 3]) -> bool,
        has_bar: bool,
        out: &mut Writer,
    ) {
        /// More than any of the players below needs.
        const SPACE: usize = 400;
        let own = players[own_slot].as_ref().filter(|_| has_bar);
        for (slot, (known, player)) in self.known.iter_mut().zip(players).enumerate() {
            if slot == own_slot {
                continue;
            }
            if out.space() < SPACE {
                return; // the rest follows next time
            }
            if let Some(old) = known
                && player.as_ref().is_none_or(|p| p.id != old.id)
            {
                old.hide(out);
                locator::show(&mut old.mark, None, &old.uuid, out);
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
                    mark: None,
                }
            });
            let is_near = is_visible(&player.at);
            let own = own.filter(|_| player.is_on_bar());
            let mark = own.map(|own| Mark::new(&own.at, &player.at, is_near));
            locator::show(&mut known.mark, mark, &known.uuid, out);
            let mut now = Seen::new(player);
            if let (Some(_), Some(seen)) = (player.seat, known.seen) {
                now.at = seen.at; // the client moves everyone along with their boat
            }
            if known.seen.is_some_and(|seen| seen.life != now.life) {
                known.hide(out);
            }
            if player.gone || !is_near {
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
        if old.is_none() {
            out.packet(true, |p| {
                p.varint(ADD_ENTITY);
                p.varint(id);
                p.put(&self.uuid);
                p.varint(ENTITY_PLAYER);
                player.at.iter().for_each(|&c| p.f64(c));
                p.u8(0); // stands still
                p.put(&[now.pitch, now.yaw, now.yaw]);
                p.varint(0); // only used by other entities
            });
        }
        // This has to come before the movement. Clients put someone into bed as soon as they hear
        // of it, and if a movement has begun already, they add both: the player floats.
        let looks = |seen: &Seen| {
            let Seen { flags, feels, .. } = *seen;
            (
                flags,
                feels,
                seen.crouches,
                seen.asleep,
                seen.dead,
                seen.uses,
            )
        };
        if old.is_none_or(|old| looks(&old) != looks(&now)) {
            const HEALTH: u8 = 9;
            const ALL_SKIN_LAYERS: u8 = 0x7F;
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(id);
                p.put(&[0, 0, now.flags]);
                write_pose(player, p);
                p.put(&[USES, 0, now.uses]);
                p.put(&[HEALTH, 3]);
                p.f32(if now.dead { 0.0 } else { MAX_HEALTH });
                write_swirls(player.effects.kinds(), p);
                p.put(&[16, 0, ALL_SKIN_LAYERS]);
                p.u8(0xFF); // the end
            });
        }
        match old {
            Some(old) if old.at != now.at => move_player(id, player, &old, &now, out),
            Some(old) if (old.yaw, old.pitch) != (now.yaw, now.pitch) => {
                if player.seat.is_some() {
                    out.packet(true, |p| {
                        p.varint(MOVE_ENTITY_ROT);
                        p.varint(id);
                        p.bool(false); // not on the ground
                        p.put(&[now.yaw, now.pitch]);
                    });
                    turn_head(id, now.yaw, out);
                } else {
                    move_player(id, player, &old, &now, out);
                }
            }
            _ => {}
        }
        show_gear(id, old.map_or([0; 6], |old| old.gear), now.gear, out);
    }
}

/// Shows which items someone wears and holds now, as far as they are not the old ones.
fn show_gear(id: i32, old: [u16; 6], now: [u16; 6], out: &mut Writer) {
    const MORE: u8 = 0x80;
    let mut changed = (0..old.len()).filter(|&i| old[i] != now[i]);
    let Some(mut place) = changed.next() else {
        return;
    };
    out.packet(true, |p| {
        p.varint(SET_EQUIPMENT);
        p.varint(id);
        loop {
            let next = changed.next();
            p.u8(place as u8 | if next.is_some() { MORE } else { 0 });
            Seen::stack(now[place]).write(p);
            let Some(next) = next else { break };
            place = next;
        }
    });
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
        turn_head(id, now.yaw, out);
    }
}

fn turn_head(id: i32, yaw: u8, out: &mut Writer) {
    out.packet(true, |p| {
        p.varint(ROTATE_HEAD);
        p.varint(id);
        p.u8(yaw);
    });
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
        const DISTANCE: u32 = 64;
        let player = pos(*player);
        for (known, item) in self.known.iter_mut().zip(pile.items()) {
            if out.space() < SPACE {
                return; // the rest follows next time
            }
            let is_near = |item: &&Loose| {
                let at = item.spot.cell;
                at.x.abs_diff(player.x).max(at.z.abs_diff(player.z)) < DISTANCE
            };
            let item = item.as_ref().filter(is_near);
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
                    item.spot.exact().iter().for_each(|&c| p.f64(c));
                    p.f32(0.0);
                    p.f32(0.0);
                    p.bool(true); // on the ground
                });
            } else {
                continue;
            }
            show_item(item.id, item.stack, out);
            *known = (number, item.revision);
        }
    }
}

/// Which orbs a client knows: the number of each entity, or 0, and its last revision.
pub struct KnownOrbs([(u16, u8); MAX_ORBS]);

impl KnownOrbs {
    pub const fn new() -> Self {
        Self([(0, 0); _])
    }

    /// Tells the client what changed since the last time. It moves them on its own.
    pub fn send(&mut self, player: &[f64; 3], orbs: &Orbs, out: &mut Writer) {
        const SPACE: usize = 160;
        const DISTANCE: u32 = 64;
        let player = pos(*player);
        for (known, orb) in self.0.iter_mut().zip(orbs.list()) {
            if out.space() < SPACE {
                return; // the rest follows next time
            }
            let is_near = |orb: &&Orb| {
                let at = orb.spot.cell;
                at.x.abs_diff(player.x).max(at.z.abs_diff(player.z)) < DISTANCE
            };
            let orb = orb.as_ref().filter(is_near);
            let now = orb.map_or((0, 0), |orb| (orb.id, orb.revision));
            if *known == now {
                continue;
            }
            let is_new = known.0 != now.0;
            if is_new && known.0 != 0 {
                disappear(known.0, out);
            }
            *known = now;
            let Some(orb) = orb else { continue };
            let (id, at) = (orb.id.into(), orb.spot.exact());
            if is_new {
                add_entity(id, ENTITY_EXPERIENCE_ORB, &at, orb.speed, [0; 3], 0, out);
            } else {
                out.packet(true, |p| {
                    p.varint(ENTITY_POSITION_SYNC);
                    p.varint(id);
                    p.varint(0); // directly
                    at.iter().for_each(|&c| p.f64(c));
                    p.f32(0.0);
                    p.f32(0.0);
                    p.bool(orb.speed == [0.0; 3]); // on the ground
                });
                out.packet(true, |p| {
                    p.varint(SET_ENTITY_MOTION);
                    p.varint(id);
                    write_speed(orb.speed, p);
                });
            }
            out.packet(true, |p| {
                const VALUE: [u8; 2] = [8, 1];
                p.varint(SET_ENTITY_DATA);
                p.varint(id);
                p.put(&VALUE);
                p.varint(orb.value.into());
                p.u8(0xFF); // the end
            });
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
                add_entity(id, ENTITY_FALLING_BLOCK, &at, speed, [0; 3], state, out);
            }
        }
    }
}

/// Which arrows and thrown things a client knows: the number of each entity, or 0, and its last revision.
pub struct KnownShots([(u16, u8); MAX_SHOTS]);

impl KnownShots {
    pub const fn new() -> Self {
        Self([(0, 0); _])
    }

    /// Tells the client what changed since the last time. It lets them fly on its own. `knows` tells
    /// whether it sees a player, because it forgets bobbers of others.
    pub fn send(
        &mut self,
        player: &[f64; 3],
        shots: &Shots,
        knows: impl Fn(u16) -> bool,
        out: &mut Writer,
    ) {
        const SPACE: usize = 160;
        const DISTANCE: f64 = 64.0;
        for (known, shot) in self.0.iter_mut().zip(shots.list()) {
            if out.space() < SPACE {
                return;
            }
            let near = |place: i32, player: f64| (f64::from(place) - player).abs() < DISTANCE;
            let is_near = |a: &&Shot| {
                let is_near = near(a.spot.cell.x, player[0]) && near(a.spot.cell.z, player[2]);
                is_near && (!matches!(a.kind, Kind::Bobber { .. }) || knows(a.by))
            };
            let shot = shot.as_ref().filter(is_near);
            let now = shot.map_or((0, 0), |shot| (shot.id, shot.revision));
            if *known == now {
                continue;
            }
            if known.0 != now.0 && known.0 != 0 {
                disappear(known.0, out);
            }
            let is_new = known.0 != now.0;
            *known = now;
            let Some(shot) = shot else { continue };
            let (id, at) = (shot.id.into(), shot.spot.exact());
            let is_cloud = matches!(shot.kind, Kind::Cloud { .. });
            if is_new {
                let directions = [shot.pitch.byte(), shot.yaw.byte(), 0];
                let by = shot.by.into();
                let kind = match shot.kind {
                    Kind::Arrow if shot.tip == Tip::Spectral => ENTITY_SPECTRAL_ARROW,
                    Kind::Arrow => ENTITY_ARROW,
                    Kind::Snowball => ENTITY_SNOWBALL,
                    Kind::Egg(_) => ENTITY_EGG,
                    Kind::Pearl => ENTITY_ENDER_PEARL,
                    Kind::Bottle => ENTITY_EXPERIENCE_BOTTLE,
                    Kind::Potion(_) => ENTITY_SPLASH_POTION,
                    Kind::Lingering(_) => ENTITY_LINGERING_POTION,
                    Kind::Cloud { .. } => ENTITY_AREA_EFFECT_CLOUD,
                    Kind::Tnt(_) => ENTITY_TNT,
                    Kind::Bobber { .. } => ENTITY_FISHING_BOBBER,
                    Kind::Trident { .. } => ENTITY_TRIDENT,
                };
                add_entity(id, kind, &at, shot.speed, directions, by, out);
            } else if !is_cloud {
                out.packet(true, |p| {
                    p.varint(ENTITY_POSITION_SYNC);
                    p.varint(id);
                    p.varint(0); // directly
                    at.iter().for_each(|&c| p.f64(c));
                    p.f32(shot.yaw.in_degrees());
                    p.f32(shot.pitch.in_degrees());
                    p.bool(shot.stuck);
                });
                out.packet(true, |p| {
                    p.varint(SET_ENTITY_MOTION);
                    p.varint(id);
                    write_speed(shot.speed, p);
                });
            }
            let is_arrow = shot.kind == Kind::Arrow;
            const VISIBLE: i32 = 0xFF << 24;
            const NO_COLOUR: i32 = -1;
            let colour = match shot.tip {
                Tip::Effect(SLOWNESS) => VISIBLE | 0x8B_AFE0,
                Tip::Effect(WEAKNESS) => VISIBLE | 0x48_4D48,
                _ => shot.potion().map_or(NO_COLOUR, |potion| potion.colour),
            };
            let is_special = shot.critical || shot.stuck || shot.fire > 0 || colour != NO_COLOUR;
            if is_arrow && (is_special || !is_new) {
                out.packet(true, |p| {
                    const COLOUR: [u8; 2] = [11, 1];
                    const BURNS: [u8; 2] = [0, 0];
                    const CRITICAL: [u8; 2] = [8, 0];
                    const PASSES: [u8; 2] = [9, 0];
                    const STUCK: [u8; 2] = [10, 8];
                    p.varint(SET_ENTITY_DATA);
                    p.varint(id);
                    p.put(&BURNS);
                    p.bool(shot.fire > 0);
                    if shot.tip != Tip::Spectral {
                        p.put(&COLOUR);
                        p.varint(colour);
                    }
                    p.put(&CRITICAL);
                    p.bool(shot.critical);
                    if shot.is_bolt {
                        p.put(&PASSES);
                        p.u8(shot.passes.saturating_sub(1));
                    }
                    p.put(&STUCK);
                    p.bool(shot.stuck);
                    p.u8(0xFF); // the end
                });
            }
            if let Kind::Trident { extra, loyalty, .. } = shot.kind {
                out.packet(true, |p| {
                    const WAY: [u8; 2] = [8, 0];
                    const THROUGH_WALLS: u8 = 2;
                    const STUCK: [u8; 2] = [10, 8];
                    const LOYALTY: [u8; 2] = [11, 0];
                    const SHINES: [u8; 2] = [12, 8];
                    p.varint(SET_ENTITY_DATA);
                    p.varint(id);
                    p.put(&WAY);
                    p.u8(if shot.returns() { THROUGH_WALLS } else { 0 });
                    p.put(&STUCK);
                    p.bool(shot.stuck);
                    p.put(&LOYALTY);
                    p.u8(loyalty);
                    p.put(&SHINES);
                    p.bool(extra & 1 != 0);
                    p.u8(0xFF); // the end
                });
            }
            if let Kind::Cloud { potion, used } = shot.kind {
                out.packet(true, |p| {
                    const RADIUS: [u8; 2] = [8, 3];
                    const WAITS: [u8; 2] = [9, 8];
                    const LOOKS: [u8; 2] = [10, 16];
                    p.varint(SET_ENTITY_DATA);
                    p.varint(id);
                    p.put(&RADIUS);
                    p.f32(clouds::radius(shot.age, used));
                    p.put(&WAITS);
                    p.bool(shot.age < clouds::WAIT);
                    p.put(&LOOKS);
                    p.varint(PARTICLE_ENTITY_EFFECT);
                    p.i32(clouds::potion(potion).colour);
                    p.u8(0xFF); // the end
                });
            }
            if let Kind::Tnt(fuse) = shot.kind
                && is_new
            {
                let left = u16::from(fuse).saturating_sub(shot.age).max(1);
                out.packet(true, |p| {
                    const FUSE: [u8; 2] = [8, 1];
                    p.varint(SET_ENTITY_DATA);
                    p.varint(id);
                    p.put(&FUSE);
                    p.varint(left.into());
                    p.u8(0xFF); // the end
                });
            }
            if let Kind::Bobber { holds, bites } = shot.kind {
                out.packet(true, |p| {
                    const HOLDS: [u8; 2] = [8, 1];
                    const BITES: [u8; 2] = [9, 8];
                    p.varint(SET_ENTITY_DATA);
                    p.varint(id);
                    p.put(&HOLDS);
                    p.varint(if holds == 0 { 0 } else { i32::from(holds) + 1 });
                    p.put(&BITES);
                    p.bool(bites);
                    p.u8(0xFF); // the end
                });
            }
            let bottle = match shot.kind {
                Kind::Potion(number) => Some((SPLASH_POTION, number)),
                Kind::Lingering(number) => Some((LINGERING_POTION, number)),
                _ => None,
            };
            if let Some((item, number)) = bottle {
                let damage = number.into();
                let one = Stack::one(item);
                show_item(id, Stack { damage, ..one }, out);
            }
            if let Kind::Egg(climate @ (Climate::Cold | Climate::Warm)) = shot.kind {
                let is_cold = climate == Climate::Cold;
                let egg = if is_cold { BLUE_EGG } else { BROWN_EGG };
                show_item(id, Stack::new(egg.into(), 1), out);
            }
        }
    }
}

/// Which boats a client knows.
pub struct KnownBoats([KnownBoat; MAX_BOATS]);

#[derive(Clone, Copy)]
struct KnownBoat {
    /// The number of the entity, or 0.
    id: u16,
    /// The last revision of its place.
    revision: u8,
    looks: u8,
    /// The entities that sit in it.
    crew: [u16; SEATS],
}

impl KnownBoat {
    const NONE: Self = Self {
        id: 0,
        revision: 0,
        looks: 0,
        crew: [0; _],
    };
}

impl KnownBoats {
    pub const fn new() -> Self {
        Self([KnownBoat::NONE; _])
    }

    /// Tells the client what changed since the last time. Returns whether there was enough space
    /// for everything.
    pub fn send(
        &mut self,
        own_slot: usize,
        players: &[Option<Player>; MAX_PLAYERS],
        others: &Others,
        boats: &Boats,
        is_visible: impl Fn(Pos) -> bool,
        out: &mut Writer,
    ) -> bool {
        const SPACE: usize = 200;
        for (known, boat) in self.0.iter_mut().zip(boats.list()) {
            if out.space() < SPACE {
                return false;
            }
            let boat = boat.as_ref().filter(|boat| is_visible(boat.spot.cell));
            let is_new = boat.map_or(0, |boat| boat.id) != known.id;
            if is_new && known.id != 0 {
                disappear(known.id, out);
                *known = KnownBoat::NONE;
            }
            let Some(boat) = boat else { continue };
            let (id, at) = (boat.id.into(), boat.spot.exact());
            let crew = crew(players, boat.id);
            if is_new {
                let directions = [0, boat.yaw.byte(), 0];
                add_entity(id, boat.entity(), &at, [0.0; 3], directions, 0, out);
                // Blows from before don't matter.
                (known.id, known.looks) = (boat.id, boat.looks() & !PADDLES);
            } else if known.revision != boat.revision && crew[0] != Some(own_slot) {
                out.packet(true, |p| {
                    p.varint(ENTITY_POSITION_SYNC);
                    p.varint(id);
                    p.varint(0); // directly
                    at.iter().for_each(|&c| p.f64(c));
                    p.f32(boat.yaw.in_degrees());
                    p.f32(0.0);
                    p.bool(false); // not on the ground
                });
            }
            known.revision = boat.revision;
            let looks = boat.looks();
            if known.looks != looks {
                show_boat(
                    id,
                    boat.damage,
                    looks,
                    (known.looks ^ looks) & !PADDLES != 0,
                    out,
                );
                known.looks = looks;
            }
            let crew = crew.map(|slot| {
                let id = slot
                    .and_then(|slot| players[slot].as_ref())
                    .map_or(0, |p| p.id);
                let is_known = slot == Some(own_slot) || others.sees(id);
                if is_known { id as u16 } else { 0 }
            });
            if known.crew != crew {
                known.crew = crew;
                out.packet(true, |p| {
                    let crew = crew.iter().filter(|&&id| id != 0);
                    p.varint(SET_PASSENGERS);
                    p.varint(id);
                    p.varint(crew.clone().count() as i32);
                    crew.for_each(|&id| p.varint(id.into()));
                });
            }
        }
        true
    }
}

/// The bits of a boat's looks that stand for its paddles.
const PADDLES: u8 = 3;

/// Shows how someone moves the paddles, and how a boat shakes that was hit.
fn show_boat(id: i32, damage: u8, looks: u8, is_hit: bool, out: &mut Writer) {
    const SHAKES: [u8; 2] = [8, 1];
    const SIDE: [u8; 2] = [9, 1];
    const DAMAGE: [u8; 2] = [10, 3];
    const LEFT: [u8; 2] = [11, 8];
    const RIGHT: [u8; 2] = [12, 8];
    const TICKS: i32 = 10;
    out.packet(true, |p| {
        p.varint(SET_ENTITY_DATA);
        p.varint(id);
        if is_hit {
            let blows = looks >> 2;
            p.put(&SHAKES);
            p.varint(TICKS);
            p.put(&SIDE);
            p.varint(if blows.is_multiple_of(2) { 1 } else { -1 });
            p.put(&DAMAGE);
            p.f32(damage.into());
        }
        p.put(&LEFT);
        p.bool(looks & 1 != 0);
        p.put(&RIGHT);
        p.bool(looks & 2 != 0);
        p.u8(0xFF); // the end
    });
}

/// The player that a client belongs to: as the owner of pets, see [`mark`](crate::pets::mark), and
/// the original's number.
pub struct Viewer {
    pub mark: u16,
    pub uuid: [u8; 16],
}

/// Which animals and monsters a client knows.
pub struct KnownMobs {
    /// The number of the entity, or 0, and the last revisions of its place and looks.
    known: [(u16, u8, u8); MAX_MOBS],
    /// For each player, the horse that they sit on, and their own number.
    riders: [(u16, u16); MAX_PLAYERS],
    /// How fast the client's own horse is.
    pace: f32,
}

impl KnownMobs {
    pub const fn new() -> Self {
        Self {
            known: [(0, 0, 0); MAX_MOBS],
            riders: [(0, 0); MAX_PLAYERS],
            pace: 0.0,
        }
    }

    fn knows(&self, mob: u16) -> bool {
        mob != 0 && self.known.iter().any(|known| known.0 == mob)
    }

    /// Tells the client who sits on which horse now. Returns whether there was enough space.
    pub fn send_riders(
        &mut self,
        own_slot: usize,
        players: &[Option<Player>; MAX_PLAYERS],
        others: &Others,
        mobs: &Mobs,
        out: &mut Writer,
    ) -> bool {
        const SPACE: usize = 200;
        let now = core::array::from_fn(|slot| {
            let rider = players[slot]
                .as_ref()
                .filter(|player| player.death.is_none());
            let horse = rider.and_then(|player| Some((player.seat?.id, player.id)));
            let horse = horse
                .filter(|&(horse, id)| self.knows(horse) && (slot == own_slot || others.sees(id)));
            horse.map_or((0, 0), |(horse, id)| (horse, id as u16))
        });
        let own = mobs.get(now[own_slot].0);
        let pace = own.map_or(0.0, |mob| mob.build.pace() * mob.pace());
        if now == self.riders && pace == self.pace {
            return true;
        }
        if out.space() < SPACE {
            return false;
        }
        let mut tell = |horse: u16, riders: &[u16]| {
            out.packet(true, |p| {
                p.varint(SET_PASSENGERS);
                p.varint(horse.into());
                p.varint(riders.len() as i32);
                riders.iter().for_each(|&id| p.varint(id.into()));
            });
        };
        // First those who got off, because someone else may sit there now.
        for (old, now) in self.riders.iter().zip(&now) {
            if old != now && self.knows(old.0) {
                tell(old.0, &[]);
            }
        }
        for (old, now) in self.riders.iter().zip(&now) {
            if old != now && now.0 != 0 {
                tell(now.0, &[now.1]);
            }
        }
        if let Some(mob) = own {
            out.packet(true, |p| {
                let build = &mob.build;
                let all = [
                    (ATTRIBUTE_MOVEMENT_SPEED, pace),
                    (ATTRIBUTE_JUMP_STRENGTH, build.leap()),
                    (ATTRIBUTE_MAX_HEALTH, build.most_health()),
                ];
                p.varint(UPDATE_ATTRIBUTES);
                p.varint(mob.id.into());
                p.varint(all.len() as i32);
                for (attribute, value) in all {
                    p.varint(attribute);
                    p.f64(value.into());
                    p.varint(0); // nothing that changes it
                }
            });
        }
        (self.riders, self.pace) = (now, pace);
        true
    }

    /// Tells the client what changed since the last time, as far as there is space.
    pub fn send(
        &mut self,
        mobs: &Mobs,
        viewer: &Viewer,
        is_visible: impl Fn(Pos) -> bool,
        mut show_tag: impl FnMut(&Mob, bool, &mut Writer),
        out: &mut Writer,
    ) {
        /// A name needs up to 80 bytes, and a lead 10.
        const SPACE: usize = 288;
        for (known, mob) in self.known.iter_mut().zip(mobs.list()) {
            if out.space() < SPACE {
                return;
            }
            let mob = mob.as_ref().filter(|mob| {
                let is_known = mob.id == known.0;
                (is_known || mob.dying == 0) && is_visible(mob.motion.spot.cell)
            });
            let number = mob.map_or(0, |mob| mob.id);
            if known.0 != number && known.0 != 0 {
                disappear(known.0, out);
            }
            let Some(mob) = mob else {
                known.0 = 0;
                continue;
            };
            let now = (number, mob.shown.revision, mob.shown.looks);
            if known.0 != number {
                let shown = &mob.shown;
                let (at, directions) = (mob.shown_at(), [shown.pitch, shown.yaw, shown.head]);
                let kind = mob.species.traits().kind;
                add_entity(mob.id.into(), kind, &at, [0.0; 3], directions, 0, out);
                show_looks(mob, viewer, out);
                show_gear(mob.id.into(), [0; 6], mob.gear.items(), out);
                show_tag(mob, true, out);
            } else {
                if known.1 != now.1 {
                    move_mob(mob, now.1.wrapping_sub(known.1) == 1, out);
                }
                if known.2 != now.2 {
                    show_looks(mob, viewer, out);
                    show_tag(mob, false, out);
                }
            }
            *known = now;
        }
    }
}

/// Shows the name of an animal or monster, and what it is tied to. `holder` is the number of that
/// entity, or 0.
#[inline(never)]
pub(crate) fn show_tag<F: Flash>(
    mob: &Mob,
    is_new: bool,
    holder: i32,
    edits: &mut Edits<'_, F>,
    out: &mut Writer,
) {
    const NAME: [u8; 2] = [2, 6];
    if mob.tag.name != 0 {
        let extra = edits.extra(mob.tag.label());
        out.packet(true, |p| {
            p.varint(SET_ENTITY_DATA);
            p.varint(mob.id.into());
            p.put(&NAME);
            p.bool(true); // there is one
            p.text(&[extra.name()]);
            p.u8(0xFF); // the end
        });
    }
    if holder != 0 || !is_new {
        out.packet(true, |p| {
            p.varint(SET_ENTITY_LINK);
            p.i32(mob.id.into());
            p.i32(holder);
        });
    }
}

fn move_mob(mob: &Mob, is_one_step: bool, out: &mut Writer) {
    let shown = &mob.shown;
    let id = mob.id.into();
    if is_one_step {
        out.packet(true, |p| {
            p.varint(MOVE_ENTITY_POS_ROT);
            p.varint(id);
            p.varint(shown.on_ground.into()); // and no steps in between
            shown.step.iter().for_each(|&c| p.i16(c));
            p.put(&[shown.yaw, shown.pitch]);
        });
    } else {
        out.packet(true, |p| {
            let degrees = |angle: u8| f32::from(angle as i8) * (360.0 / 256.0);
            p.varint(ENTITY_POSITION_SYNC);
            p.varint(id);
            p.varint(0); // directly
            mob.shown_at().iter().for_each(|&c| p.f64(c));
            p.f32(degrees(shown.yaw));
            p.f32(degrees(shown.pitch));
            p.bool(shown.on_ground);
        });
    }
    turn_head(id, shown.head, out);
}

/// Lets coloured swirls appear around someone who has effects.
fn write_swirls(kinds: impl Iterator<Item = u8>, p: &mut Writer) {
    const SWIRLS: [u8; 2] = [10, 17];
    let mut all = [0; effects::MOST];
    let mut count = 0;
    for (place, kind) in all.iter_mut().zip(kinds) {
        *place = effects::colour(kind);
        count += 1;
    }
    p.put(&SWIRLS);
    p.varint(count as i32);
    for &colour in &all[..count] {
        p.varint(PARTICLE_ENTITY_EFFECT);
        p.i32(colour);
    }
}

/// Goats show whether they jump, how they sound, and which horns they have.
fn write_goat(mob: &Mob, p: &mut Writer) {
    use crate::goats::looks;
    const POSES: u8 = 20;
    const JUMPS_FAR: u8 = 6;
    p.put(&[POSE, POSES, if mob.is_flying() { JUMPS_FAR } else { 0 }]);
    let looks = mob.coat.colour;
    let parts = [
        mob.screams(),
        looks & looks::NO_LEFT_HORN == 0,
        looks & looks::NO_RIGHT_HORN == 0,
    ];
    for (number, part) in (18..).zip(parts) {
        p.put(&[number, 8, part.into()]);
    }
}

fn show_looks(mob: &Mob, viewer: &Viewer, out: &mut Writer) {
    // Each value has a number and a type.
    const FLAGS: [u8; 2] = [0, 0];
    const YOUNG: [u8; 2] = [16, 8];
    const COW_KIND: [u8; 2] = [18, 23];
    const PIG_KIND: [u8; 2] = [19, 28];
    const CHICKEN_KIND: [u8; 2] = [18, 30];
    const WOOL: [u8; 2] = [18, 0];
    const SHEARED: u8 = 0x10;
    const HANDS: [u8; 2] = [8, 0];
    const MOOD: [u8; 2] = [15, 0];
    const SWELLING: [u8; 2] = [16, 1];
    const CHARGED: [u8; 2] = [17, 8];
    const CARRIES: [u8; 2] = [16, 15];
    const ANGRY: [u8; 2] = [17, 8];
    const STARED: [u8; 2] = [18, 8];
    const DRINKS: [u8; 2] = [17, 8];
    const SOAKED: [u8; 2] = [18, 8];
    const GOLEM: [u8; 2] = [16, 0];
    const RABBIT_KIND: [u8; 2] = [18, 1];
    out.packet(true, |p| {
        p.varint(SET_ENTITY_DATA);
        p.varint(mob.id.into());
        p.put(&FLAGS);
        const SWIMS: u8 = 0x10;
        let swims = if mob.is_in(mood::SWIMS) { SWIMS } else { 0 };
        p.u8(u8::from(mob.burns()) | mob.effects.flags() | swims);
        write_swirls(mob.effects.kinds(), p);
        if mob.species.is_monster() {
            p.put(&HANDS);
            p.u8(mob.is_in(mood::DRAWS).into());
            p.put(&MOOD);
            p.u8(if mob.is_in(mood::ATTACKS) { 4 } else { 0 });
        } else if !mob.species.is_golem() {
            p.put(&YOUNG);
            p.bool(mob.is_young());
        }
        let coat = &mob.coat;
        let climate = coat.climate as u8;
        match mob.species {
            Species::Chicken => p.put(&[CHICKEN_KIND[0], CHICKEN_KIND[1], climate]),
            Species::Cow => p.put(&[COW_KIND[0], COW_KIND[1], climate]),
            Species::Pig => p.put(&[PIG_KIND[0], PIG_KIND[1], climate]),
            Species::Sheep => {
                p.put(&WOOL);
                p.u8(coat.colour | if coat.sheared { SHEARED } else { 0 });
            }
            Species::Wolf | Species::Cat => write_pet(mob, viewer, p),
            Species::IronGolem => {
                // Clients draw the cracks.
                p.put(&HEALTH);
                p.f32(mob.health);
                p.put(&[GOLEM[0], GOLEM[1], mob.is_built().into()]);
            }
            Species::SnowGolem => {
                const HEAD: u8 = 16;
                let head = if coat.sheared { 0 } else { HEAD };
                p.put(&[GOLEM[0], GOLEM[1], head]);
            }
            Species::Horse => write_horse(mob, p),
            Species::Fox => p.put(&[18, 1, mob.bond.variant, 19, 0, mob.soaked]),
            Species::Rabbit => p.put(&[RABBIT_KIND[0], RABBIT_KIND[1], coat.colour]),
            Species::Goat => write_goat(mob, p),
            Species::PolarBear => p.put(&[18, 8, mob.is_in(mood::REARS).into()]),
            Species::Zombie | Species::Husk | Species::Drowned => {
                p.put(&YOUNG);
                p.bool(mob.is_young());
                p.put(&SOAKED);
                p.bool(mob.soaked >= SHAKES);
            }
            Species::Creeper => {
                p.put(&SWELLING);
                p.varint(if mob.is_in(mood::SWELLS) { 1 } else { -1 });
                p.put(&CHARGED);
                p.bool(mob.is_charged);
            }
            Species::Enderman => {
                p.put(&CARRIES);
                p.varint(mob.carries.into());
                p.put(&ANGRY);
                p.bool(mob.is_in(mood::ATTACKS));
                p.put(&STARED);
                p.bool(mob.is_in(mood::STARED));
            }
            Species::Witch => {
                p.put(&DRINKS);
                p.bool(mob.drinks());
            }
            Species::Skeleton | Species::Stray | Species::Parched | Species::Spider => {}
            Species::Cod | Species::Salmon | Species::Squid => {}
        }
        p.u8(0xFF); // the end
    });
    if mob.species == Species::Horse {
        show_tack(mob, out);
    }
    if mob.species == Species::Fox {
        out.packet(true, |p| {
            p.varint(SET_EQUIPMENT);
            p.varint(mob.id.into());
            p.u8(0); // the main hand
            Seen::stack(mob.mouthful()).write(p);
        });
    }
}

/// Everything that only horses have.
fn write_horse(mob: &Mob, p: &mut Writer) {
    const STATE: [u8; 2] = [18, 0];
    const KIND: [u8; 2] = [19, 1];
    const TAME: u8 = 2;
    let does = |mood: u8, flag: u8| if mob.is_in(mood) { flag } else { 0 };
    let tame = if mob.bond.owner != 0 { TAME } else { 0 };
    p.put(&STATE);
    p.u8(tame | does(mood::GRAZES, 16) | does(mood::REARS, 32) | does(mood::CHEWS, 64));
    p.put(&KIND);
    p.varint(i32::from(mob.coat.colour) | i32::from(mob.bond.variant) << 8);
    p.put(&HEALTH);
    p.f32(mob.health);
}

/// Shows the saddle and the armour of a horse.
fn show_tack(mob: &Mob, out: &mut Writer) {
    const ARMOUR: u8 = 6;
    const SADDLE: u8 = 7;
    const MORE: u8 = 0x80;
    let [saddle, armour] = mob.build.items();
    out.packet(true, |p| {
        p.varint(SET_EQUIPMENT);
        p.varint(mob.id.into());
        p.u8(ARMOUR | MORE);
        Seen::stack(armour).write(p);
        p.u8(SADDLE);
        Seen::stack(saddle).write(p);
    });
}

/// The health of someone, as a number with a point.
const HEALTH: [u8; 2] = [9, 3];

/// Everything that only wolves and cats have.
fn write_pet(mob: &Mob, viewer: &Viewer, p: &mut Writer) {
    const STATE: [u8; 2] = [18, 0];
    const OWNER: [u8; 2] = [19, 13];
    const BEGS: [u8; 2] = [20, 8];
    const WOLF_COLLAR: [u8; 2] = [21, 1];
    const WOLF_ANGER: [u8; 2] = [22, 2];
    const WOLF_KIND: [u8; 2] = [23, 25];
    const CAT_KIND: [u8; 2] = [20, 21];
    const CAT_COLLAR: [u8; 2] = [23, 1];
    let bond = &mob.bond;
    let (is_tame, colour) = (bond.owner != 0, mob.coat.colour);
    p.put(&STATE);
    p.u8(u8::from(bond.sits) | u8::from(is_tame) << 2);
    // It only matters to the owner who that is.
    let is_own = is_tame && bond.owner == viewer.mark;
    p.put(&OWNER);
    p.bool(is_own);
    if is_own {
        p.put(&viewer.uuid);
    }
    if mob.species == Species::Cat {
        p.put(&[CAT_KIND[0], CAT_KIND[1], bond.variant]);
        p.put(&[CAT_COLLAR[0], CAT_COLLAR[1], colour]);
        return;
    }
    p.put(&[BEGS[0], BEGS[1], bond.begs.into()]);
    p.put(&[WOLF_COLLAR[0], WOLF_COLLAR[1], colour]);
    p.put(&WOLF_ANGER);
    match mob.is_in(mood::ATTACKS) {
        // The time when it ends, far in the future.
        true => p.put(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F]),
        false => p.u8(0),
    }
    p.put(&[WOLF_KIND[0], WOLF_KIND[1], bond.variant]);
    // The tail shows how healthy it is. Clients don't know that tame wolves can have more.
    let part = mob.health / most_health(mob.species, bond, &mob.build);
    p.put(&HEALTH);
    p.f32(mob.species.traits().health * part);
}

fn appear(item: &Loose, out: &mut Writer) {
    let at = item.spot.exact();
    add_entity(item.id, ENTITY_ITEM, &at, item.speed, [0; 3], 0, out);
}

/// Tells the client which item an entity is.
fn show_item(id: i32, stack: Stack, out: &mut Writer) {
    out.packet(true, |p| {
        const STACK: [u8; 2] = [8, 7];
        p.varint(SET_ENTITY_DATA);
        p.varint(id);
        p.put(&STACK);
        stack.write(p);
        p.u8(0xFF); // the end
    });
}

pub(crate) fn disappear(number: u16, out: &mut Writer) {
    out.packet(true, |p| {
        p.varint(REMOVE_ENTITIES);
        p.varint(1);
        p.varint(number.into());
    });
}

/// The directions are pitch, yaw and that of the head.
fn add_entity(
    id: i32,
    kind: i32,
    at: &[f64; 3],
    speed: [f32; 3],
    directions: [u8; 3],
    details: i32,
    out: &mut Writer,
) {
    out.packet(true, |p| {
        describe_entity(id, kind, at, speed, directions, details, p);
    });
}

/// Writes the contents of a packet about a new entity.
pub(crate) fn describe_entity(
    id: i32,
    kind: i32,
    at: &[f64; 3],
    speed: [f32; 3],
    directions: [u8; 3],
    details: i32,
    p: &mut Writer,
) {
    p.varint(ADD_ENTITY);
    p.varint(id);
    p.put(&[0; 12]); // the rest of an ID that only has to be unique
    p.i32(id);
    p.varint(kind);
    at.iter().for_each(|&c| p.f64(c));
    write_speed(speed, p);
    p.put(&directions);
    p.varint(details);
}

/// Writes a speed of up to 3 blocks per tick, with 15 bits in each direction.
pub fn write_speed(speed: [f32; 3], p: &mut Writer) {
    const MOST: f32 = 32766.0;
    let fastest = speed.iter().fold(0.0, |most: f32, c| most.max(c.abs()));
    let scale = match fastest {
        ..=1.0 => 1,
        ..=2.0 => 2,
        _ => 3,
    };
    if speed.iter().all(|c| c.abs() < 0.0001) {
        return p.u8(0);
    }
    let pack = |c: f32| (((c / scale as f32).clamp(-1.0, 1.0) * 0.5 + 0.5) * MOST + 0.5) as u64;
    let [x, y, z] = speed.map(pack);
    let bits = scale | x << 3 | y << 18 | z << 33;
    p.put(&[bits as u8, (bits >> 8) as u8]);
    p.i32((bits >> 16) as i32);
}

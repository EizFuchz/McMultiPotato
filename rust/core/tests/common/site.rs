//! A player in survival mode on a platform, and helpers to look at what happens there.

use mc_core::{
    blocks::{Blocks, Pos},
    bytes::{Put, Reader},
    extras::Extra,
    generated::ids::{
        block,
        packet::play::{clientbound, serverbound},
    },
    inventory::Stack,
};

use super::client::{Packet, Ram, SharedGame, TestClient, start};

pub type At = (i32, i32, i32);

pub const FINISH: i32 = 3;

/// A player on a stone platform high up in the air.
pub struct Site {
    pub game: SharedGame,
    pub client: TestClient,
    /// The block below the player.
    pub floor: At,
}

impl Site {
    pub fn new() -> Self {
        Self::on(&Ram::new())
    }

    pub fn on(flash: &Ram) -> Self {
        let game = start(flash);
        let mut client = TestClient::enter(&game, "Tester_1");
        let (x, _, z) = game.borrow().spawn;
        let floor = (x, 200, z);
        for dx in -4..=4 {
            for dz in -4..=4 {
                put(&game, (x + dx, 200, z + dz), block::STONE);
            }
        }
        client.command("gamemode survival");
        client.stand(above(floor), 0.0, 0.0);
        client.read();
        Self {
            game,
            client,
            floor,
        }
    }

    pub fn give(&mut self, slot: usize, item: u16, count: i32) {
        let mut game = self.game.borrow_mut();
        let inventory = &mut game.players[0].as_mut().unwrap().inventory;
        inventory.put(slot, Stack::new(item.into(), count));
    }

    /// Gives a player something with enchantments.
    pub fn charm(&self, player: usize, slot: usize, item: u16, all: &[(u8, u8)]) {
        let mut game = self.game.borrow_mut();
        let mut extra = Extra::default();
        for &(kind, level) in all {
            assert!(extra.enchantments.set(kind, level));
        }
        let stack = Stack::new(item.into(), 1);
        let stack = game.world.edits.with_extra(stack, &extra).unwrap().unwrap();
        let player = game.players[player].as_mut().unwrap();
        player.inventory.put(slot, stack);
    }

    pub fn slot(&self, slot: usize) -> Stack {
        let game = self.game.borrow();
        game.players[0].as_ref().unwrap().inventory.get(slot)
    }

    /// How many of an item the player carries.
    pub fn count(&self, item: u16) -> u32 {
        let slots = (5..46).map(|slot| self.slot(slot));
        let counts = slots.filter(|stack| stack.item == item);
        counts.map(|stack| u32::from(stack.count)).sum()
    }

    pub fn health(&self) -> (f32, u8) {
        let game = self.game.borrow();
        let body = &game.players[0].as_ref().unwrap().body;
        (body.health, body.food)
    }

    /// Whether the player has made one of the advancements.
    pub fn has_done(&self, feat: usize) -> bool {
        let game = self.game.borrow();
        game.players[0].as_ref().unwrap().feats >> feat & 1 != 0
    }

    pub fn beside(&self, dx: i32, dy: i32, dz: i32) -> At {
        let (x, y, z) = self.floor;
        (x + dx, y + dy, z + dz)
    }

    /// Breaks a block like a player who holds the button for as long as it takes. Returns the
    /// number of ticks.
    pub fn dig(&mut self, at: At, seconds: f32) -> u32 {
        let ticks = (seconds * 20.0).round() as u32;
        self.client.dig(at);
        self.client.wait(ticks);
        assert_ne!(look(&self.game, at), block::AIR, "too fast");
        self.client.act(FINISH, at);
        self.client.wait(1);
        assert_eq!(look(&self.game, at), block::AIR, "too slow");
        ticks
    }
}

pub fn above((x, y, z): At) -> [f64; 3] {
    [f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5]
}

pub fn look(game: &SharedGame, (x, y, z): At) -> u16 {
    game.borrow_mut().world.block(Pos { x, y, z })
}

pub fn put(game: &SharedGame, (x, y, z): At, state: u16) {
    let world = &mut game.borrow_mut().world;
    world.set(Pos { x, y, z }, state).unwrap();
}

pub fn find(packets: &[Packet], id: i32) -> Option<Reader<'_>> {
    let packet = packets.iter().find(|packet| packet.0 == id);
    packet.map(|(_, contents)| Reader(contents))
}

/// Clicks in a window. `guess` is what the client expects: slots with item and count.
pub fn click(
    client: &mut TestClient,
    [container, update]: [i32; 2],
    (slot, button, mode): (i16, u8, i32),
    guess: &[(i16, u16, i32)],
    cursor: (u16, i32),
) {
    client.write(serverbound::CONTAINER_CLICK, |p| {
        p.varint(container);
        p.varint(update);
        p.i16(slot);
        p.u8(button);
        p.varint(mode);
        p.varint(guess.len() as i32);
        let stack = |p: &mut mc_core::bytes::Writer, item: u16, count| {
            p.bool(count > 0);
            if count > 0 {
                p.varint(item.into());
                p.varint(count);
                p.put(&[0, 0]);
            }
        };
        for &(slot, item, count) in guess {
            p.i16(slot);
            stack(p, item, count);
        }
        stack(p, cursor.0, cursor.1);
    });
}

/// The updates of slots in these packets: container, update, slot, item and count.
pub fn updates(packets: &[Packet]) -> Vec<(i32, i32, i16, u16, i32)> {
    let slots = packets.iter();
    let slots = slots.filter(|p| p.0 == clientbound::CONTAINER_SET_SLOT);
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        let (container, update) = (p.varint().unwrap(), p.varint().unwrap());
        let (slot, count) = (p.i16().unwrap(), p.varint().unwrap());
        let item = if count > 0 { p.varint().unwrap() } else { 0 };
        (container, update, slot, item as u16, count)
    };
    slots.map(read).collect()
}

//! Two players who fight.

use mc_core::{
    bytes::Put, game::Player, generated::ids::packet::play::serverbound, inventory::Stack,
};

use super::{
    client::{Packet, TestClient},
    site::{Site, above},
};

/// The first player looks to the south, at the other one.
pub const SOUTH: f32 = 0.0;
pub const NORTH: f32 = 180.0;
pub const HAND: usize = 36;

/// Two players in survival mode, who stand two blocks apart.
pub struct Duel {
    pub site: Site,
    pub other: TestClient,
}

impl Duel {
    pub fn new() -> Self {
        let mut site = Site::new();
        let mut other = TestClient::enter(&site.game, "Tester_2");
        other.command("gamemode survival");
        other.stand(above(site.beside(0, 0, 2)), NORTH, 0.0);
        site.client.stand(above(site.floor), SOUTH, 0.0);
        let mut duel = Self { site, other };
        duel.wait(20);
        duel
    }

    /// Lets time pass, and returns what both clients were told.
    pub fn wait(&mut self, ticks: u32) -> [Vec<Packet>; 2] {
        let own = self.site.client.wait(ticks);
        self.other.now = self.site.client.now;
        let other = self.other.read();
        let alive = |p: &mut mc_core::bytes::Writer| p.i64(0);
        self.other.write(serverbound::KEEP_ALIVE, alive);
        [own, other]
    }

    pub fn give(&mut self, player: usize, slot: usize, item: u16) {
        let count = i32::from(item != 0);
        self.with(player, |p| {
            p.inventory.put(slot, Stack::new(item.into(), count));
        });
    }

    pub fn with<T>(&self, player: usize, act: impl FnOnce(&mut Player) -> T) -> T {
        act(self.site.game.borrow_mut().players[player]
            .as_mut()
            .unwrap())
    }

    /// The first player hits the other one.
    pub fn hit(&mut self) {
        let id = self.with(1, |other| other.id);
        self.site
            .client
            .write(serverbound::ATTACK, |p| p.varint(id));
        self.site.client.write(serverbound::PUNCH, |_| {});
    }

    /// Hits at full strength, and returns how much that hurts and what the clients were told.
    pub fn strong_hit(&mut self) -> (f32, [Vec<Packet>; 2]) {
        self.with(1, |other| {
            (other.body.health, other.body.food) = (20.0, 17);
        });
        self.wait(40);
        self.hit();
        let left = self.with(1, |other| other.body.health);
        (20.0 - left, self.wait(1))
    }

    pub fn damage_of(&self, player: usize, slot: usize) -> u16 {
        self.with(player, |p| p.inventory.get(slot).damage)
    }

    pub fn wear(&mut self, player: usize, armour: [u16; 4]) {
        for (i, item) in armour.into_iter().enumerate() {
            self.give(player, 5 + i, item);
        }
    }

    /// The other player holds up what is in the left hand.
    pub fn raise_shield(&mut self) {
        self.other.write(serverbound::USE_ITEM, |p| {
            p.varint(1);
            p.varint(100);
            p.f32(NORTH);
            p.f32(0.0);
        });
    }
}

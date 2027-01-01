//! The bar that shows where the other players are, and how safe those are who have just joined.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{Site, above},
};
use mc_core::{
    bytes::{Put, Reader},
    difficulty::Difficulty,
    game::Player,
    generated::ids::{
        block, item,
        packet::play::{clientbound, serverbound},
    },
    inventory::Stack,
};

/// What a client shows after a packet about its bar.
#[derive(Debug, PartialEq)]
enum Shows {
    Block(i32, i32, i32),
    Chunk(i32, i32),
    /// In degrees, like a player's look.
    Direction(f32),
    Nothing,
}

/// All packets about the bar: whose mark it is, what is done with it, and what the client shows.
fn marks(packets: &[Packet]) -> Vec<(u8, i32, Shows)> {
    let about_bar = packets.iter().filter(|p| p.0 == clientbound::WAYPOINT);
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        let action = p.varint().unwrap();
        assert_eq!(p.u8(), Some(1), "has a UUID and no name");
        let uuid = p.uuid().unwrap();
        assert_eq!(p.string(), Some("minecraft:default"));
        assert_eq!(p.u8(), Some(0), "no colour");
        let mut number = || p.varint().unwrap();
        let shows = match number() {
            0 => Shows::Nothing,
            1 => Shows::Block(number(), number(), number()),
            2 => Shows::Chunk(number(), number()),
            3 => Shows::Direction(p.f32().unwrap().to_degrees()),
            other => panic!("unknown kind of mark: {other}"),
        };
        assert!(p.0.is_empty());
        (uuid[0], action, shows)
    };
    about_bar.map(read).collect()
}

const ADD: i32 = 0;
const REMOVE: i32 = 1;
const MOVE: i32 = 2;

/// Two players beside each other. Both already know where the other one is.
struct Pair {
    site: Site,
    other: TestClient,
}

impl Pair {
    fn new() -> Self {
        Self::on(&Ram::new())
    }

    fn on(flash: &Ram) -> Self {
        let site = Site::on(flash);
        let mut other = TestClient::enter(&site.game, "Tester_2");
        other.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
        let mut pair = Self { site, other };
        pair.wait();
        pair
    }

    /// Lets a moment pass. Returns what the first player's client was told about its bar.
    fn wait(&mut self) -> Vec<(u8, i32, Shows)> {
        let packets = self.site.client.wait(2);
        self.other.now = self.site.client.now;
        self.other.read();
        self.other.write(serverbound::KEEP_ALIVE, |p| p.i64(0));
        marks(&packets)
    }

    fn change(&mut self, act: impl FnOnce(&mut Player)) -> Vec<(u8, i32, Shows)> {
        act(self.site.game.borrow_mut().players[1].as_mut().unwrap());
        self.wait()
    }

    fn goes_to(&mut self, at: [f64; 3]) -> Vec<(u8, i32, Shows)> {
        self.other.stand(at, 0.0, 0.0);
        self.wait()
    }
}

#[test]
fn the_bar_shows_where_others_are() {
    let mut site = Site::new();
    let (x, y, z) = site.floor;
    let [own_x, own_y, own_z] = above(site.floor);
    assert_eq!(marks(&site.client.wait(5)), [], "nobody else is there");

    let mut other = TestClient::on(&site.game, "Tester_2");
    let (_, first) = other.join();
    assert_eq!(marks(&first), [(b'1', ADD, Shows::Block(x, y + 1, z))]);
    other.stand([own_x + 3.0, own_y, own_z], 0.0, 0.0);
    let told = marks(&site.client.wait(2));
    assert_eq!(told, [(b'2', ADD, Shows::Block(x + 3, y + 1, z))]);
    other.now = site.client.now;
    assert_eq!(marks(&other.read()), [], "it knows that already");

    let mut pair = Pair { site, other };
    // Only another block makes a difference, and only another chunk if it is far away.
    assert_eq!(pair.goes_to([own_x + 3.2, own_y, own_z]), []);
    let told = pair.goes_to([own_x + 4.0, own_y, own_z]);
    assert_eq!(told, [(b'2', MOVE, Shows::Block(x + 4, y + 1, z))]);
    let chunk = ((x + 200) >> 4, z >> 4);
    let middle = f64::from(chunk.0 * 16) + 8.0;
    let told = pair.goes_to([middle, own_y, own_z]);
    assert_eq!(told, [(b'2', ADD, Shows::Chunk(chunk.0, chunk.1))]);
    assert_eq!(pair.goes_to([middle + 4.0, own_y, own_z]), []);
    let told = pair.goes_to([middle + 16.0, own_y, own_z]);
    assert_eq!(told, [(b'2', MOVE, Shows::Chunk(chunk.0 + 1, chunk.1))]);

    // Very far away, there is only a direction.
    let direction = |told: Vec<(u8, i32, Shows)>| match told[..] {
        [(b'2', action, Shows::Direction(degrees))] => (action, degrees),
        _ => panic!("not one direction: {told:?}"),
    };
    let near = |a: f32, b: f32| ((a - b + 540.0) % 360.0 - 180.0).abs() < 0.5;
    let (action, east) = direction(pair.goes_to([own_x + 1000.0, own_y, own_z]));
    assert!(action == ADD && near(east, -90.0), "{east}");
    assert_eq!(pair.goes_to([own_x + 1000.0, own_y, own_z + 3.0]), []);
    let (action, south) = direction(pair.goes_to([own_x, own_y, own_z + 1000.0]));
    assert!(action == MOVE && near(south, 0.0), "{south}");
    let (_, back) = direction(pair.goes_to([own_x - 800.0, own_y, own_z - 800.0]));
    assert!(near(back, 135.0), "{back}");

    let told = pair.goes_to([own_x + 1.0, own_y, own_z]);
    assert_eq!(told, [(b'2', ADD, Shows::Block(x + 1, y + 1, z))]);
    pair.site.game.borrow_mut().leave(1);
    let told = marks(&pair.site.client.wait(2));
    assert_eq!(told, [(b'2', REMOVE, Shows::Nothing)]);
}

#[test]
fn players_can_hide_from_the_bar() {
    let mut pair = Pair::new();
    let gone = [(b'2', REMOVE, Shows::Nothing)];
    let (x, y, z) = pair.site.beside(2, 1, 0);
    let back = [(b'2', ADD, Shows::Block(x, y, z))];

    assert_eq!(pair.change(|p| p.sneaking = true), gone);
    // In the air, this key means to fly down.
    assert_eq!(pair.change(|p| p.flying = true), back);
    assert_eq!(pair.change(|p| p.flying = false), gone);
    assert_eq!(pair.change(|p| p.sneaking = false), back);

    for worn in [
        item::CARVED_PUMPKIN,
        item::SKELETON_SKULL,
        item::PLAYER_HEAD,
        item::PIGLIN_HEAD,
    ] {
        let wear = |item: u16| move |p: &mut Player| p.inventory.put(5, Stack::new(item.into(), 1));
        assert_eq!(pair.change(wear(worn)), gone);
        assert_eq!(pair.change(wear(item::IRON_HELMET)), back);
    }

    pair.other.command("effect give @s invisibility");
    assert_eq!(pair.wait(), gone);
    pair.other.command("effect clear");
    assert_eq!(pair.wait(), back);

    // The dead disappear after a second, and come back at the spawn point.
    pair.other.command("gamemode survival");
    pair.other.command("kill");
    let told: Vec<_> = (0..15).flat_map(|_| pair.wait()).collect();
    assert_eq!(told, gone);
    pair.other
        .write(serverbound::CLIENT_COMMAND, |p| p.varint(0));
    let told = pair.wait();
    assert!(matches!(told[..], [(b'2', ADD, Shows::Block(..))]));
}

#[test]
fn the_world_can_do_without_the_bar() {
    let flash = Ram::new();
    let mut pair = Pair::on(&flash);
    pair.other.command("gamerule locator_bar false");
    assert_eq!(pair.wait(), [(b'2', REMOVE, Shows::Nothing)]);
    assert_eq!(pair.goes_to(above(pair.site.beside(3, 0, 0))), []);

    // This outlasts a restart, and the other rules stay what they were.
    (0..2).for_each(|slot| pair.site.game.borrow_mut().leave(slot));
    drop(pair);
    let mut pair = Pair::on(&flash);
    let clock = pair.site.game.borrow().clock;
    assert!(!clock.locator_bar && !clock.keep_inventory && clock.difficulty == Difficulty::Normal);
    assert_eq!(pair.goes_to(above(pair.site.beside(3, 0, 0))), []);
    pair.other.command("gamerule locatorBar true");
    let (x, y, z) = pair.site.beside(3, 1, 0);
    assert_eq!(pair.wait(), [(b'2', ADD, Shows::Block(x, y, z))]);
}

/// A player in survival mode joins in a fire. Returns how many ticks pass until it hurts, if the
/// client needs some time to load the world.
fn safe_ticks(loads: Option<u32>) -> u32 {
    let flash = Ram::new();
    let site = Site::on(&flash);
    common::site::put(&site.game, site.beside(0, 1, 0), block::LAVA);
    let game = site.game.clone();
    game.borrow_mut().leave(0);
    let mut client = TestClient::on(&game, "Tester_1");
    client.now = site.client.now;
    client.join_unchecked();
    client.write(serverbound::ACCEPT_TELEPORTATION, |p| p.varint(1));
    let hurt = (0..1000).find(|&tick| {
        if loads == Some(tick) {
            client.write(serverbound::PLAYER_LOADED, |_| {});
        }
        client.wait(1);
        let game = game.borrow();
        game.players[0].as_ref().unwrap().body.health < 20.0
    });
    hurt.expect("nothing hurts the player")
}

#[test]
fn nothing_hurts_players_who_have_just_joined() {
    /// Surroundings are only checked that often.
    const CHECK: u32 = 10;
    let near = |ticks: u32, expected: u32| (expected..=expected + CHECK + 1).contains(&ticks);
    let (quick, slow) = (safe_ticks(Some(20)), safe_ticks(Some(200)));
    assert!(near(quick, 20 + 100), "{quick}");
    assert!(near(slow, 200 + 100), "{slow}");
    // Whoever never says that the world is there is not safe for ever.
    let never = safe_ticks(None);
    assert!(near(never, 600), "{never}");
}

#[test]
fn whoever_fights_is_not_safe_any_more() {
    let mut pair = Pair::new();
    pair.site.client.stand(above(pair.site.floor), -90.0, 0.0);
    pair.other.command("gamemode survival");
    let id = pair.site.game.borrow().players[1].as_ref().unwrap().id;
    let safe = |pair: &Pair| {
        let game = pair.site.game.borrow();
        game.players[0].as_ref().unwrap().safe_until.is_some()
    };
    let until = Some(u32::MAX);
    pair.site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .safe_until = until;
    pair.site
        .client
        .write(serverbound::ATTACK, |p| p.varint(1000));
    assert!(safe(&pair), "there was nobody");
    pair.site
        .client
        .write(serverbound::ATTACK, |p| p.varint(id));
    assert!(!safe(&pair));
}

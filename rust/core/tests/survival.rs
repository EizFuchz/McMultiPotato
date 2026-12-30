//! Digging, crafting, eating and dying.

mod common;

use common::client::{Packet, Ram, SharedGame, TestClient, start};
use mc_core::{
    blocks::{Blocks, Pos},
    bytes::{Put, Reader},
    game::Mode,
    generated::ids::{
        block, item,
        packet::play::{clientbound, serverbound},
        registry::{
            DAMAGE_DROWN, DAMAGE_FALL, DAMAGE_FALLING_ANVIL, DAMAGE_IN_WALL, ENTITY_FALLING_BLOCK,
            ENTITY_ITEM, MENU_CRAFTING,
        },
    },
    inventory::Stack,
    items::Item,
};

type At = (i32, i32, i32);

const ABORT: i32 = 2;
const FINISH: i32 = 3;
const DROP_ONE: i32 = 5;
const UP: i32 = 1;

/// A player on a stone platform high up in the air.
struct Site {
    game: SharedGame,
    client: TestClient,
    /// The block below the player.
    floor: At,
}

impl Site {
    fn new() -> Self {
        Self::on(&Ram::new())
    }

    fn on(flash: &Ram) -> Self {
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

    fn give(&mut self, slot: usize, item: u16, count: i32) {
        let mut game = self.game.borrow_mut();
        let inventory = &mut game.players[0].as_mut().unwrap().inventory;
        inventory.put(slot, Stack::new(item.into(), count));
    }

    fn slot(&self, slot: usize) -> Stack {
        let game = self.game.borrow();
        game.players[0].as_ref().unwrap().inventory.get(slot)
    }

    /// How many of an item the player carries.
    fn count(&self, item: u16) -> u32 {
        let slots = (5..46).map(|slot| self.slot(slot));
        let counts = slots.filter(|stack| stack.item == item);
        counts.map(|stack| u32::from(stack.count)).sum()
    }

    fn health(&self) -> (f32, u8) {
        let game = self.game.borrow();
        let body = &game.players[0].as_ref().unwrap().body;
        (body.health, body.food)
    }

    fn beside(&self, dx: i32, dy: i32, dz: i32) -> At {
        let (x, y, z) = self.floor;
        (x + dx, y + dy, z + dz)
    }

    /// Breaks a block like a player who holds the button for as long as it takes. Returns the
    /// number of ticks.
    fn dig(&mut self, at: At, seconds: f32) -> u32 {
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

fn above((x, y, z): At) -> [f64; 3] {
    [f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5]
}

fn look(game: &SharedGame, (x, y, z): At) -> u16 {
    game.borrow_mut().world.block(Pos { x, y, z })
}

fn put(game: &SharedGame, (x, y, z): At, state: u16) {
    let world = &mut game.borrow_mut().world;
    world.set(Pos { x, y, z }, state).unwrap();
}

fn find(packets: &[Packet], id: i32) -> Option<Reader<'_>> {
    let packet = packets.iter().find(|packet| packet.0 == id);
    packet.map(|(_, contents)| Reader(contents))
}

#[test]
fn modes_are_kept() {
    let flash = Ram::new();
    let game = start(&flash);
    let mode_at_login = |game: &SharedGame| {
        let mut client = TestClient::on(game, "Tester_1");
        let (_, first) = client.join();
        let mut login = find(&first, clientbound::LOGIN).unwrap();
        login.take(4 + 1 + 1).unwrap();
        login.string().unwrap();
        login.take(3 + 3 + 1).unwrap();
        login.string().unwrap();
        login.i64().unwrap();
        (client, login.varint().unwrap())
    };
    let (mut client, mode) = mode_at_login(&game);
    assert_eq!(mode, 1, "building is what new players start with");
    client.command("gamemode survival");
    let packets = client.read();
    let mut event = find(&packets, clientbound::GAME_EVENT).unwrap();
    assert_eq!((event.u8(), event.f32()), (Some(3), Some(0.0)));
    assert!(find(&packets, clientbound::PLAYER_INFO_UPDATE).is_some());
    client.write(serverbound::PLAYER_ABILITIES, |p| p.u8(2));
    assert!(!game.borrow().players[0].as_ref().unwrap().flying);
    client.command("gamemode adventure");
    let packets = client.read();
    assert!(find(&packets, clientbound::SYSTEM_CHAT).is_some());
    client.session.leave(&mut game.borrow_mut());

    let (mut client, mode) = mode_at_login(&start(&flash));
    assert_eq!(mode, 0);
    let slot = |p: &mut mc_core::bytes::Writer| {
        p.i16(36);
        p.put(&[1, 1, 0, 0]);
    };
    client.write(serverbound::SET_CREATIVE_MODE_SLOT, slot);
    let inventory = |client: &TestClient| {
        let game = client.game.borrow();
        game.players[0].as_ref().unwrap().inventory.held()
    };
    assert!(inventory(&client).is_empty(), "nothing is free in survival");
    client.command("gamemode creative");
    client.write(serverbound::SET_CREATIVE_MODE_SLOT, slot);
    assert_eq!(inventory(&client), Stack::new(1, 1));
}

/// The times are from the Minecraft Wiki.
#[test]
fn digging_takes_time_and_leaves_items() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    put(&site.game, at, block::STONE);
    assert_eq!(site.dig(at, 7.5), 150, "by hand");
    site.client.wait(20);
    assert_eq!(site.count(item::COBBLESTONE), 0, "needs a pickaxe");

    let cases = [
        (
            block::STONE,
            item::WOODEN_PICKAXE,
            1.15,
            item::COBBLESTONE,
            1,
        ),
        (
            block::STONE,
            item::DIAMOND_PICKAXE,
            0.3,
            item::COBBLESTONE,
            1,
        ),
        (block::OAK_LOG, item::STONE_AXE, 0.75, item::OAK_LOG, 1),
        (block::DIRT, 0, 0.75, item::DIRT, 1),
        (block::DIRT, item::IRON_SHOVEL, 0.15, item::DIRT, 1),
        (
            block::OBSIDIAN,
            item::DIAMOND_PICKAXE,
            9.4,
            item::OBSIDIAN,
            1,
        ),
        (
            block::DIAMOND_ORE,
            item::IRON_PICKAXE,
            0.75,
            item::DIAMOND,
            1,
        ),
        (block::GLASS, 0, 0.45, item::GLASS, 0),
        (block::GLOWSTONE, 0, 0.45, item::GLOWSTONE_DUST, 2),
    ];
    for (state, tool, seconds, drop, count) in cases {
        put(&site.game, at, state);
        site.give(36, tool, i32::from(tool != 0));
        let before = site.count(drop);
        site.dig(at, seconds);
        let used = u16::from(tool != 0);
        assert_eq!(site.slot(36).damage, used, "the tool wears out");
        site.give(36, 0, 0);
        site.client.wait(30);
        let found = site.count(drop) - before;
        assert!(found >= count && found <= 2 * count, "{found} of {drop}");
    }

    // Letting go and starting again takes the full time. The last hit breaks the tool.
    put(&site.game, at, block::STONE);
    let mut old = Stack::new(item::WOODEN_PICKAXE.into(), 1);
    old.damage = Item::of(item::WOODEN_PICKAXE).durability - 1;
    let set = |site: &Site, stack| {
        let mut game = site.game.borrow_mut();
        game.players[0].as_mut().unwrap().inventory.put(36, stack);
    };
    set(&site, old);
    site.client.dig(at);
    site.client.wait(20);
    site.client.act(ABORT, at);
    site.client.dig(at);
    site.client.wait(5);
    site.client.act(FINISH, at); // much too early
    site.client.wait(10);
    assert_eq!(look(&site.game, at), block::STONE);
    let packets = site.client.wait(10);
    assert_eq!(
        look(&site.game, at),
        block::AIR,
        "it breaks when it is time"
    );
    assert!(site.slot(36).is_empty());
    let mut event = find(&packets, clientbound::ENTITY_EVENT).unwrap();
    assert_eq!((event.i32(), event.u8()), (Some(1), Some(47)));

    put(&site.game, at, block::BEDROCK);
    site.client.dig(at);
    site.client.wait(400);
    site.client.act(FINISH, at);
    site.client.wait(5);
    assert_eq!(look(&site.game, at), block::BEDROCK);
}

#[test]
fn others_see_cracks_and_items() {
    let mut site = Site::new();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    let at = site.beside(2, 1, 0);
    put(&site.game, at, block::STONE);
    site.give(36, item::STONE_PICKAXE, 1);
    other.read();
    site.client.dig(at);
    site.client.wait(5);
    other.now = site.client.now;
    let packets = other.read();
    let mut cracks = find(&packets, clientbound::BLOCK_DESTRUCTION).unwrap();
    assert_eq!(cracks.varint(), Some(1));
    cracks.i64().unwrap();
    assert!((1..9).contains(&cracks.u8().unwrap()));
    site.client.wait(7);
    site.client.act(FINISH, at);
    site.client.wait(1);
    other.now = site.client.now;
    let packets = other.read();
    let mut sound = find(&packets, clientbound::LEVEL_EVENT).unwrap();
    assert_eq!(sound.i32(), Some(2001));
    sound.i64().unwrap();
    assert_eq!(sound.i32(), Some(block::STONE.into()));

    let mut item = find(&packets, clientbound::ADD_ENTITY).unwrap();
    let id = item.varint().unwrap();
    item.uuid().unwrap();
    assert_eq!(item.varint(), Some(ENTITY_ITEM));
    let mut stack = find(&packets, clientbound::SET_ENTITY_DATA).unwrap();
    assert_eq!(stack.varint(), Some(id));
    let cobblestone = item::COBBLESTONE as i32;
    assert_eq!(stack.take(3), Some(&[8, 7, 1][..]));
    assert_eq!(stack.varint(), Some(cobblestone));

    // It lies on the platform, until the other player comes for it.
    site.client.stand(above(site.beside(-4, 0, 0)), 0.0, 0.0);
    let pile = |site: &Site| {
        let game = site.game.borrow();
        let items: Vec<_> = game.pile.items().iter().flatten().copied().collect();
        items
    };
    site.client.wait(20);
    let lying = pile(&site);
    assert_eq!(lying.len(), 1);
    assert!((lying[0].at[1] - 201.0).abs() < 1e-9, "{:?}", lying[0].at);
    let (x, y, z) = at;
    other.stand(above((x, y - 1, z)), 0.0, 0.0);
    other.now = site.client.now + 50;
    let packets = other.read();
    let mut taken = find(&packets, clientbound::TAKE_ITEM_ENTITY).unwrap();
    let ids = [taken.varint(), taken.varint(), taken.varint()];
    assert_eq!(ids, [Some(id), Some(2), Some(1)]);
    assert!(pile(&site).is_empty());
    let mut slot = find(&packets, clientbound::CONTAINER_SET_SLOT).unwrap();
    assert_eq!((slot.varint(), slot.varint()), (Some(0), Some(1)));
    assert_eq!((slot.i16(), slot.varint()), (Some(36), Some(1)));
    assert_eq!(slot.varint(), Some(cobblestone));

    // Several of the same join, and fall when the ground goes away.
    site.give(36, item::TORCH, 5);
    for _ in 0..5 {
        site.client.act(DROP_ONE, (0, 0, 0));
    }
    site.client.wait(35);
    let torches = pile(&site);
    assert_eq!(torches.len(), 1, "{torches:?}");
    assert_eq!(torches[0].stack.count, 5);
    let floor = torches[0].at.map(|c| c.floor() as i32);
    site.client.command("gamemode creative");
    site.client.dig((floor[0], floor[1] - 1, floor[2]));
    site.client.wait(30);
    assert!(pile(&site)[0].at[1] < 190.0);
}

#[test]
fn falling_hurts_and_kills() {
    let mut site = Site::new();
    let [x, y, z] = above(site.floor);
    let fall = |site: &mut Site, height: f64| {
        site.client.stand([x, y, z], 0.0, 0.0);
        for i in 0..=10 {
            site.client.write(serverbound::MOVE_PLAYER_POS, |p| {
                let y = y + height * f64::from(10 - i) / 10.0;
                [x, y, z].iter().for_each(|&c| p.f64(c));
                p.u8(u8::from(i == 10));
            });
        }
        site.client.read()
    };
    fall(&mut site, 3.0);
    assert_eq!(site.health().0, 20.0, "that is not high");
    let packets = fall(&mut site, 7.5);
    assert_eq!(site.health().0, 16.0);
    let mut health = find(&packets, clientbound::SET_HEALTH).unwrap();
    assert_eq!((health.f32(), health.varint()), (Some(16.0), Some(20)));
    let mut damage = find(&packets, clientbound::DAMAGE_EVENT).unwrap();
    let kind = [damage.varint(), damage.varint()];
    assert_eq!(kind, [Some(1), Some(DAMAGE_FALL)]);
    assert_eq!(damage.0, [0, 0, 0]);

    // Water, slime and ladders are soft.
    let feet = site.beside(0, 1, 0);
    for soft in [block::WATER, block::LADDER] {
        put(&site.game, feet, soft);
        fall(&mut site, 60.0);
        put(&site.game, feet, block::AIR);
    }
    put(&site.game, site.floor, block::SLIME_BLOCK);
    fall(&mut site, 60.0);
    assert_eq!(site.health().0, 16.0);
    put(&site.game, site.floor, block::HAY_BLOCK);
    fall(&mut site, 13.0);
    assert_eq!(site.health().0, 14.0);

    // Dying: everything falls down, and the player starts again at the spawn point.
    put(&site.game, site.floor, block::STONE);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    site.give(36, item::DIRT, 64);
    site.give(5, item::IRON_HELMET, 1);
    site.give(46, item::STICK, 3); // in the crafting grid
    site.client.read();
    let packets = fall(&mut site, 40.0);
    assert_eq!(site.health().0, 0.0);
    let mut kill = find(&packets, clientbound::PLAYER_COMBAT_KILL).unwrap();
    assert_eq!(kill.varint(), Some(1));
    assert!(kill.0.ends_with(b"Tester_1 fell too far"));
    other.now = site.client.now;
    let packets = other.read();
    assert!(find(&packets, clientbound::SYSTEM_CHAT).is_some());
    let items = |site: &Site| site.game.borrow().pile.items().iter().flatten().count();
    assert_eq!(items(&site), 3);
    assert_eq!(site.count(item::DIRT), 0);

    // A dead player can't do anything, and disappears after a moment.
    site.client.stand([x, y + 50.0, z], 0.0, 0.0);
    site.client.command("gamemode creative");
    site.client.wait(25);
    let player_at = |site: &Site| site.game.borrow().players[0].as_ref().unwrap().at;
    assert_eq!(player_at(&site), [x, y, z]);
    other.now = site.client.now;
    let packets = other.read();
    assert!(find(&packets, clientbound::REMOVE_ENTITIES).is_some());
    site.client
        .write(serverbound::CLIENT_COMMAND, |p| p.varint(0));
    let packets = site.client.read();
    let ids: Vec<i32> = packets.iter().map(|p| p.0).collect();
    use clientbound::*;
    let expected = [RESPAWN, PLAYER_POSITION, GAME_EVENT, SET_HEALTH];
    assert_eq!(ids[..4], expected);
    assert_eq!(site.health(), (20.0, 20));
    let mut position = find(&packets, PLAYER_POSITION).unwrap();
    assert_eq!(position.varint(), Some(2), "a new number");
    let (spawn_x, _, _) = site.game.borrow().spawn;
    assert_eq!(position.f64(), Some(f64::from(spawn_x) + 0.5));
    // Until the client has confirmed that, it reports old positions.
    let spawn = player_at(&site);
    site.client.stand([x, y, z], 0.0, 0.0);
    assert_eq!(player_at(&site), spawn);
    site.client
        .write(serverbound::ACCEPT_TELEPORTATION, |p| p.varint(2));
    site.client.stand(spawn, 0.0, 0.0);
    other.now = site.client.now + 50;
    let packets = other.read();
    assert!(find(&packets, ADD_ENTITY).is_some(), "there again");

    // Whoever leaves while dead is alive the next time.
    site.client.command("kill");
    assert_eq!(site.health().0, 0.0);
    site.client.session.leave(&mut site.game.borrow_mut());
    let mut client = TestClient::on(&site.game, "Tester_1");
    client.join();
    assert_eq!(site.health().0, 20.0);
    let game = site.game.borrow();
    assert_eq!(game.players[0].as_ref().unwrap().mode, Mode::Survival);
}

#[test]
fn hunger_healing_and_eating() {
    let mut site = Site::new();
    let set = |site: &Site, health, food, saturation| {
        let mut game = site.game.borrow_mut();
        let body = &mut game.players[0].as_mut().unwrap().body;
        (body.health, body.food, body.saturation) = (health, food, saturation);
    };
    // Healing takes 4 seconds for each point, and makes hungry.
    set(&site, 10.0, 19, 0.0);
    site.client.wait(81);
    assert_eq!(site.health(), (11.0, 18));
    set(&site, 10.0, 17, 0.0);
    site.client.wait(200);
    assert_eq!(site.health(), (10.0, 17), "too hungry to heal");
    // Half a second is enough with a full stomach.
    set(&site, 10.0, 20, 20.0);
    site.client.wait(31);
    assert_eq!(site.health(), (13.0, 20));
    site.client.wait(1);

    // Eating takes 1.6 seconds.
    site.give(36, item::BREAD, 2);
    set(&site, 20.0, 10, 0.0);
    site.client.use_item(0.0, 0.0);
    site.client.wait(20);
    site.client.act(6, (0, 0, 0)); // stops in between
    site.client.wait(20);
    assert_eq!(site.health().1, 10);
    site.client.use_item(0.0, 0.0);
    let packets = site.client.wait(33);
    assert_eq!(site.health().1, 15);
    let mut eaten = find(&packets, clientbound::ENTITY_EVENT).unwrap();
    assert_eq!((eaten.i32(), eaten.u8()), (Some(1), Some(9)));
    assert_eq!(site.slot(36).count, 1);
    site.give(36, item::MUSHROOM_STEW, 1);
    site.client.use_item(0.0, 0.0);
    site.client.wait(33);
    assert_eq!(site.health().1, 20);
    assert_eq!(site.slot(36), Stack::new(item::BOWL.into(), 1));
    site.give(36, item::BREAD, 2);
    site.client.use_item(0.0, 0.0);
    site.client.wait(40);
    assert_eq!(site.slot(36).count, 2, "not hungry");

    // Running makes hungry: 0.1 for each block, and 4 for each point.
    set(&site, 20.0, 20, 0.0);
    site.client.write(serverbound::PLAYER_COMMAND, |p| {
        p.varint(1);
        p.varint(1);
        p.varint(0);
    });
    let [x, y, z] = above(site.floor);
    for i in 0..800 {
        let there = i / 10 % 2 == 0;
        let way = f64::from(i % 10) * 0.25;
        let x = if there { x + way } else { x + 2.5 - way };
        site.client.stand([x, y, z], 0.0, 0.0);
        site.client.wait(1);
    }
    let food = site.health().1;
    assert!((14..=16).contains(&food), "{food} after 200 blocks");

    set(&site, 20.0, 0, 0.0);
    site.client.wait(80 * 14);
    assert_eq!(site.health(), (10.0, 0), "hunger does not kill");
}

#[test]
fn water_lava_and_walls_hurt() {
    let mut site = Site::new();
    let (feet, eyes) = (site.beside(0, 1, 0), site.beside(0, 2, 0));
    let fill = |site: &mut Site, state| {
        put(&site.game, feet, state);
        put(&site.game, eyes, state);
    };
    let reset = |site: &mut Site| {
        site.client.command("gamemode creative");
        site.client.command("gamemode survival");
        let mut game = site.game.borrow_mut();
        let player = game.players[0].as_mut().unwrap();
        (player.body.health, player.body.food) = (20.0, 17);
    };
    reset(&mut site);
    fill(&mut site, block::WATER);
    let packets = site.client.wait(300);
    assert_eq!(site.health().0, 20.0, "15 seconds of air");
    let air = packets
        .iter()
        .rfind(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let mut air = Reader(&air.unwrap().1);
    assert_eq!(air.varint(), Some(1));
    assert_eq!(air.take(5), Some(&[0, 0, 0, 1, 1][..]));
    assert!(air.varint().unwrap() < 10);
    let packets = site.client.wait(65);
    assert!((14.0..=16.0).contains(&site.health().0));
    let mut damage = find(&packets, clientbound::DAMAGE_EVENT).unwrap();
    let kind = [damage.varint(), damage.varint()];
    assert_eq!(kind, [Some(1), Some(DAMAGE_DROWN)]);

    // Digging is five times slower with the head under water, but not a moment later.
    let stone = site.beside(1, 1, 0);
    put(&site.game, stone, block::STONE);
    site.give(36, item::DIAMOND_PICKAXE, 1);
    fill(&mut site, block::WATER);
    site.client.dig(stone);
    site.client.wait(6);
    site.client.act(FINISH, stone);
    site.client.wait(1);
    assert_eq!(look(&site.game, stone), block::STONE);
    site.client.act(ABORT, stone);
    fill(&mut site, block::AIR);
    site.dig(stone, 0.3);

    fill(&mut site, block::LAVA);
    reset(&mut site);
    site.client.wait(20);
    assert_eq!(site.health().0, 12.0);
    fill(&mut site, block::AIR);
    site.client.wait(21);
    assert_eq!(site.health().0, 11.0, "still burning");
    put(&site.game, feet, block::WATER);
    site.client.wait(60);
    assert!(site.health().0 >= 10.0, "the water puts it out");

    fill(&mut site, block::STONE);
    reset(&mut site);
    site.client.wait(40);
    assert_eq!(site.health().0, 16.0, "in a wall");
    fill(&mut site, block::AIR);
    put(&site.game, eyes, block::STONE);
    reset(&mut site);
    site.client.wait(40);
    assert_eq!(site.health().0, 20.0, "crawling through a gap");
    fill(&mut site, block::AIR);
    put(&site.game, site.floor, block::MAGMA_BLOCK);
    reset(&mut site);
    site.client.wait(40);
    assert_eq!(site.health().0, 16.0);
    put(&site.game, site.floor, block::STONE);

    // A cactus leaves a gap of 1/16 on each side, and pricks everyone who gets into it.
    let [x, y, z] = above(site.floor);
    let touches = 0.5 - 0.3 + 0.0625;
    for (cactus, dx, dy, dz, hurts, what) in [
        (site.beside(1, 1, 0), 0.0, 0.0, 0.0, false, "far away"),
        (site.beside(1, 1, 0), 0.19, 0.0, 0.0, false, "beside it"),
        (site.beside(1, 1, 0), touches, 0.0, 0.0, true, "touching"),
        (
            site.beside(1, 1, 0),
            touches,
            0.0,
            0.7,
            true,
            "at the corner",
        ),
        (
            site.beside(1, 1, 0),
            touches,
            0.0,
            0.81,
            false,
            "around the corner",
        ),
        (
            site.beside(1, 2, 0),
            touches,
            0.0,
            0.0,
            true,
            "with the head",
        ),
        (site.beside(1, 3, 0), touches, 0.0, 0.0, false, "below it"),
        (site.beside(0, 1, 0), 0.0, 0.9375, 0.0, true, "on top"),
    ] {
        put(&site.game, cactus, block::CACTUS);
        site.client.stand([x + dx, y + dy, z + dz], 0.0, 0.0);
        reset(&mut site);
        site.client.wait(20);
        let health = if hurts { 18.0 } else { 20.0 };
        assert_eq!(site.health().0, health, "{what}");
        put(&site.game, cactus, block::AIR);
    }
    site.client.stand([x, y, z], 0.0, 0.0);

    site.client.command("gamemode creative");
    let before = site.health().0;
    fill(&mut site, block::LAVA);
    site.client.wait(100);
    assert_eq!(site.health().0, before, "nothing hurts in creative mode");
}

#[test]
fn placing_uses_things_up() {
    let mut site = Site::new();
    let floor = site.beside(2, 0, 0);
    let top = site.beside(2, 1, 0);
    site.give(36, item::DIRT, 2);
    site.client.read();
    site.client.click(floor, UP, [0.5, 1.0, 0.5]);
    assert_eq!(look(&site.game, top), block::DIRT);
    assert_eq!(site.slot(36).count, 1);
    // Nothing is used up where nothing can be placed.
    let own_floor = site.floor;
    site.client.click(own_floor, UP, [0.5, 1.0, 0.5]);
    assert_eq!(site.slot(36).count, 1);
    let packets = site.client.read();
    assert!(find(&packets, clientbound::CONTAINER_SET_SLOT).is_some());

    // Buckets. The client asks to use the item in the air right after it used it on a block.
    put(&site.game, top, block::AIR);
    site.give(36, item::WATER_BUCKET, 1);
    let empty = Stack::new(item::BUCKET.into(), 1);
    let full = Stack::new(item::WATER_BUCKET.into(), 1);
    site.client.click(floor, UP, [0.5, 1.0, 0.5]);
    site.client.use_item(-90.0, 40.0);
    assert_eq!(look(&site.game, top), block::WATER);
    assert_eq!(site.slot(36), empty);
    site.client.click(floor, UP, [0.5, 1.0, 0.5]);
    site.client.use_item(-90.0, 40.0);
    assert_eq!(site.slot(36), full);
    assert_eq!(look(&site.game, top), block::AIR);
    // Looking elsewhere finds nothing.
    site.give(36, item::BUCKET, 3);
    put(&site.game, top, block::LAVA);
    site.client.use_item(90.0, 40.0);
    assert_eq!(site.slot(36).count, 3);
    site.client.use_item(-90.0, 40.0);
    assert_eq!(site.slot(36).count, 2);
    assert_eq!(site.count(item::LAVA_BUCKET), 1);

    // Armour goes where it belongs.
    site.give(36, item::DIAMOND_BOOTS, 1);
    site.client.use_item(0.0, 0.0);
    assert_eq!(site.slot(8).item, item::DIAMOND_BOOTS);
    assert!(site.slot(36).is_empty());
}

/// Clicks in a window. `guess` is what the client expects: slots with item and count.
fn click(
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
fn updates(packets: &[Packet]) -> Vec<(i32, i32, i16, u16, i32)> {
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

#[test]
fn crafting_with_and_without_a_table() {
    use item::{CRAFTING_TABLE, OAK_LOG, OAK_PLANKS, STICK, WOODEN_PICKAXE};
    let mut site = Site::new();
    site.give(36, OAK_LOG, 3);
    let packets = site.client.read();
    assert_eq!(updates(&packets), [(0, 1, 36, OAK_LOG, 3)]);
    // Picks up the logs and puts them into the grid.
    click(
        &mut site.client,
        [0, 1],
        (36, 0, 0),
        &[(36, 0, 0)],
        (OAK_LOG, 3),
    );
    assert_eq!(updates(&site.client.read()), [], "the client knew it all");
    click(
        &mut site.client,
        [0, 1],
        (1, 0, 0),
        &[(1, OAK_LOG, 3)],
        (0, 0),
    );
    let packets = site.client.read();
    assert_eq!(updates(&packets), [(0, 2, 0, OAK_PLANKS, 4)]);
    // Takes everything out. The client does not know how much that is.
    click(&mut site.client, [0, 2], (0, 0, 1), &[(0, 0, 0)], (0, 0));
    let packets = site.client.read();
    let found = updates(&packets);
    let has = |slot, item, count| {
        let mut found = found.iter();
        found.any(|u| (u.2, u.3, u.4) == (slot, item, count))
    };
    assert!(has(44, OAK_PLANKS, 12) && has(1, 0, 0), "{found:?}");
    assert_eq!(site.count(OAK_PLANKS), 12);

    // A click by someone who doesn't know about the last change yet.
    site.give(9, STICK, 2);
    site.client.read();
    click(
        &mut site.client,
        [0, 2],
        (9, 0, 0),
        &[(9, 0, 0)],
        (STICK, 1),
    );
    let packets = site.client.read();
    assert!(updates(&packets).len() >= 41, "gets everything again");
    let cursor = find(&packets, clientbound::SET_CURSOR_ITEM).unwrap();
    assert_eq!(cursor.0[0], 2);
    // Closing puts it back.
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(0));
    assert_eq!(site.count(STICK), 2);
    site.client.read();

    let table = site.beside(1, 1, 1);
    put(&site.game, table, block::CRAFTING_TABLE);
    site.client.click(table, UP, [0.5, 1.0, 0.5]);
    let packets = site.client.read();
    let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
    let screen = [screen.varint(), screen.varint()];
    assert_eq!(screen, [Some(1), Some(MENU_CRAFTING)]);
    // Three planks above two sticks. In this window, everything is one place further.
    for (from, to, count) in [(45, 1, 1), (45, 2, 1), (45, 3, 1)] {
        click(&mut site.client, [1, 0], (from, 0, 0), &[], (0, 0));
        for _ in 0..count {
            click(&mut site.client, [1, 0], (to, 1, 0), &[], (0, 0));
        }
        click(&mut site.client, [1, 0], (from, 0, 0), &[], (0, 0));
    }
    let sticks = (5..46).find(|&slot| site.slot(slot).item == STICK).unwrap();
    let sticks = sticks as i16 + 1;
    click(&mut site.client, [1, 0], (sticks, 0, 0), &[], (0, 0));
    click(&mut site.client, [1, 0], (5, 1, 0), &[], (0, 0));
    click(&mut site.client, [1, 0], (8, 1, 0), &[], (0, 0));
    let packets = site.client.read();
    let result = updates(&packets);
    let result = result.iter().find(|u| u.2 == 0).unwrap();
    assert_eq!((result.0, result.3, result.4), (1, WOODEN_PICKAXE, 1));
    click(&mut site.client, [1, 0], (0, 0, 1), &[], (0, 0));
    assert_eq!(site.count(WOODEN_PICKAXE), 1);
    assert_eq!((site.count(STICK), site.count(OAK_PLANKS)), (0, 9));

    // Leaving with things in the grid and on the cursor loses nothing.
    click(&mut site.client, [1, 0], (45, 1, 0), &[], (0, 0));
    click(&mut site.client, [1, 0], (3, 1, 0), &[], (0, 0));
    assert!(site.count(OAK_PLANKS) < 9);
    // Clicks in a window that isn't open do nothing.
    click(&mut site.client, [0, 0], (36, 0, 0), &[], (0, 0));
    let game = site.game.clone();
    site.client.session.leave(&mut game.borrow_mut());
    let mut client = TestClient::on(&game, "Tester_1");
    client.join();
    assert_eq!(site.count(OAK_PLANKS), 9);
    // Nobody can be told about the window any more.
    site.give(36, CRAFTING_TABLE, 1);
    assert!(updates(&client.read()).iter().all(|update| update.0 == 0));
}

#[test]
fn everything_survives_a_restart() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let mut pickaxe = Stack::new(item::STONE_PICKAXE.into(), 1);
    pickaxe.damage = 100;
    {
        let mut game = site.game.borrow_mut();
        let player = game.players[0].as_mut().unwrap();
        player.inventory.put(40, pickaxe);
        player.inventory.put(9, pickaxe);
        player.body.health = 7.5;
        player.body.food = 12;
        player.body.saturation = 3.25;
    }
    site.client.session.leave(&mut site.game.borrow_mut());
    let game = start(&flash);
    let mut client = TestClient::on(&game, "Tester_1");
    let (_, first) = client.join();
    let mut health = find(&first, clientbound::SET_HEALTH).unwrap();
    let found = (health.f32(), health.varint(), health.f32());
    assert_eq!(found, (Some(7.5), Some(12), Some(3.25)));
    let game = game.borrow();
    let inventory = &game.players[0].as_ref().unwrap().inventory;
    assert_eq!((inventory.get(40), inventory.get(9)), (pickaxe, pickaxe));
}

/// The kinds, places and details of the entities that appear, except for items.
fn blocks_in_the_air(packets: &[Packet]) -> Vec<(i32, [f64; 3], i32)> {
    let new = packets.iter().filter(|p| p.0 == clientbound::ADD_ENTITY);
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        let id = p.varint().unwrap();
        p.take(16).unwrap();
        let kind = p.varint().unwrap();
        let at = [0; 3].map(|_| p.f64().unwrap());
        assert!(
            kind != ENTITY_FALLING_BLOCK || p.u8() == Some(0),
            "no speed"
        );
        p.take(3);
        (kind == ENTITY_FALLING_BLOCK).then(|| (id, at, p.varint().unwrap()))
    };
    new.filter_map(read).collect()
}

fn is_gone(packets: &[Packet], id: i32) -> bool {
    let mut gone = packets
        .iter()
        .filter(|p| p.0 == clientbound::REMOVE_ENTITIES);
    gone.any(|(_, contents)| {
        let mut p = Reader(contents);
        (p.varint(), p.varint()) == (Some(1), Some(id))
    })
}

#[test]
fn sand_falls() {
    let mut site = Site::new();
    // Placed at the side of a block in the air.
    let pole = site.beside(3, 5, 0);
    let (high, low) = (site.beside(2, 5, 0), site.beside(2, 1, 0));
    put(&site.game, pole, block::STONE);
    site.give(36, item::SAND, 3);
    site.client.click(pole, 4, [0.0, 0.5, 0.5]);
    assert_eq!(look(&site.game, high), block::SAND);
    assert_eq!(site.slot(36).count, 2);
    let packets = site.client.wait(2);
    assert_eq!(look(&site.game, high), block::AIR);
    let [(id, at, state)] = blocks_in_the_air(&packets)[..] else {
        panic!("one block should fall");
    };
    let place = [f64::from(high.0) + 0.5, 205.0, f64::from(high.2) + 0.5];
    assert_eq!((at, state), (place, block::SAND.into()));

    // It gets faster by 0.04 blocks per tick, and loses 2 % of that.
    let (mut way, mut speed, mut ticks) = (0.0, 0.0, 0);
    while way <= 4.0 {
        speed += 0.04;
        way += speed;
        speed *= 0.98;
        ticks += 1;
    }
    let packets = site.client.wait(ticks - 1);
    assert_eq!(look(&site.game, low), block::AIR);
    assert!(!is_gone(&packets, id));
    let packets = site.client.wait(1);
    assert_eq!(look(&site.game, low), block::SAND);
    assert!(is_gone(&packets, id));
    assert_eq!(site.client.changes[&low], block::SAND);

    // A whole tower comes down when the block below it is gone, with what stands on top.
    let (x, y, z) = site.floor;
    let tower = |dy| (x - 2, y + dy, z);
    put(&site.game, tower(1), block::DIRT);
    (2..=60).for_each(|y| put(&site.game, tower(y), block::GRAVEL));
    put(&site.game, tower(61), block::DEAD_BUSH);
    site.client.command("gamemode creative");
    site.client.dig(tower(1));
    let packets = site.client.wait(59 * 2 + 20);
    assert_eq!(blocks_in_the_air(&packets).len(), 59);
    let state = |y| look(&site.game, tower(y));
    assert!((1..=59).all(|y| state(y) == block::GRAVEL));
    assert!((60..=62).all(|y| state(y) == block::AIR));
    assert!((1..=59).all(|y| site.client.changes[&tower(y)] == block::GRAVEL));

    // A long way down, more are in the air at once than there is space for.
    (-59..=0).for_each(|y| put(&site.game, tower(y), block::AIR));
    put(&site.game, tower(-60), block::STONE);
    put(&site.game, tower(1), block::GRAVEL);
    put(&site.game, tower(0), block::DIRT);
    site.client.dig(tower(0));
    site.client.wait(400);
    let state = |y| look(&site.game, tower(y));
    assert!((-59..0).all(|y| state(y) == block::GRAVEL));
    assert!((0..=60).all(|y| state(y) == block::AIR));
}

#[test]
fn falling_blocks_land_where_they_can() {
    let mut site = Site::new();
    let pole = site.beside(3, 5, 0);
    let (high, low) = (site.beside(2, 5, 0), site.beside(2, 1, 0));
    let floor = site.beside(2, 0, 0);
    put(&site.game, pole, block::STONE);
    let drop = |site: &mut Site, item, onto| {
        put(&site.game, low, onto);
        site.give(36, item, 1);
        site.client.click(pole, 4, [0.0, 0.5, 0.5]);
        assert_ne!(look(&site.game, high), block::AIR);
        site.client.wait(40);
        assert_eq!(look(&site.game, high), block::AIR);
        let items = site.game.borrow().pile.items().iter().flatten().count();
        site.game
            .borrow_mut()
            .pile
            .collect(&above(floor), |_| Stack::default());
        (look(&site.game, low), items)
    };
    use block::*;
    assert_eq!(drop(&mut site, item::SAND, SHORT_GRASS), (SAND, 0));
    assert_eq!(drop(&mut site, item::SAND, WATER), (SAND, 0));
    assert_eq!(drop(&mut site, item::SAND, TORCH), (TORCH, 1));
    assert_eq!(drop(&mut site, item::SAND, OAK_SLAB), (OAK_SLAB, 1));
    assert_eq!(drop(&mut site, item::SAND, CHEST), (CHEST, 1));
    assert_eq!(
        drop(&mut site, item::RED_CONCRETE_POWDER, AIR),
        (RED_CONCRETE_POWDER, 0)
    );
    assert_eq!(
        drop(&mut site, item::RED_CONCRETE_POWDER, WATER),
        (RED_CONCRETE, 0)
    );
    // It also becomes hard when water comes later.
    put(&site.game, low, BLACK_CONCRETE_POWDER);
    let next = site.beside(2, 1, 1);
    put(&site.game, next, STONE);
    site.give(36, item::WATER_BUCKET, 1);
    site.client.click(next, 2, [0.5, 0.5, 0.0]); // the powder is in the way
    assert_eq!(look(&site.game, low), BLACK_CONCRETE_POWDER);
    put(&site.game, next, AIR);
    let below = site.beside(2, 0, 1);
    site.client.click(below, UP, [0.5, 1.0, 0.5]);
    assert_eq!(look(&site.game, next), WATER);
    assert_eq!(look(&site.game, low), BLACK_CONCRETE);
}

#[test]
fn falling_blocks_hurt() {
    let mut site = Site::new();
    let set_health = |site: &mut Site| {
        let mut game = site.game.borrow_mut();
        let body = &mut game.players[0].as_mut().unwrap().body;
        (body.health, body.food) = (20.0, 17);
    };
    let kinds = |packets: &[Packet]| -> Vec<i32> {
        let damage = packets.iter().filter(|p| p.0 == clientbound::DAMAGE_EVENT);
        let read = |(_, contents): &Packet| {
            let mut p = Reader(contents);
            p.varint();
            p.varint().unwrap()
        };
        damage.map(read).collect()
    };
    let pole = site.beside(1, 4, 0);
    put(&site.game, pole, block::STONE);
    set_health(&mut site);
    site.give(36, item::SAND, 2);
    let drop = |site: &mut Site| {
        site.client.click(pole, 4, [0.0, 0.5, 0.5]);
        site.client.wait(40)
    };
    assert_eq!(kinds(&drop(&mut site)), [], "only the legs are in the sand");
    assert_eq!(look(&site.game, site.beside(0, 1, 0)), block::SAND);
    let packets = drop(&mut site);
    assert_eq!(look(&site.game, site.beside(0, 2, 0)), block::SAND);
    let damage = kinds(&packets);
    assert!((2..=3).contains(&damage.len()));
    assert!(damage.iter().all(|&kind| kind == DAMAGE_IN_WALL));

    for y in 1..=2 {
        put(&site.game, site.beside(0, y, 0), block::AIR);
    }
    set_health(&mut site);
    site.give(36, item::ANVIL, 1);
    assert_eq!(kinds(&drop(&mut site)), [DAMAGE_FALLING_ANVIL]);
    assert_eq!(site.health().0, 16.0, "2 for each block after the first");
}

#[test]
fn anvils_wear_out() {
    const LANDS: i32 = 1031;
    const BREAKS: i32 = 1029;
    let mut site = Site::new();
    let bottom = site.beside(2, 1, 0);
    // Lets an anvil fall by some blocks, and returns what is left.
    let drop = |site: &mut Site, anvil, height| {
        let (from, support) = (site.beside(2, 1 + height, 0), site.beside(2, height, 0));
        put(&site.game, bottom, block::AIR);
        put(&site.game, from, anvil);
        put(&site.game, support, block::DIRT);
        let [x, y, z] = above(site.floor);
        (site.client).stand([x, y + f64::from(height), z], 0.0, 0.0);
        site.client.dig(support);
        let packets = site.client.wait(50);
        let event = packets.iter().rfind(|p| p.0 == clientbound::LEVEL_EVENT);
        assert_eq!(look(&site.game, from), block::AIR);
        (
            look(&site.game, bottom),
            Reader(&event.unwrap().1).i32().unwrap(),
        )
    };
    site.client.command("gamemode creative");
    // From 20 blocks on it always happens. The direction stays the same.
    for turn in 0..4 {
        let [new, chipped, damaged] =
            [block::ANVIL, block::CHIPPED_ANVIL, block::DAMAGED_ANVIL].map(|first| first + turn);
        assert_eq!(drop(&mut site, new, 20), (chipped, LANDS));
        assert_eq!(drop(&mut site, chipped, 20), (damaged, LANDS));
        assert_eq!(drop(&mut site, damaged, 20), (block::AIR, BREAKS));
    }
    let mut count = |height| {
        let drops = (0..200).map(|_| drop(&mut site, block::ANVIL, height).0);
        drops.filter(|&left| left == block::CHIPPED_ANVIL).count()
    };
    assert_eq!(count(1), 0);
    let worn = count(4); // 20 %
    assert!((25..=55).contains(&worn), "{worn} of 200");
}

#[test]
fn tools_change_blocks() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    let over = site.beside(1, 2, 0);
    let try_on = |site: &mut Site, tool, state, face| {
        site.give(36, tool, 1);
        put(&site.game, at, state);
        site.client.click(at, face, [0.5, 0.5, 0.5]);
        (look(&site.game, at), site.slot(36).damage)
    };
    use block::*;
    let (hoe, shovel, axe) = (item::WOODEN_HOE, item::STONE_SHOVEL, item::IRON_AXE);
    assert_eq!(try_on(&mut site, hoe, GRASS_BLOCK, UP), (FARMLAND, 1));
    assert_eq!(try_on(&mut site, hoe, SNOWY_GRASS_BLOCK, 4), (FARMLAND, 1));
    assert_eq!(try_on(&mut site, hoe, DIRT_PATH, UP), (FARMLAND, 1));
    assert_eq!(try_on(&mut site, hoe, COARSE_DIRT, UP), (DIRT, 1));
    assert_eq!(try_on(&mut site, hoe, DIRT, 0), (DIRT, 0), "from below");
    assert_eq!(try_on(&mut site, hoe, STONE, UP), (STONE, 0));
    assert_eq!(site.count(item::HANGING_ROOTS), 0);
    assert_eq!(try_on(&mut site, hoe, ROOTED_DIRT, UP), (DIRT, 1));
    assert_eq!(try_on(&mut site, shovel, DIRT, UP), (DIRT_PATH, 1));
    assert_eq!(try_on(&mut site, shovel, FARMLAND, UP), (FARMLAND, 0));
    // Lying logs stay that way.
    let (log, stripped) = (OAK_LOG - 1, STRIPPED_OAK_LOG - 1);
    assert_eq!(try_on(&mut site, axe, log, UP), (stripped, 1));
    assert_eq!(try_on(&mut site, axe, stripped, UP), (stripped, 0));
    assert_eq!(
        try_on(&mut site, axe, WAXED_EXPOSED_COPPER, UP),
        (EXPOSED_COPPER, 1)
    );
    put(&site.game, over, STONE);
    assert_eq!(try_on(&mut site, hoe, DIRT, 4), (DIRT, 0), "covered");
    put(&site.game, over, AIR);
    site.client.command("gamemode creative");
    assert_eq!(try_on(&mut site, hoe, DIRT, UP), (FARMLAND, 0));
    site.client.command("gamemode survival");

    // The last use breaks it.
    site.give(36, hoe, 1);
    for _ in 0..59 {
        put(&site.game, at, DIRT);
        site.client.click(at, UP, [0.5, 1.0, 0.5]);
    }
    assert!(site.slot(36).is_empty());

    // Farmland and paths can't stay below a solid block.
    for state in [FARMLAND, DIRT_PATH] {
        put(&site.game, at, state);
        put(&site.game, over, AIR);
        site.give(36, item::STONE, 1);
        site.client.click(at, UP, [0.5, 1.0, 0.5]);
        assert_eq!(look(&site.game, over), STONE);
        assert_eq!(look(&site.game, at), DIRT);
    }
    site.client.wait(20);
    assert_eq!(site.count(item::HANGING_ROOTS), 1);

    // Both halves of a door change.
    put(&site.game, over, WAXED_COPPER_DOOR);
    let upper = {
        let block = mc_core::blocks::Block::of(WAXED_COPPER_DOOR);
        block.with(WAXED_COPPER_DOOR, mc_core::blocks::Property::Tall, 0)
    };
    let top = site.beside(1, 3, 0);
    put(&site.game, top, upper);
    site.give(36, axe, 1);
    site.client.write(serverbound::PLAYER_INPUT, |p| p.u8(0x20)); // sneaks
    site.client.click(over, 4, [0.0, 0.5, 0.5]);
    assert_eq!(look(&site.game, over), COPPER_DOOR);
    assert_eq!(
        look(&site.game, top),
        upper + COPPER_DOOR - WAXED_COPPER_DOOR
    );
}

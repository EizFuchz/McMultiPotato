//! Item frames, paintings and armour stands.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start},
    site::{At, Site, above, put},
};
use mc_core::{
    blocks::{Direction, Pos},
    bytes::{Put, Reader},
    enchantments::kind::PROTECTION,
    generated::{
        ids::{
            block,
            item::*,
            packet::play::{clientbound, serverbound},
            registry::*,
        },
        paintings::PAINTINGS,
    },
    inventory::Stack,
    loose::Pile,
    ornaments::{Kind, MAX_ORNAMENTS, Ornament},
    terrain::MIN_Y,
};

const HAND: usize = 36;
const UP: i32 = 1;
const NORTH: i32 = 2;
const EAST: i32 = 5;
const MIDDLE: [f32; 3] = [0.5; 3];
/// The last entity number. The ornaments count down from it.
const LAST: u16 = u16::MAX;

/// The platform with a wall in the south, five blocks high and nine wide.
fn room(flash: &Ram) -> Site {
    let site = Site::on(flash);
    for dx in -4..=4 {
        for dy in 1..=5 {
            put(&site.game, site.beside(dx, dy, 3), block::STONE);
        }
    }
    site
}

fn all(game: &SharedGame) -> Vec<Ornament> {
    game.borrow().ornaments.list().copied().collect()
}

fn kinds(site: &Site) -> Vec<Kind> {
    let all = all(&site.game);
    all.iter().map(|one| one.kind().unwrap()).collect()
}

fn pos((x, y, z): At) -> Pos {
    Pos { x, y, z }
}

fn touch(client: &mut TestClient, id: u16, height: f32) {
    client.write(serverbound::INTERACT, |p| {
        p.varint(id.into());
        p.varint(0); // the main hand
        // Three parts of 15 bits for the direction, and how long it is.
        let scale = 2u64;
        let part = |c: f32| (((c / scale as f32 + 1.0) / 2.0 * 32766.0).round() as u64) & 32767;
        let all = scale | part(0.0) << 3 | part(height) << 18 | part(0.0) << 33;
        p.u8(all as u8);
        p.u8((all >> 8) as u8);
        p.i32((all >> 16) as u32 as i32);
        p.bool(false);
    });
}

fn hit(client: &mut TestClient, id: u16) {
    client.write(serverbound::ATTACK, |p| p.varint(id.into()));
}

fn sounds(packets: &[Packet]) -> Vec<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds.map(|p| Reader(&p.1).varint().unwrap() - 1).collect()
}

/// The entities that appeared: number and kind.
fn new_ones(packets: &[Packet]) -> Vec<(i32, i32)> {
    let new = packets.iter().filter(|p| p.0 == clientbound::ADD_ENTITY);
    new.map(|(_, contents)| {
        let mut p = Reader(contents);
        let id = p.varint().unwrap();
        p.take(16).unwrap();
        (id, p.varint().unwrap())
    })
    .collect()
}

/// What the client was told last about an entity, without its number.
fn data(packets: &[Packet], kind: i32, id: u16) -> Option<&[u8]> {
    let all = packets.iter().rev().filter(|p| p.0 == kind);
    let mut own = all.filter_map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.varint()? == id.into()).then_some(p.0)
    });
    own.next()
}

fn goes(packets: &[Packet], id: u16) -> bool {
    let gone = packets
        .iter()
        .filter(|p| p.0 == clientbound::REMOVE_ENTITIES);
    gone.map(|p| Reader(&p.1)).any(|mut p| {
        let count = p.varint().unwrap();
        (0..count).any(|_| p.varint() == Some(id.into()))
    })
}

/// The items on the ground.
fn dropped(site: &Site) -> Vec<u16> {
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let mut items: Vec<u16> = items.map(|loose| loose.stack.item).collect();
    items.sort();
    items
}

/// Takes the items on the ground away.
fn clear(site: &Site) {
    *site.game.borrow_mut().pile = Pile::new();
}

#[test]
fn frames_hold_and_turn_things() {
    let mut site = room(&Ram::new());
    site.give(HAND, ITEM_FRAME, 2);
    let wall = site.beside(0, 2, 3);
    site.client.click(wall, NORTH, MIDDLE);
    let packets = site.client.wait(1);
    assert_eq!(site.slot(HAND).count, 1);
    assert_eq!(sounds(&packets), [SOUND_ITEM_FRAME_PLACE]);
    assert_eq!(new_ones(&packets), [(LAST.into(), ENTITY_ITEM_FRAME)]);
    let empty = data(&packets, clientbound::SET_ENTITY_DATA, LAST).unwrap();
    assert_eq!(empty, [8, 12, 2, 9, 7, 0, 10, 1, 0, 0xFF]);
    let frame = all(&site.game)[0];
    assert_eq!(frame.cell(), pos(site.beside(0, 2, 2)));
    assert_eq!(frame.side(), Direction::North);
    // There is one already.
    site.client.click(wall, NORTH, MIDDLE);
    site.client.wait(1);
    assert_eq!((site.slot(HAND).count, kinds(&site).len()), (1, 1));

    // An empty hand does nothing, and anything else goes into the frame.
    site.give(HAND, 0, 0);
    touch(&mut site.client, LAST, 0.0);
    assert!(sounds(&site.client.wait(1)).is_empty());
    site.charm(0, HAND, DIAMOND_CHESTPLATE, &[(PROTECTION, 4)]);
    let plate = site.slot(HAND);
    touch(&mut site.client, LAST, 0.0);
    let packets = site.client.wait(1);
    assert!(site.slot(HAND).is_empty());
    assert_eq!(sounds(&packets), [SOUND_ITEM_FRAME_ADD_ITEM]);
    let full = data(&packets, clientbound::SET_ENTITY_DATA, LAST).unwrap();
    let item = i32::from(DIAMOND_CHESTPLATE);
    let mut p = Reader(&full[5..]);
    assert_eq!((p.varint(), p.varint()), (Some(1), Some(item)));
    assert!(p.varint().unwrap() > 0, "the client sees what is special");
    assert!(new_ones(&packets).is_empty());

    // Then clicks turn it.
    site.give(HAND, DIRT, 5);
    for turn in [1, 2, 3, 4, 5, 6, 7, 0] {
        touch(&mut site.client, LAST, 0.0);
        let packets = site.client.wait(1);
        assert_eq!(sounds(&packets), [SOUND_ITEM_FRAME_ROTATE_ITEM]);
        let seen = data(&packets, clientbound::SET_ENTITY_DATA, LAST).unwrap();
        assert!(seen.ends_with(&[10, 1, turn, 0xFF]));
    }
    assert_eq!(site.slot(HAND).count, 5);

    // The first blow takes the thing out, and the second one the frame off.
    hit(&mut site.client, LAST);
    assert_eq!(sounds(&site.client.wait(1)), [SOUND_ITEM_FRAME_REMOVE_ITEM]);
    assert_eq!(dropped(&site), [DIAMOND_CHESTPLATE]);
    let same = site
        .game
        .borrow()
        .pile
        .items()
        .iter()
        .flatten()
        .any(|i| i.stack == plate);
    assert!(same, "it is still special");
    hit(&mut site.client, LAST);
    let packets = site.client.wait(1);
    assert_eq!(sounds(&packets), [SOUND_ITEM_FRAME_BREAK]);
    assert!(goes(&packets, LAST) && all(&site.game).is_empty());
    assert!(dropped(&site).contains(&ITEM_FRAME));

    // Nothing falls off in creative mode, and nothing is used up.
    clear(&site);
    site.client.command("gamemode creative");
    site.give(HAND, GLOW_ITEM_FRAME, 1);
    site.client.click(site.floor, UP, MIDDLE);
    let packets = site.client.wait(1);
    assert_eq!(new_ones(&packets), [(LAST.into(), ENTITY_GLOW_ITEM_FRAME)]);
    assert_eq!(all(&site.game)[0].side(), Direction::Up);
    touch(&mut site.client, LAST, 0.0);
    hit(&mut site.client, LAST);
    hit(&mut site.client, LAST);
    site.client.wait(1);
    assert!(kinds(&site).is_empty() && dropped(&site).is_empty());
    assert_eq!(site.slot(HAND).item, GLOW_ITEM_FRAME);
}

#[test]
fn paintings_fit_the_wall() {
    let mut site = room(&Ram::new());
    site.client.command("gamemode creative");
    site.give(HAND, PAINTING, 1);
    let area = |one: &Ornament| {
        let size = PAINTINGS[usize::from(one.picture())];
        (size & 7) * (size >> 3 & 7)
    };
    let mut seen = [0; PAINTINGS.len()];
    for _ in 0..200 {
        // On the free wall, there is space for the largest ones.
        let middle = site.beside(0, 2, 3);
        site.client.click(middle, NORTH, MIDDLE);
        let packets = site.client.wait(1);
        let painting = all(&site.game)[0];
        assert_eq!(
            (painting.kind(), area(&painting)),
            (Some(Kind::Painting), 16)
        );
        seen[usize::from(painting.picture())] += 1;
        let told = data(&packets, clientbound::SET_ENTITY_DATA, LAST).unwrap();
        assert_eq!(told, [8, 12, 2, 9, 34, painting.picture() + 1, 0xFF]);
        hit(&mut site.client, LAST);
        site.client.wait(1);
    }
    let large = PAINTINGS.iter().filter(|size| **size == 100).count();
    let seen: Vec<_> = seen.into_iter().filter(|count| *count > 0).collect();
    println!("{seen:?}");
    assert_eq!(seen.len(), large);
    assert!(seen.iter().all(|count| *count > 20));

    // In a corner of two blocks, only a small one fits.
    site.client.click(site.beside(4, 5, 3), NORTH, MIDDLE);
    site.client.click(site.beside(4, 4, 3), NORTH, MIDDLE);
    site.client.wait(1);
    let found = all(&site.game);
    println!("{:?}", found.iter().map(area).collect::<Vec<_>>());
    assert_eq!(found.len(), 2);
    let mut cells = Vec::new();
    for one in &found {
        let size = PAINTINGS[usize::from(one.picture())];
        let (wide, high) = (i32::from(size & 7), i32::from(size >> 3 & 7));
        // North is where the viewer looks from, so their right is in the west.
        for i in 0..wide * high {
            let x = one.cell().x - (i % wide - (wide - 1) / 2);
            let y = one.cell().y + i / wide - (high - 1) / 2;
            cells.push((x, y));
        }
    }
    let count = cells.len();
    cells.sort();
    cells.dedup();
    assert_eq!(cells.len(), count, "they don't overlap");
    for &(x, y) in &cells {
        assert_eq!(
            common::site::look(&site.game, (x, y, site.floor.2 + 3)),
            block::STONE
        );
    }

    // Neither on the floor, nor where there is a torch-free wall but something else hangs.
    site.client.click(site.floor, UP, MIDDLE);
    site.client.click(site.beside(4, 4, 3), NORTH, MIDDLE);
    site.client.wait(1);
    assert_eq!(all(&site.game).len(), 2);

    // Some items are about one picture.
    for _ in 0..2 {
        let id = all(&site.game).len() as u16 - 1;
        hit(&mut site.client, LAST - id);
        site.client.wait(1);
    }
    const EARTH: u16 = 16;
    let one = Stack::one(PAINTING);
    let game = &site.game;
    (game.borrow_mut().players[0].as_mut().unwrap().inventory).put(
        HAND,
        Stack {
            damage: EARTH + 1,
            ..one
        },
    );
    site.client.click(site.beside(0, 2, 3), NORTH, MIDDLE);
    site.client.wait(1);
    assert_eq!(all(&site.game)[0].picture(), EARTH as u8);
    assert_eq!(
        PAINTINGS[usize::from(EARTH)],
        2 | 2 << 3,
        "players don't get it by chance"
    );
}

#[test]
fn stands_wear_armour() {
    let mut site = room(&Ram::new());
    site.give(HAND, ARMOR_STAND, 2);
    let floor = site.beside(2, 0, 0);
    site.client.stand(above(site.floor), -90.0, 0.0); // to the east
    site.client.click(floor, UP, MIDDLE);
    let packets = site.client.wait(1);
    assert_eq!(new_ones(&packets), [(LAST.into(), ENTITY_ARMOR_STAND)]);
    assert_eq!(sounds(&packets), [SOUND_ARMOR_STAND_PLACE]);
    let stand = all(&site.game)[0];
    assert_eq!(stand.cell(), pos(site.beside(2, 1, 0)));
    assert_eq!(stand.turn(), 2, "it looks at the player");
    // There is no space for another one, and no block fits there.
    site.client.click(floor, UP, MIDDLE);
    site.give(HAND, STONE, 1);
    site.client.click(floor, UP, MIDDLE);
    site.client.wait(1);
    assert_eq!((kinds(&site).len(), site.slot(HAND).count), (1, 1));

    // Armour goes where it belongs. Other things don't.
    touch(&mut site.client, LAST, 1.0);
    site.client.wait(1);
    assert_eq!(site.slot(HAND).count, 1);
    for item in [
        DIAMOND_BOOTS,
        IRON_LEGGINGS,
        GOLDEN_CHESTPLATE,
        CARVED_PUMPKIN,
    ] {
        site.give(HAND, item, 1);
        touch(&mut site.client, LAST, 0.0);
        site.client.wait(1);
        assert!(site.slot(HAND).is_empty());
    }
    site.client.command("gamemode creative");
    site.give(HAND, CARVED_PUMPKIN, 2);
    touch(&mut site.client, LAST, 0.0);
    site.client.wait(1);
    assert_eq!(site.slot(HAND).count, 2, "two don't fit");
    site.client.command("gamemode survival");
    site.charm(0, HAND, NETHERITE_HELMET, &[(PROTECTION, 4)]);
    touch(&mut site.client, LAST, 0.0);
    let packets = site.client.wait(1);
    assert_eq!(site.slot(HAND).item, CARVED_PUMPKIN, "they change places");
    assert_eq!(sounds(&packets).len(), 1);
    let worn = data(&packets, clientbound::SET_EQUIPMENT, LAST).unwrap();
    let mut p = Reader(worn);
    assert_eq!(p.u8(), Some(5 | 0x80));
    assert_eq!(
        (p.varint(), p.varint()),
        (Some(1), Some(NETHERITE_HELMET.into()))
    );

    // An empty hand takes what it touches.
    for (height, item) in [
        (0.2, DIAMOND_BOOTS),
        (0.8, IRON_LEGGINGS),
        (1.3, GOLDEN_CHESTPLATE),
    ] {
        site.give(HAND, 0, 0);
        touch(&mut site.client, LAST, height);
        assert!(sounds(&site.client.wait(1)).is_empty());
        assert_eq!(site.slot(HAND).item, item);
    }
    site.give(HAND, 0, 0);
    touch(&mut site.client, LAST, 0.2);
    site.client.wait(1);
    assert!(site.slot(HAND).is_empty());

    // It takes two quick blows.
    hit(&mut site.client, LAST);
    site.client.wait(10);
    hit(&mut site.client, LAST);
    site.client.wait(2);
    assert_eq!(kinds(&site), [Kind::Stand]);
    hit(&mut site.client, LAST);
    let packets = site.client.wait(1);
    assert!(goes(&packets, LAST) && kinds(&site).is_empty());
    let mut want = [ARMOR_STAND, NETHERITE_HELMET];
    want.sort();
    assert_eq!(dropped(&site), want);
}

#[test]
fn they_need_something_that_holds_them() {
    let mut site = room(&Ram::new());
    site.client.command("gamemode creative");
    let wall = site.beside(0, 2, 3);
    site.client.hold(ITEM_FRAME.into());
    site.client.click(wall, NORTH, MIDDLE);
    site.client.hold(PAINTING.into());
    site.client.click(site.beside(-3, 2, 3), NORTH, MIDDLE);
    site.client.hold(ARMOR_STAND.into());
    let ledge = site.beside(2, 1, 0);
    put(&site.game, ledge, block::STONE);
    site.client.click(ledge, UP, MIDDLE);
    site.client.wait(MAX_ORNAMENTS as u32 + 1);
    assert_eq!(kinds(&site).len(), 3);
    assert_eq!(all(&site.game)[2].cell().y, site.floor.1 + 2);

    for dx in -4..=4 {
        put(&site.game, site.beside(dx, 2, 3), block::AIR);
    }
    put(&site.game, ledge, block::AIR);
    let packets = site.client.wait(MAX_ORNAMENTS as u32 + 1);
    assert_eq!(kinds(&site), [Kind::Stand]);
    let mut want = [ITEM_FRAME, PAINTING];
    want.sort();
    assert_eq!(dropped(&site), want);
    let stand = all(&site.game)[0];
    assert_eq!(
        stand.cell(),
        pos(site.beside(2, 1, 0)),
        "it has fallen down"
    );
    assert!(data(&packets, clientbound::ENTITY_POSITION_SYNC, LAST - 2).is_some());

    // On half a block, it stands in the middle.
    let slab = site.beside(-2, 1, 0);
    put(&site.game, slab, block::STONE_SLAB);
    site.client.click(slab, UP, MIDDLE);
    let packets = site.client.wait(1);
    let (id, kind) = new_ones(&packets)[0];
    assert_eq!((id, kind), (LAST.into(), ENTITY_ARMOR_STAND));
    let add = packets
        .iter()
        .rfind(|p| p.0 == clientbound::ADD_ENTITY)
        .unwrap();
    let mut p = Reader(&add.1);
    p.varint();
    p.take(16);
    p.varint();
    let at = [p.f64(), p.f64(), p.f64()].map(Option::unwrap);
    let want = above(slab);
    assert_eq!(at, [want[0], want[1] - 0.5, want[2]]);
}

fn restarted(flash: &Ram) -> (SharedGame, TestClient) {
    let game = start(flash);
    let client = TestClient::enter(&game, "Tester_1");
    (game, client)
}

#[test]
fn everything_comes_back_after_a_restart() {
    let flash = Ram::new();
    let mut site = room(&flash);
    site.client.command("gamemode creative");
    for (item, dx) in [(ITEM_FRAME, 0), (PAINTING, -4), (GLOW_ITEM_FRAME, 2)] {
        site.client.hold(item.into());
        site.client.click(site.beside(dx, 1, 3), NORTH, MIDDLE);
    }
    site.charm(0, HAND, DIAMOND_BOOTS, &[(PROTECTION, 3)]);
    let boots = site.slot(HAND);
    touch(&mut site.client, LAST, 0.0);
    touch(&mut site.client, LAST, 0.0);
    site.client.hold(ARMOR_STAND.into());
    site.client.click(site.beside(-2, 0, -2), UP, MIDDLE);
    site.give(HAND, IRON_HELMET, 1);
    touch(&mut site.client, LAST - 3, 0.0);
    site.client.wait(1);
    let looks = |game: &SharedGame| {
        let mut all: Vec<_> = (all(game).iter())
            .map(|one| {
                (
                    one.kind().unwrap() as u8,
                    one.cell(),
                    one.side(),
                    one.turn(),
                )
            })
            .collect();
        all.sort_by_key(|one| one.0);
        all
    };
    let before = looks(&site.game);
    assert_eq!(before.len(), 4);
    assert_eq!(before[0].3, 1);

    let (game, mut client) = restarted(&flash);
    client.command("gamemode creative");
    client.wait(30);
    assert_eq!(looks(&game), before);
    let mut other = TestClient::on(&game, "Tester_2");
    let (_, mut packets) = other.join();
    packets.extend(other.wait(5));
    assert_eq!(
        new_ones(&packets)
            .iter()
            .filter(|one| one.0 > 60_000)
            .count(),
        4
    );
    let helmets = packets.iter().filter(|p| p.0 == clientbound::SET_EQUIPMENT);
    assert_eq!(helmets.count(), 1);
    // The frame still holds the same boots.
    let id = game
        .borrow()
        .ornaments
        .list()
        .position(|one| one.kind() == Some(Kind::Frame));
    let id = LAST - id.unwrap() as u16;
    client.stand(above(site.floor), 0.0, 0.0);
    client.command("gamemode survival");
    hit(&mut client, id);
    client.wait(1);
    let has = game
        .borrow()
        .pile
        .items()
        .iter()
        .flatten()
        .any(|loose| loose.stack == boots);
    assert!(has);
}

#[test]
fn only_the_nearest_are_in_memory() {
    const CHUNK: i32 = 16;
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.client.command("gamemode creative");
    // A row of pillars that leads far away, with frames on them.
    let (x, y, z) = site.floor;
    let mut count = 0;
    for step in 0..14 {
        let (x, z) = (x + step * CHUNK, z + 2);
        for dy in 1..4 {
            put(&site.game, (x, y + dy, z), block::STONE);
        }
        site.client.stand(above((x, y, z - 2)), 0.0, 0.0);
        site.client.hold(ITEM_FRAME.into());
        site.client.wait(2);
        for dy in 1..4 {
            for side in [NORTH, EAST, NORTH + 1, EAST - 1] {
                site.client.click((x, y + dy, z), side, MIDDLE);
                count += 1;
            }
        }
        site.client.wait(1);
    }
    println!("{count} frames, {} in memory", all(&site.game).len());
    assert!(count > MAX_ORNAMENTS && all(&site.game).len() <= MAX_ORNAMENTS);

    // Back at the start, the first ones are there again.
    site.client.stand(above(site.floor), 0.0, 0.0);
    let packets = site.client.wait(300);
    let near = |x: i32| {
        all(&site.game)
            .iter()
            .filter(|one| one.cell().x.abs_diff(x) < 2)
            .count()
    };
    assert_eq!([near(x), near(x + CHUNK)], [12, 12]);
    assert_eq!(near(x + 13 * CHUNK), 0);
    assert!(new_ones(&packets).len() >= 24);

    // At the other end, too.
    site.client.stand(above((x + 13 * CHUNK, y, z)), 0.0, 0.0);
    site.client.wait(300);
    let near = |x: i32| {
        all(&site.game)
            .iter()
            .filter(|one| one.cell().x.abs_diff(x) < 2)
            .count()
    };
    assert_eq!([near(x), near(x + 13 * CHUNK)], [0, 12]);
}

#[test]
fn a_region_can_be_full() {
    let mut site = room(&Ram::new());
    site.client.command("gamemode creative");
    site.client.hold(ITEM_FRAME.into());
    let mut placed = 0;
    for dx in -4..=4 {
        for dy in 1..=5 {
            for side in [NORTH, NORTH + 1] {
                site.client.click(site.beside(dx, dy, 3), side, MIDDLE);
                placed += 1;
            }
        }
    }
    assert!(placed > MAX_ORNAMENTS);
    let packets = site.client.wait(1);
    assert_eq!(all(&site.game).len(), MAX_ORNAMENTS);
    let hints = packets.iter().filter(|p| p.0 == clientbound::SYSTEM_CHAT);
    assert!(hints.count() > 0, "the player hears about it");
    // Once one is gone, there is space again.
    hit(&mut site.client, LAST);
    site.client.click(site.beside(0, 0, 0), UP, MIDDLE);
    site.client.wait(1);
    assert_eq!(all(&site.game).len(), MAX_ORNAMENTS);
}

#[test]
fn arrows_and_explosions_break_them() {
    const RELEASE: i32 = 6;
    let mut site = room(&Ram::new());
    let set_up = |site: &mut Site| {
        site.client.command("gamemode creative");
        site.client.hold(ITEM_FRAME.into());
        // At the height of the eyes.
        site.client.click(site.beside(0, 2, 3), NORTH, MIDDLE);
        site.client.hold(DIAMOND.into());
        touch(&mut site.client, LAST, 0.0);
        site.client.hold(ARMOR_STAND.into());
        site.client.click(site.beside(-3, 0, 0), UP, MIDDLE);
        site.client.hold(IRON_BOOTS.into());
        touch(&mut site.client, LAST - 1, 0.0);
        site.client.hold(0);
        site.client.wait(1);
        assert_eq!(kinds(site).len(), 2);
        site.client.command("gamemode survival");
        clear(site);
    };
    set_up(&mut site);
    let shoot = |site: &mut Site, yaw: f32| {
        site.give(HAND, BOW, 1);
        site.give(HAND + 1, ARROW, 1);
        site.client.stand(above(site.floor), yaw, 0.0);
        site.client.use_item(yaw, 0.0);
        site.client.wait(25);
        site.client.act(RELEASE, (0, 0, 0));
        site.client.wait(20);
        let game = site.game.borrow();
        game.shots.list().iter().flatten().count()
    };
    assert_eq!(shoot(&mut site, 0.0), 0, "the arrow is gone");
    assert_eq!(dropped(&site), [DIAMOND]);
    assert_eq!(shoot(&mut site, 0.0), 0);
    assert_eq!(shoot(&mut site, 90.0), 0);
    assert!(kinds(&site).is_empty());
    let mut want = [DIAMOND, ITEM_FRAME, ARMOR_STAND, IRON_BOOTS];
    want.sort();
    assert_eq!(dropped(&site), want);

    set_up(&mut site);
    let tnt = site.beside(0, 1, -2);
    put(&site.game, tnt, block::TNT);
    site.client.command("gamemode creative");
    site.client.hold(FLINT_AND_STEEL.into());
    site.client.click(tnt, UP, MIDDLE);
    site.client.wait(100);
    assert!(kinds(&site).is_empty());
    let left = dropped(&site);
    println!("{left:?}");
    assert!(
        !left.contains(&ARMOR_STAND),
        "explosions leave nothing of stands"
    );
    assert!(site.floor.1 > MIN_Y);
}

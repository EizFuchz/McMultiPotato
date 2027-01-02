//! Jukeboxes, chiseled bookshelves and decorated pots.

mod common;

use common::{
    client::{Packet, Ram, TestClient, start_with_animals},
    duel::Duel,
    site::{At, Site, above, look, put},
};
use mc_core::{
    blocks::{Block, Direction, Pos},
    bytes::Reader,
    containers::Kind,
    enchantments::kind::PROTECTION,
    generated::{
        discs::DISCS,
        ids::{
            block::{self, AIR, STONE},
            item::*,
            packet::play::clientbound,
            registry::*,
        },
    },
    herds::Species,
    inventory::Stack,
    mobs::{MAX_ANIMALS, Mob},
    monsters::MAX_MONSTERS,
    shots::{self, Shot},
    walking::Spot,
};

const HAND: usize = 36;
const UP: i32 = 1;
const MIDDLE: [f32; 3] = [0.5; 3];
const STARTS: i32 = 1010;
const STOPS: i32 = 1011;

fn pos((x, y, z): At) -> Pos {
    Pos { x, y, z }
}

/// The events of a kind, each with its place and number.
fn events(packets: &[Packet], kind: i32) -> Vec<(i64, i32)> {
    let events = packets.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
    let read = |packet: &Packet| {
        let mut p = Reader(&packet.1);
        (p.i32().unwrap() == kind).then(|| (p.i64().unwrap(), p.i32().unwrap()))
    };
    events.filter_map(read).collect()
}

fn count_of(packets: &[Packet], id: i32) -> usize {
    packets.iter().filter(|p| p.0 == id).count()
}

fn sounds(packets: &[Packet]) -> Vec<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds.map(|p| Reader(&p.1).varint().unwrap() - 1).collect()
}

fn inside(site: &Site, at: At) -> Vec<Stack> {
    let kind = Kind::of(look(&site.game, at)).unwrap();
    let game = &mut *site.game.borrow_mut();
    let mut stacks = vec![Stack::default(); 6];
    let edits = &mut game.world.edits;
    (game.containers.peek(edits, pos(at), kind, &mut stacks)).unwrap();
    stacks
}

/// The items on the ground.
fn dropped(site: &Site) -> Vec<(u16, u8)> {
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let mut items: Vec<_> = (items.map(|loose| (loose.stack.item, loose.stack.count))).collect();
    items.sort();
    items
}

fn sorted(mut items: Vec<(u16, u8)>) -> Vec<(u16, u8)> {
    items.sort();
    items
}

fn song(disc: u16) -> i32 {
    DISCS.iter().position(|one| one.0 == disc).unwrap() as i32
}

#[test]
fn jukeboxes_play_discs() {
    let mut duel = Duel::new();
    let at = duel.site.beside(2, 1, 1);
    put(&duel.site.game, at, block::JUKEBOX);
    duel.give(0, HAND, MUSIC_DISC_CAT);
    duel.site.client.click(at, UP, MIDDLE);
    let [own, other] = duel.wait(1);
    for packets in [&own, &other] {
        let started = events(packets, STARTS);
        assert_eq!((started.len(), started[0].1), (1, song(MUSIC_DISC_CAT)));
    }
    assert_eq!(look(&duel.site.game, at), block::JUKEBOX - 1);
    assert!(duel.site.slot(HAND).is_empty());
    // A note rises every second.
    let [own, _] = duel.wait(100);
    assert_eq!(count_of(&own, clientbound::LEVEL_PARTICLES), 5);

    // Another click takes it out, whatever is in the hand.
    duel.give(0, HAND, MUSIC_DISC_FAR);
    duel.site.client.click(at, UP, MIDDLE);
    let [own, other] = duel.wait(1);
    for packets in [&own, &other] {
        assert_eq!(events(packets, STOPS).len(), 1);
    }
    assert_eq!(dropped(&duel.site), [(MUSIC_DISC_CAT, 1)]);
    assert_eq!(look(&duel.site.game, at), block::JUKEBOX);
    let [own, _] = duel.wait(40);
    assert_eq!(count_of(&own, clientbound::LEVEL_PARTICLES), 0);

    // Whoever is far away doesn't hear it.
    let (x, y, z) = duel.site.beside(70, 0, 0);
    put(&duel.site.game, (x, y, z), STONE);
    duel.with(1, |player| player.at = above((x, y, z)));
    duel.site.client.click(at, UP, MIDDLE);
    let [own, other] = duel.wait(1);
    assert_eq!(events(&own, STARTS).len(), 1);
    assert_eq!(events(&other, STARTS), []);

    // Breaking it stops the music, and leaves both.
    duel.site.client.command("gamemode creative");
    duel.site.client.dig(at);
    let [own, _] = duel.wait(1);
    assert_eq!(events(&own, STOPS).len(), 1);
    assert!(dropped(&duel.site).contains(&(MUSIC_DISC_FAR, 1)));
}

#[test]
fn songs_come_to_an_end() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 1);
    put(&site.game, at, block::JUKEBOX);
    site.give(HAND, MUSIC_DISC_11, 1);
    site.client.click(at, UP, MIDDLE);
    let ticks = u32::from(DISCS[song(MUSIC_DISC_11) as usize].1);
    assert!(events(&site.client.wait(ticks + 18), STOPS).is_empty());
    assert_eq!(events(&site.client.wait(3), STOPS).len(), 1);
    assert_eq!(inside(&site, at)[0], Stack::one(MUSIC_DISC_11));
    assert_eq!(
        look(&site.game, at),
        block::JUKEBOX - 1,
        "it is still inside"
    );

    // Nothing else goes in, so that blocks can be placed on top.
    site.client.click(at, UP, MIDDLE);
    site.give(HAND, DIRT, 1);
    site.client.click(at, UP, MIDDLE);
    site.client.wait(1);
    let (x, y, z) = at;
    assert_eq!(look(&site.game, (x, y + 1, z)), block::DIRT);
    assert!(inside(&site, at)[0].is_empty());
}

#[test]
fn shelves_hold_books_where_players_click() {
    let mut site = Site::new();
    let at = site.beside(0, 2, 2);
    let shelf = Block::of(block::CHISELED_BOOKSHELF);
    let sides = [
        (Direction::North, 2),
        (Direction::South, 3),
        (Direction::West, 4),
        (Direction::East, 5),
    ];
    for (side, face) in sides {
        put(&site.game, at, shelf.with_facing(shelf.default, side));
        let empty = look(&site.game, at);
        for place in 0..6 {
            // From the left to the right as the player sees it, and from above.
            let (aside, down) = (place % 3, place / 3);
            let (aside, up) = ((aside as f32 + 0.5) / 3.0, 0.75 - down as f32 / 2.0);
            let cursor = match side {
                Direction::North => [1.0 - aside, up, 0.0],
                Direction::South => [aside, up, 1.0],
                Direction::West => [0.0, up, aside],
                _ => [1.0, up, 1.0 - aside],
            };
            site.give(HAND, BOOK, 2);
            site.client.click(at, face, cursor);
            let packets = site.client.wait(1);
            assert_eq!(sounds(&packets), [SOUND_CHISELED_BOOKSHELF_INSERT]);
            assert_eq!(site.slot(HAND).count, 1);
            assert_eq!(look(&site.game, at), empty - (32 >> place));
            let books: Vec<usize> = (inside(&site, at).iter().enumerate())
                .filter(|(_, stack)| !stack.is_empty())
                .map(|(i, _)| i)
                .collect();
            assert_eq!(books, [place]);
            // The next click takes it out again.
            site.client.click(at, face, cursor);
            let packets = site.client.wait(1);
            assert_eq!(sounds(&packets), [SOUND_CHISELED_BOOKSHELF_PICKUP]);
            assert_eq!(site.slot(HAND).count, 2);
            assert_eq!(look(&site.game, at), empty);
        }
    }

    // Nothing else goes in, but nothing is placed at its front either.
    put(&site.game, at, shelf.default);
    site.give(HAND, DIRT, 1);
    site.client.click(at, 2, MIDDLE);
    site.client.wait(1);
    assert_eq!(site.slot(HAND).count, 1);
    site.client.click(at, UP, MIDDLE);
    site.client.wait(1);
    assert!(site.slot(HAND).is_empty());

    // Enchanted books stay what they are, and everything falls out in the end.
    site.charm(0, HAND, ENCHANTED_BOOK, &[(PROTECTION, 4)]);
    let book = site.slot(HAND);
    site.client.click(at, 2, MIDDLE);
    let packets = site.client.wait(1);
    let sound = SOUND_CHISELED_BOOKSHELF_INSERT_ENCHANTED;
    assert_eq!(sounds(&packets), [sound]);
    site.client.command("gamemode creative");
    site.client.dig(at);
    site.client.wait(1);
    let game = site.game.borrow();
    let items: Vec<_> = game.pile.items().iter().flatten().collect();
    assert_eq!((items.len(), items[0].stack), (1, book));
}

#[test]
fn pots_take_one_kind_of_thing() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 2);
    let pot = |site: &Site| put(&site.game, at, block::DECORATED_POT);
    pot(&site);
    site.give(HAND, ARROW, 64);
    for count in 1..=64 {
        site.client.click(at, UP, MIDDLE);
        let packets = site.client.wait(1);
        assert_eq!(sounds(&packets), [SOUND_DECORATED_POT_INSERT]);
        assert_eq!(count_of(&packets, clientbound::BLOCK_EVENT), 1);
        assert_eq!(inside(&site, at)[0].count, count);
    }
    // It is full, and nobody gets anything out of it by hand.
    for item in [ARROW, DIRT, 0] {
        site.give(HAND, item, 1);
        site.client.click(at, UP, MIDDLE);
        let packets = site.client.wait(1);
        assert_eq!(sounds(&packets), [SOUND_DECORATED_POT_INSERT_FAIL]);
        assert_eq!(site.slot(HAND).count, u8::from(item != 0));
    }

    // A hand leaves the pot whole.
    let broken = |site: &mut Site, item: u16| {
        site.give(HAND, item, i32::from(item != 0));
        site.client.dig(at);
        site.client.wait(1);
        assert_eq!(look(&site.game, at), AIR);
        let left = dropped(site);
        *site.game.borrow_mut().pile = mc_core::loose::Pile::new();
        left
    };
    let left = broken(&mut site, 0);
    assert_eq!(left, sorted(vec![(ARROW, 64), (DECORATED_POT, 1)]));
    // A tool doesn't.
    pot(&site);
    assert_eq!(broken(&mut site, IRON_SWORD), [(BRICK, 4)]);

    // Neither does what flies, unless it is a bottle. For monsters, that depends on a rule.
    pot(&site);
    site.give(HAND, EMERALD, 1);
    site.client.click(at, UP, MIDDLE);
    site.client.wait(1);
    let own = site.game.borrow().players[0].as_ref().unwrap().id as u16;
    let shoot = |site: &mut Site, kind, by| {
        let mut spot = Spot::new(above(site.beside(1, 0, 0)));
        spot.rise(0.5);
        let shot = Shot::new(kind, by, spot, [0.0, 0.0, 1.0]);
        site.game.borrow_mut().shoot(shot);
        site.client.wait(5);
        look(&site.game, at)
    };
    assert_eq!(
        shoot(&mut site, shots::Kind::Bottle, own),
        block::DECORATED_POT
    );
    assert_eq!(
        shoot(&mut site, shots::Kind::Potion(0), own),
        block::DECORATED_POT
    );
    site.game.borrow_mut().clock.mob_griefing = false;
    assert_eq!(
        shoot(&mut site, shots::Kind::Snowball, 0),
        block::DECORATED_POT
    );
    assert_eq!(shoot(&mut site, shots::Kind::Snowball, own), AIR);
    assert_eq!(dropped(&site), sorted(vec![(BRICK, 4), (EMERALD, 1)]));
}

#[test]
fn hoppers_fill_and_empty_them() {
    for (holder, item, most, is_shown) in [
        (block::JUKEBOX, MUSIC_DISC_STAL, 1, true),
        (block::CHISELED_BOOKSHELF, BOOK, 6, true),
        (block::DECORATED_POT, EGG, 12, false),
    ] {
        let flash = Ram::new();
        let mut site = Site::on(&flash);
        let at = site.beside(0, 3, 2);
        let (x, y, z) = at;
        // The hopper comes first, because pots would take it.
        put(&site.game, at, STONE);
        site.client.command("gamemode creative");
        site.client.hold(HOPPER.into());
        site.client.click(at, UP, MIDDLE);
        put(&site.game, at, holder);
        assert_eq!(
            Kind::of(look(&site.game, (x, y + 1, z))),
            Some(Kind::Hopper)
        );
        let fill = |site: &Site, slot: usize, stack: Stack| {
            let game = &mut *site.game.borrow_mut();
            let edits = &mut game.world.edits;
            let above = pos((x, y + 1, z));
            (game
                .containers
                .poke(edits, above, Kind::Hopper, slot, stack))
            .unwrap();
        };
        fill(&site, 0, Stack::one(DIRT));
        fill(
            &site,
            1,
            Stack::new(item.into(), if most > 6 { 16 } else { 1 }),
        );
        for slot in 2..5 {
            fill(
                &site,
                slot,
                Stack::new(item.into(), if most > 6 { 0 } else { 3 }),
            );
        }
        if holder == block::DECORATED_POT {
            fill(&site, 0, Stack::default());
        }
        site.client.wait(8 * most + 4);
        let inside: u32 = (inside(&site, at).iter())
            .map(|stack| u32::from(stack.count))
            .sum();
        assert!(inside >= most && inside <= most + 1, "{inside} of {most}");
        assert_eq!(look(&site.game, at) != holder, is_shown);

        // Below, another one takes it out.
        put(&site.game, (x, y + 1, z), AIR);
        site.client.hold(HOPPER.into());
        let below = (x, y - 1, z);
        put(&site.game, (x, y - 2, z), STONE);
        site.client.click((x, y - 2, z), UP, MIDDLE);
        assert_eq!(Kind::of(look(&site.game, below)), Some(Kind::Hopper));
        site.client.wait(8 * (most + 2));
        assert_eq!(look(&site.game, at), holder);
        let mut stacks = [Stack::default(); 5];
        let game = &mut *site.game.borrow_mut();
        let edits = &mut game.world.edits;
        (game
            .containers
            .peek(edits, pos(below), Kind::Hopper, &mut stacks))
        .unwrap();
        let moved: u32 = stacks.iter().map(|stack| u32::from(stack.count)).sum();
        assert_eq!((stacks[0].item, moved), (item, inside));
    }
}

#[test]
fn skeletons_earn_discs() {
    let flash = Ram::new();
    let game = start_with_animals(&flash);
    let mut site = Site::on(&flash);
    site.game = game;
    site.client = TestClient::enter(&site.game, "Tester_1");
    site.client.command("gamemode creative");
    let (x, _, z) = site.game.borrow().spawn;
    for dx in -6..=6 {
        for dz in -6..=6 {
            put(&site.game, (x + dx, 200, z + dz), STONE);
        }
    }
    site.client.stand(above((x, 200, z)), 0.0, 0.0);
    let find = |site: &Site, species| {
        let game = site.game.borrow();
        let mut all = game.mobs.list().iter().flatten().copied();
        all.find(|mob: &Mob| mob.species == species && mob.motion.spot.cell.y > 190)
    };
    {
        let mut game = site.game.borrow_mut();
        (game.mobs.limit, game.mobs.monster_limit) = (MAX_ANIMALS, MAX_MONSTERS);
    }
    for (egg, dx) in [(SKELETON_SPAWN_EGG, -4), (CREEPER_SPAWN_EGG, 4)] {
        site.client.hold(egg.into());
        site.client.click((x + dx, 200, z + 2), UP, MIDDLE);
    }
    let skeleton = find(&site, Species::Skeleton).unwrap();
    let creeper = find(&site, Species::Creeper).unwrap();
    {
        let mut game = site.game.borrow_mut();
        let all = game.mobs.all_mut();
        let mob = all.into_iter().find(|mob| mob.id == creeper.id).unwrap();
        mob.health = 1.0;
        let mut spot = creeper.motion.spot;
        spot.rise(0.8);
        spot.shift([-1.0, 0.0]);
        let arrow = Shot::new(shots::Kind::Arrow, skeleton.id, spot, [1.5, 0.0, 0.0]);
        game.shoot(arrow);
    }
    site.client.wait(3);
    let items = dropped(&site);
    let discs = items
        .iter()
        .filter(|one| DISCS.iter().any(|disc| disc.0 == one.0));
    assert_eq!(discs.count(), 1, "{items:?}");
}

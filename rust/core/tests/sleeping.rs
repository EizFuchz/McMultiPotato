//! Sleeping in beds, and coming back to life beside them.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient},
    site::{At, Site, above, find, look, put},
};
use mc_core::{
    beds::Home,
    blocks::{Block, Direction, Pos, Property},
    bytes::{Put, Reader},
    clock::Clock,
    game::Player,
    generated::feats::ADVENTURE_SLEEP_IN_BED,
    generated::ids::{
        block, item,
        packet::play::{clientbound, serverbound},
        registry::{ENTITY_ITEM, SOUND_STRAW_BED_BREAK_LEAVE},
    },
    herds::Species,
};

const UP: i32 = 1;
const MIDDLE: [f32; 3] = [0.5; 3];

/// A platform at night, where nothing comes by itself.
fn night() -> Site {
    night_on(&Ram::new())
}

fn night_on(flash: &Ram) -> Site {
    let mut site = Site::on(flash);
    site.client.command("time set midnight");
    site.client.read();
    site
}

/// Puts a bed somewhere. `at` is the part with the pillow.
fn make_bed(game: &SharedGame, bed: u16, at: At, facing: Direction) {
    let (x, _, z) = facing.step();
    let kind = Block::of(bed);
    let state = kind.with_facing(bed, facing);
    put(game, at, kind.with(state, Property::Part, 0));
    let foot = (at.0 - x, at.1, at.2 - z);
    put(game, foot, kind.with(state, Property::Part, 1));
}

/// A red bed in front of the player, who looks to the south. Returns where the pillow is.
fn red_bed(site: &Site) -> At {
    let at = site.beside(0, 1, 2);
    make_bed(&site.game, block::RED_BED, at, Direction::South);
    at
}

fn with<T>(game: &SharedGame, slot: usize, act: impl FnOnce(&mut Player) -> T) -> T {
    act(game.borrow_mut().players[slot].as_mut().unwrap())
}

fn sleeps(game: &SharedGame, slot: usize) -> bool {
    with(game, slot, |p| p.sleeping.is_some())
}

fn home(game: &SharedGame, slot: usize) -> Option<At> {
    with(game, slot, |p| {
        p.home.map(|home| (home.bed.x, home.bed.y, home.bed.z))
    })
}

fn of_day(game: &SharedGame) -> u32 {
    game.borrow().clock.of_day()
}

/// Confirms the last time that the server moved the player, like a real client.
fn confirm(client: &mut TestClient, packets: &[Packet]) {
    let is_move = |p: &&Packet| p.0 == clientbound::PLAYER_POSITION;
    if let Some((_, contents)) = packets.iter().rfind(is_move) {
        let number = Reader(contents).varint().unwrap();
        client.write(serverbound::ACCEPT_TELEPORTATION, |p| p.varint(number));
    }
}

/// The names of the translated messages in these packets, and whether they are above the hotbar.
fn messages(packets: &[Packet]) -> Vec<(String, bool)> {
    let chat = packets.iter().filter(|p| p.0 == clientbound::SYSTEM_CHAT);
    let read = |(_, contents): &Packet| {
        let key = b"translate";
        let start = contents.windows(key.len()).position(|part| part == key)? + key.len();
        let len = usize::from(contents[start]) << 8 | usize::from(contents[start + 1]);
        let text = std::str::from_utf8(&contents[start + 2..][..len]).ok()?;
        Some((text.to_owned(), *contents.last()? == 1))
    };
    chat.filter_map(read).collect()
}

fn is_told(packets: &[Packet], key: &str, is_above_hotbar: bool) -> bool {
    messages(packets).contains(&(key.to_owned(), is_above_hotbar))
}

/// Where the server moved the player: the place, then the direction.
fn moved(packets: &[Packet]) -> Option<([f64; 3], [f32; 2])> {
    let mut p = find(packets, clientbound::PLAYER_POSITION)?;
    p.varint()?;
    let at = [p.f64()?, p.f64()?, p.f64()?];
    p.take(24)?;
    Some((at, [p.f32()?, p.f32()?]))
}

/// The posture and the bed that an entity is shown with.
fn pose(packets: &[Packet], id: i32) -> Option<(i32, bool)> {
    let details = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        if p.varint()? != id {
            return None;
        }
        let rest = p.0;
        let start = rest.windows(2).position(|part| part == [6, 20])?;
        let mut p = Reader(&rest[start + 2..]);
        let pose = p.varint()?;
        assert_eq!(p.take(2)?, [14, 11]);
        Some((pose, p.u8()? == 1))
    };
    details.rev().find_map(read)
}

#[test]
fn a_night_in_bed() {
    let mut site = night();
    let bed = red_bed(&site);
    site.client.click(bed, UP, MIDDLE);
    assert!(sleeps(&site.game, 0));
    let packets = site.client.wait(1);
    confirm(&mut site.client, &packets);
    let id = with(&site.game, 0, |p| p.id);
    assert!(site.has_done(ADVENTURE_SLEEP_IN_BED));
    let (at, _) = moved(&packets).unwrap();
    let lying = [
        f64::from(bed.0) + 0.5,
        f64::from(bed.1) + 9.0 / 16.0 + 0.125,
        f64::from(bed.2) + 0.5,
    ];
    assert_eq!(at, lying);
    assert_eq!(pose(&packets, id), Some((2, true)));
    assert!(is_told(&packets, "block.minecraft.set_spawn", false));
    assert!(is_told(&packets, "sleep.skipping_night", true));

    // The client can't walk around meanwhile.
    site.client.stand(above(site.floor), 0.0, 0.0);
    assert_eq!(with(&site.game, 0, |p| p.at), lying);

    let packets = site.client.wait(98);
    assert!(sleeps(&site.game, 0));
    assert!(moved(&packets).is_none());
    assert!(messages(&packets).is_empty());
    let packets = site.client.wait(3);
    confirm(&mut site.client, &packets);
    assert!(!sleeps(&site.game, 0));
    assert!(of_day(&site.game) < 5, "the sun rises");
    let mut wakes = find(&packets, clientbound::ANIMATE).unwrap();
    assert_eq!((wakes.varint(), wakes.u8()), (Some(id), Some(0)));
    assert_eq!(pose(&packets, id), Some((0, false)));
    // The player looked to the south, so the right side of the bed is in the west.
    let (at, [yaw, pitch]) = moved(&packets).unwrap();
    assert_eq!(at, above((bed.0 - 1, bed.1 - 1, bed.2)));
    assert_eq!((yaw, pitch), (-90.0, 0.0), "at the bed");
    assert!(messages(&packets).is_empty());

    let next = [at[0] - 1.0, at[1], at[2]];
    site.client.stand(next, 0.0, 0.0);
    assert_eq!(with(&site.game, 0, |p| p.at), next);
    assert_ne!(look(&site.game, bed), block::AIR);
}

#[test]
fn reasons_not_to_sleep() {
    let mut site = night();
    let bed = red_bed(&site);
    let foot = (bed.0, bed.1, bed.2 - 1);
    let try_it = |site: &mut Site, reason: &str| {
        site.client.click(foot, UP, MIDDLE);
        assert!(!sleeps(&site.game, 0), "{reason}");
        let packets = site.client.read();
        let key = format!("block.minecraft.bed.{reason}");
        assert!(
            is_told(&packets, &key, true),
            "{reason}: {:?}",
            messages(&packets)
        );
        assert!(moved(&packets).is_none());
        packets
    };

    // The bed is long: three blocks from its foot are near enough, and also from its head.
    let far = |distance: i32| above((bed.0, bed.1 - 1, bed.2 - 1 - distance));
    site.client.stand(far(4), 0.0, 0.0);
    try_it(&mut site, "too_far_away");
    assert_eq!(home(&site.game, 0), None);
    site.client.stand(above(site.floor), 0.0, 0.0);

    for part in [bed, foot] {
        let over = (part.0, part.1 + 1, part.2);
        put(&site.game, over, block::STONE);
        try_it(&mut site, "obstructed");
        put(&site.game, over, block::GLASS);
        site.client.command("time set noon");
        try_it(&mut site, "no_sleep");
        site.client.command("time set midnight");
        put(&site.game, over, block::AIR);
    }
    assert_eq!(home(&site.game, 0), Some(bed), "that also works by day");

    // A monster on the other side of the platform. Players in creative mode don't mind.
    site.game.borrow_mut().mobs.monster_limit = 1;
    site.client.command("gamemode creative");
    site.client.hold(Species::Zombie.egg().into());
    site.client
        .click(site.beside(-3, 0, 0), UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.command("gamemode survival");
    let packets = try_it(&mut site, "not_safe");
    assert!(
        !is_told(&packets, "block.minecraft.set_spawn", false),
        "not again"
    );
    site.client.command("gamemode creative");
    site.client.click(foot, UP, MIDDLE);
    assert!(sleeps(&site.game, 0));

    // Half a bed is no use.
    let mut site = night();
    let bed = red_bed(&site);
    put(&site.game, (bed.0, bed.1, bed.2 - 1), block::AIR);
    site.client.click(bed, UP, MIDDLE);
    assert!(!sleeps(&site.game, 0));
    assert!(messages(&site.client.read()).is_empty());
}

#[test]
fn everyone_has_to_sleep() {
    let mut site = night();
    let bed = red_bed(&site);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
    other.read();
    site.client.click(bed, UP, MIDDLE);
    let id = with(&site.game, 0, |p| p.id);
    let packets = site.client.wait(1);
    confirm(&mut site.client, &packets);
    assert!(is_told(&packets, "sleep.players_sleeping", true));
    other.now = site.client.now + 100;
    let packets = other.read();
    assert!(is_told(&packets, "sleep.players_sleeping", true));
    assert_eq!(pose(&packets, id), Some((2, true)));
    // The client puts the player into bed when it hears of it. If the movement came first, it would
    // add both, and the player would float above the bed.
    let number = |kind: i32| {
        let is_about =
            |(packet, contents): &Packet| *packet == kind && Reader(contents).varint() == Some(id);
        packets.iter().position(is_about).unwrap()
    };
    assert!(number(clientbound::SET_ENTITY_DATA) < number(clientbound::MOVE_ENTITY_POS_ROT));

    // There is only space for one.
    other.click(bed, UP, MIDDLE);
    let packets = other.read();
    assert!(is_told(&packets, "block.minecraft.bed.occupied", true));
    assert!(!sleeps(&site.game, 1));
    assert_eq!(home(&site.game, 1), None);

    site.client.now = other.now;
    let time = of_day(&site.game);
    site.client.wait(150);
    assert!(sleeps(&site.game, 0));
    assert!((140..=160).contains(&(of_day(&site.game) - time)));

    // The other one sleeps too, but not for long.
    let second = site.beside(2, 1, 2);
    make_bed(&site.game, block::STRAW_BED, second, Direction::South);
    other.now = site.client.now;
    other.click(second, UP, MIDDLE);
    let packets = other.wait(50);
    confirm(&mut other, &packets);
    assert!(is_told(&packets, "sleep.skipping_night", true));
    other.write(serverbound::PLAYER_COMMAND, |p| {
        p.varint(0);
        p.varint(0); // gets up
        p.varint(0);
    });
    assert!(!sleeps(&site.game, 1));
    let packets = other.wait(100);
    confirm(&mut other, &packets);
    assert!(is_told(&packets, "sleep.players_sleeping", true));
    assert!(sleeps(&site.game, 0));
    assert!(of_day(&site.game) > time);

    // Now only the one in bed is left.
    other.session.leave(&mut site.game.borrow_mut());
    site.client.now = other.now;
    let packets = site.client.wait(2);
    assert!(is_told(&packets, "sleep.skipping_night", true));
    assert!(!sleeps(&site.game, 0));
    assert!(of_day(&site.game) < 5);
}

#[test]
fn a_bed_of_straw() {
    let mut site = night();
    let bed = site.beside(0, 1, 2);
    let foot = (bed.0, bed.1, bed.2 - 1);
    make_bed(&site.game, block::STRAW_BED, bed, Direction::South);
    site.client.command("time set noon");
    site.client.click(foot, UP, MIDDLE);
    assert!(is_told(
        &site.client.read(),
        "block.minecraft.bed.no_sleep",
        true
    ));
    assert_ne!(look(&site.game, bed), block::AIR);
    site.client.command("time set midnight");
    site.client.click(foot, UP, MIDDLE);
    let packets = site.client.wait(1);
    confirm(&mut site.client, &packets);
    let (at, _) = moved(&packets).unwrap();
    assert_eq!(at[1], f64::from(bed.1) + 5.0 / 16.0 + 0.125);
    assert!(!is_told(&packets, "block.minecraft.set_spawn", false));
    let packets = site.client.wait(110);
    assert!(!sleeps(&site.game, 0));
    for part in [bed, foot] {
        assert_eq!(look(&site.game, part), block::AIR);
    }
    let sound = find(&packets, clientbound::SOUND).unwrap().varint();
    assert_eq!(sound, Some(SOUND_STRAW_BED_BREAK_LEAVE + 1));
    let mut events = find(&packets, clientbound::LEVEL_EVENT).unwrap();
    assert_eq!(events.i32(), Some(2001));
    let is_item = |p: &Packet| {
        let mut contents = Reader(&p.1);
        contents.varint();
        contents.take(16);
        p.0 == clientbound::ADD_ENTITY && contents.varint() == Some(ENTITY_ITEM)
    };
    assert!(!packets.iter().any(is_item), "nothing is left of it");
    let (at, _) = moved(&packets).unwrap();
    assert_eq!(at, above((bed.0 - 1, bed.1 - 1, bed.2)));
    assert_eq!(home(&site.game, 0), None);
}

#[test]
fn what_wakes_someone_up() {
    let sleeper = |bed: u16| {
        let mut site = night();
        let at = site.beside(0, 1, 2);
        make_bed(&site.game, bed, at, Direction::South);
        site.client.click(at, UP, MIDDLE);
        let packets = site.client.wait(1);
        confirm(&mut site.client, &packets);
        assert!(sleeps(&site.game, 0));
        (site, at)
    };

    // Dying of something is one thing, the end of the night another.
    let (mut site, _) = sleeper(block::RED_BED);
    site.client.command("kill");
    site.client.wait(1);
    assert!(!sleeps(&site.game, 0));
    let (mut site, _) = sleeper(block::RED_BED);
    site.client.command("time set day");
    site.client.wait(1);
    assert!(!sleeps(&site.game, 0));

    // Without a bed, players stay where they are.
    let (mut site, at) = sleeper(block::RED_BED);
    let lying = with(&site.game, 0, |p| p.at);
    put(&site.game, at, block::AIR);
    let packets = site.client.wait(1);
    assert!(!sleeps(&site.game, 0));
    assert_eq!(moved(&packets).unwrap().0, lying);
    let (mut site, at) = sleeper(block::RED_BED);
    put(&site.game, (at.0, at.1, at.2 - 1), block::AIR);
    site.client.wait(1);
    assert!(!sleeps(&site.game, 0));

    // Whoever leaves gets up first, also from a bed of straw.
    let (mut site, at) = sleeper(block::STRAW_BED);
    site.client.session.leave(&mut site.game.borrow_mut());
    assert_eq!(look(&site.game, at), block::AIR);
    let mut client = TestClient::on(&site.game, "Tester_1");
    client.join();
    assert!(!sleeps(&site.game, 0));
    let stands = with(&site.game, 0, |p| p.at);
    assert_eq!(stands, above((at.0 - 1, at.1 - 1, at.2)));

    // A zombie comes closer after the player fell asleep.
    let (mut site, at) = sleeper(block::RED_BED);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    site.game.borrow_mut().mobs.monster_limit = 1;
    other.stand(above(site.beside(-3, 0, -3)), 0.0, 0.0);
    other.hold(Species::Zombie.egg().into());
    other.click(site.beside(-2, 0, 2), UP, [0.5, 1.0, 0.5]);
    with(&site.game, 0, |p| p.loading = None);
    let lying = with(&site.game, 0, |p| p.at);
    let mut ticks = 0;
    while sleeps(&site.game, 0) {
        ticks += 1;
        assert!(ticks < 200, "the zombie does nothing");
        site.client.wait(1);
    }
    assert!(site.health().0 < 20.0);
    assert_ne!(with(&site.game, 0, |p| p.at), lying);
    assert_ne!(look(&site.game, at), block::AIR);
}

#[test]
fn a_low_ceiling_is_no_problem() {
    let mut site = night();
    let bed = red_bed(&site);
    for dz in -1..=0 {
        put(&site.game, (bed.0, bed.1 + 1, bed.2 + dz), block::GLASS);
        put(&site.game, (bed.0, bed.1 + 2, bed.2 + dz), block::STONE);
    }
    site.client.click(bed, UP, MIDDLE);
    site.client.wait(90);
    assert!(sleeps(&site.game, 0));
    assert_eq!(site.health().0, 20.0);
}

/// Gets into bed and out of it. Returns where the player stands then, relative to the pillow.
fn gets_up_at(site: &mut Site, bed: At, yaw: f32) -> (i32, f64, i32) {
    site.client.stand(above(site.floor), yaw, 0.0);
    site.client.click(bed, UP, MIDDLE);
    assert!(sleeps(&site.game, 0));
    let packets = site.client.read();
    confirm(&mut site.client, &packets);
    site.client.write(serverbound::PLAYER_COMMAND, |p| {
        p.varint(0);
        p.varint(0);
        p.varint(0);
    });
    let packets = site.client.read();
    confirm(&mut site.client, &packets);
    let ([x, y, z], _) = moved(&packets).unwrap();
    let whole = |c: f64, from: i32| (c - 0.5) as i32 - from;
    (whole(x, bed.0), y - f64::from(bed.1), whole(z, bed.2))
}

#[test]
fn where_someone_gets_up() {
    let mut site = night();
    let bed = red_bed(&site);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (-1, 0.0, 0));
    // The side that the player doesn't look at.
    assert_eq!(gets_up_at(&mut site, bed, 90.0), (1, 0.0, 0));
    assert_eq!(gets_up_at(&mut site, bed, -90.0), (-1, 0.0, 0));

    // The next places are taken, dangerous, or too low.
    let put_beside = |site: &Site, dx, dy, dz, state| {
        put(&site.game, (bed.0 + dx, bed.1 + dy, bed.2 + dz), state);
    };
    put_beside(&site, -1, 0, 0, block::STONE);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (-1, 0.0, -1));
    put_beside(&site, -1, 0, -1, block::FIRE);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (-1, 0.0, -2));
    put_beside(&site, -1, 1, -2, block::STONE);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (0, 0.0, -2));
    put_beside(&site, 0, -1, -2, block::MAGMA_BLOCK);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (1, 0.0, -2));
    put_beside(&site, 1, -1, -2, block::AIR);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (1, 0.0, -1));
    put_beside(&site, 1, 0, -1, block::OAK_SLAB);
    let state = look(&site.game, (bed.0 + 1, bed.1, bed.2 - 1));
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (1, 0.5, -1), "{state}");
    put_beside(&site, 1, 1, -1, block::STONE);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (1, 0.0, 0));
    for (dx, dz) in [(1, 0), (1, 1), (0, 1), (-1, 1)] {
        put_beside(&site, dx, 0, dz, block::STONE);
        put_beside(&site, dx, 1, dz, block::STONE);
    }
    put_beside(&site, -1, 1, 0, block::STONE);
    assert_eq!(
        gets_up_at(&mut site, bed, 0.0),
        (0, 9.0 / 16.0, 0),
        "on the bed"
    );
    // Better in the fire than in a wall.
    put_beside(&site, 0, 2, 0, block::STONE);
    put_beside(&site, 0, 2, -1, block::STONE);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (-1, 0.0, -1));
}

#[test]
fn a_bunk_bed() {
    let mut site = night();
    let below = red_bed(&site);
    let bed = (below.0, below.1 + 1, below.2);
    make_bed(&site.game, block::RED_BED, bed, Direction::South);
    let (x, y, z) = (below.0 - 1, below.1, below.2);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (-1, -1.0, 0));
    put(&site.game, (x, y, z), block::STONE);
    assert_eq!(gets_up_at(&mut site, bed, 0.0), (-1, 0.0, 0));
}

fn respawn(site: &mut Site) -> Vec<Packet> {
    site.client.command("kill");
    site.client.wait(1);
    site.client
        .write(serverbound::CLIENT_COMMAND, |p| p.varint(0));
    let packets = site.client.read();
    confirm(&mut site.client, &packets);
    packets
}

#[test]
fn home_is_beside_the_bed() {
    let flash = Ram::new();
    let mut site = night_on(&flash);
    let spawn = moved(&respawn(&mut site)).unwrap().0;
    let has_no_home = |packets: &[Packet]| {
        let mut events = packets.iter().filter(|p| p.0 == clientbound::GAME_EVENT);
        events.any(|p| p.1[0] == 0)
    };
    site.client.stand(above(site.floor), 0.0, 0.0);
    let bed = red_bed(&site);
    site.client.command("time set noon");
    site.client.click(bed, UP, MIDDLE);
    let packets = site.client.read();
    assert!(is_told(&packets, "block.minecraft.set_spawn", false));
    let packets = respawn(&mut site);
    let beside = above((bed.0 - 1, bed.1 - 1, bed.2));
    let (at, [yaw, _]) = moved(&packets).unwrap();
    assert_eq!((at, yaw), (beside, -90.0));
    assert!(!has_no_home(&packets));

    // The server remembers it, also after a restart.
    site.client.session.leave(&mut site.game.borrow_mut());
    drop(site);
    let game = common::client::start(&flash);
    let mut client = TestClient::on(&game, "Tester_1");
    client.join();
    assert_eq!(home(&game, 0), Some(bed));
    let floor = (bed.0, bed.1 - 1, bed.2 - 2);
    let mut site = Site {
        game,
        client,
        floor,
    };
    assert_eq!(moved(&respawn(&mut site)).unwrap().0, beside);

    // Without the bed, the player starts where everyone does.
    put(&site.game, bed, block::AIR);
    let packets = respawn(&mut site);
    assert_eq!(moved(&packets).unwrap().0, spawn);
    assert!(has_no_home(&packets));
    assert_eq!(home(&site.game, 0), None);
    assert!(!has_no_home(&respawn(&mut site)), "only once");
}

#[test]
fn homes_everywhere() {
    let flash = Ram::new();
    let mut site = night_on(&flash);
    let limit = 29_999_984;
    let places = [
        (0, 0, 0),
        (-1, -64, 1),
        (limit, 319, -limit),
        (-limit, 100, limit),
        (8191, 5, -8192),
    ];
    for (x, y, z) in places {
        for yaw in [0.0, 90.0, 180.0, -90.0, 45.0] {
            let bed = Pos { x, y, z };
            with(&site.game, 0, |p| p.home = Some(Home { bed, yaw }));
            site.client.session.leave(&mut site.game.borrow_mut());
            site.client = TestClient::on(&site.game, "Tester_1");
            site.client.join();
            let home = with(&site.game, 0, |p| p.home).unwrap();
            assert_eq!(home.bed, bed);
            assert!(
                (home.yaw - yaw).rem_euclid(360.0) < 0.01,
                "{yaw} {}",
                home.yaw
            );
        }
    }
}

#[test]
fn a_soft_landing() {
    let mut site = night();
    let bed = red_bed(&site);
    let fall = |site: &mut Site, height: f64, state: u16| {
        site.client.wait(20); // the last fall protects for a moment
        put(&site.game, bed, state);
        with(&site.game, 0, |p| p.body.health = 20.0);
        let top = f64::from(Block::of(state).height) / 16.0;
        let [x, y, z] = above((bed.0, bed.1 - 1, bed.2));
        site.client.write(serverbound::MOVE_PLAYER_POS, |p| {
            [x, y + top + height, z].iter().for_each(|&c| p.f64(c));
            p.u8(0);
        });
        site.client.stand([x, y + top, z], 0.0, 0.0);
        20.0 - site.health().0
    };
    assert_eq!(fall(&mut site, 10.0, block::STONE), 7.0);
    assert_eq!(fall(&mut site, 10.0, block::RED_BED), 2.0, "half as high");
    assert_eq!(fall(&mut site, 10.0, block::STRAW_BED), 7.0);
    assert_eq!(fall(&mut site, 6.0, block::RED_BED), 0.0);
}

#[test]
fn the_time_is_kept() {
    let flash = Ram::new();
    let mut clock = Clock::new();
    for days in [0, 1, 2, 3, 100, 20_000] {
        let game = common::client::start(&flash);
        if days > 0 {
            assert_eq!(game.borrow().clock, clock);
        }
        for _ in 0..=days {
            clock.set(3);
            clock.set(23_999);
            clock.set(17_000);
        }
        let mut game = game.borrow_mut();
        game.clock = clock;
        game.set_time(17_000).unwrap();
    }
    assert_eq!(common::client::start(&flash).borrow().clock, clock);
}

#[test]
fn beds_of_all_colours() {
    let mut site = night();
    let items = [item::WHITE_BED, item::RED_BED, item::STRAW_BED];
    for item in items {
        site.client.command("gamemode creative");
        site.client.hold(item.into());
        site.client.stand(above(site.floor), 0.0, 0.0);
        site.client.click(site.beside(0, 0, 1), UP, [0.5, 1.0, 0.5]);
        site.client.hold(0);
        let (foot, head) = (site.beside(0, 1, 1), site.beside(0, 1, 2));
        assert_ne!(look(&site.game, head), block::AIR);
        site.client.click(foot, UP, MIDDLE);
        let packets = site.client.wait(101);
        confirm(&mut site.client, &packets);
        assert!(!sleeps(&site.game, 0), "the night is over");
        assert!(of_day(&site.game) < 5);
        put(&site.game, head, block::AIR);
        put(&site.game, foot, block::AIR);
        site.client.command("time set midnight");
    }
}

#[test]
fn storms_are_dark_enough_and_end_in_the_morning() {
    let mut site = Site::new();
    let bed = red_bed(&site);
    let weather = |site: &Site| site.game.borrow().clock.weather;
    site.client.command("time set noon");
    site.client.command("weather rain");
    site.client.wait(101);
    assert!(weather(&site).is_raining());
    site.client.click(bed, UP, MIDDLE);
    site.client.wait(2);
    assert!(!sleeps(&site.game, 0));
    site.client.command("weather thunder");
    site.client.wait(101);
    site.client.click(bed, UP, MIDDLE);
    site.client.wait(2);
    assert!(sleeps(&site.game, 0));
    site.client.wait(300);
    assert!(!sleeps(&site.game, 0));
    assert!(of_day(&site.game) < 300);
    assert!(!weather(&site).is_raining());
    site.client.wait(5000);
    assert!(!weather(&site).is_raining());
}

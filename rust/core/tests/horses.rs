//! Horses: taming, feeding, saddles and armour, and riding.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{At, Site, above, put},
};
use mc_core::{
    bytes::{Put, Reader},
    game::Player,
    generated::feats::HUSBANDRY_TAME_AN_ANIMAL,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    horses::Build,
    inventory::Stack,
    mobs::{MAX_ANIMALS, Mob},
    monsters::mood,
    pets::Bond,
    walking::{Motion, Spot},
};

const UP: i32 = 1;
const HAND: usize = 36;
/// How high a rider is above the horse's feet.
const SEAT: f64 = 0.84375;

fn yard() -> Site {
    yard_on(&Ram::new())
}

/// A big platform where nothing comes by itself.
fn yard_on(flash: &Ram) -> Site {
    let mut site = Site::on(flash);
    for dx in -20..=20 {
        for dz in -20..=20 {
            put(&site.game, site.beside(dx, 0, dz), block::STONE);
        }
    }
    site.game.borrow_mut().mobs.limit = 0;
    let own = above(site.beside(0, 0, 0));
    site.client.stand(own, 0.0, 0.0);
    site.client.read();
    site
}

fn with<T>(site: &Site, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[0].as_mut().unwrap())
}

fn place(site: &Site) -> [f64; 3] {
    with(site, |player| player.at)
}

fn all(site: &Site) -> Vec<Mob> {
    let game = site.game.borrow();
    let all = game.mobs.list().iter().flatten();
    all.filter(|mob| mob.motion.spot.cell.y > 150)
        .copied()
        .collect()
}

fn now(site: &Site, mob: &Mob) -> Mob {
    let all = all(site);
    all.into_iter().find(|other| other.id == mob.id).unwrap()
}

fn adjust(site: &Site, mob: &Mob, act: impl FnOnce(&mut Mob)) -> Mob {
    let mut game = site.game.borrow_mut();
    let mob = game.mobs.all_mut().find(|m| m.id == mob.id).unwrap();
    act(mob);
    *mob
}

/// A grown-up horse on a block of the platform.
fn horse(site: &mut Site, dx: i32, dz: i32) -> Mob {
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let before: Vec<u16> = all(site).iter().map(|mob| mob.id).collect();
    site.client.command("gamemode creative");
    site.client.hold(HORSE_SPAWN_EGG.into());
    let at = site.beside(dx, 0, dz);
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.command("gamemode survival");
    site.game.borrow_mut().mobs.limit = 0;
    let new: Vec<_> = all(site)
        .into_iter()
        .filter(|mob| !before.contains(&mob.id))
        .collect();
    assert_eq!(new.len(), 1);
    assert_eq!((new[0].species, new[0].age), (Species::Horse, 0));
    adjust(site, &new[0], |mob| {
        mob.build.health = 5;
        mob.health = 20.0;
    })
}

fn tame(site: &mut Site, dx: i32, dz: i32) -> Mob {
    let mob = horse(site, dx, dz);
    adjust(site, &mob, |mob| mob.bond.owner = Bond::SOMEONE)
}

fn saddled(site: &mut Site, dx: i32, dz: i32) -> Mob {
    let mob = tame(site, dx, dz);
    adjust(site, &mob, |mob| mob.build.has_saddle = true)
}

fn interact(client: &mut TestClient, mob: &Mob) {
    client.write(serverbound::INTERACT, |p| {
        p.varint(mob.id.into());
        p.varint(0); // main hand
        p.u8(0); // the middle
        p.bool(false);
    });
}

fn sneak(client: &mut TestClient, on: bool) {
    client.write(serverbound::PLAYER_INPUT, |p| {
        p.u8(if on { 0x20 } else { 0 })
    });
}

fn lead(client: &mut TestClient, at: [f64; 3], yaw: f32, on_ground: bool) {
    client.write(serverbound::MOVE_VEHICLE, |p| {
        at.iter().for_each(|&c| p.f64(c));
        p.f32(yaw);
        p.f32(0.0);
        p.bool(on_ground);
    });
}

/// What `PLAYER_COMMAND` can say about horses.
const LEAP: i32 = 3;
const OPEN: i32 = 5;

fn command(client: &mut TestClient, kind: i32) {
    client.write(serverbound::PLAYER_COMMAND, |p| {
        p.varint(1);
        p.varint(kind);
        p.varint(100);
    });
}

fn events(packets: &[Packet], mob: &Mob) -> Vec<u8> {
    let events = packets.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
    let events = events.map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.i32().unwrap(), p.u8().unwrap())
    });
    let own = events.filter(|(id, _)| *id == i32::from(mob.id));
    own.map(|(_, event)| event).collect()
}

fn count(packets: &[Packet], sound: i32) -> usize {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds
        .filter(|(_, contents)| Reader(contents).varint() == Some(sound + 1))
        .count()
}

/// Everything of one kind that a client was told about a horse, without its number.
fn about(packets: &[Packet], kind: i32, mob: &Mob) -> Vec<Vec<u8>> {
    let all = packets.iter().filter(|p| p.0 == kind);
    all.filter_map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.varint()? == i32::from(mob.id)).then(|| p.0.to_vec())
    })
    .collect()
}

fn contains(data: &[u8], part: &[u8]) -> bool {
    data.windows(part.len()).any(|w| w == part)
}

/// Whether the player sits on a horse.
fn rides(site: &Site, mob: &Mob) -> bool {
    with(site, |p| p.seat.is_some_and(|seat| seat.id == mob.id))
}

fn items(site: &Site) -> Vec<u16> {
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    items.map(|item| item.stack.item).collect()
}

/// Whether a player is next to a place, as far as that matters.
#[track_caller]
fn assert_near(a: [f64; 3], b: [f64; 3]) {
    let is_near = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    assert!(is_near, "{a:?} instead of {b:?}");
}

/// Moves a horse somewhere else, where it stands still.
fn bring(site: &Site, mob: &Mob, at: At) -> Mob {
    adjust(site, mob, |mob| {
        mob.motion = Motion::new(Spot::new(above(at)));
    })
}

#[test]
fn horses_decide_whom_they_trust() {
    let mut site = yard();
    let mut wild = horse(&mut site, 2, 2);
    let (mut throws, mut way, mut mounted) = (0, 0.0f64, 0);
    for _ in 0..4000 {
        let mob = now(&site, &wild);
        if mob.bond.owner != 0 {
            break;
        }
        if !rides(&site, &mob) {
            let at = place(&site);
            let to = mob.motion.spot.exact();
            way += (at[0] - to[0]).hypot(at[2] - to[2]);
            bring(&site, &mob, site.beside(1, 0, 2));
            let own = above(site.beside(0, 0, 0));
            with(&site, |p| p.at = own);
            interact(&mut site.client, &mob);
            assert!(rides(&site, &mob));
            mounted += 1;
        }
        let temper = now(&site, &wild).swell;
        let packets = site.client.wait(1);
        let events = events(&packets, &wild);
        if events.contains(&6) {
            throws += 1;
            assert!(!rides(&site, &wild));
            assert_eq!(now(&site, &wild).swell, temper + 5);
            assert_eq!(count(&packets, SOUND_HORSE_ANGRY), 1);
            assert!(now(&site, &wild).is_in(mood::REARS));
        }
        if events.contains(&7) {
            assert!(rides(&site, &wild), "the player may stay");
            assert!(site.has_done(HUSBANDRY_TAME_AN_ANIMAL));
        }
        wild = now(&site, &wild);
    }
    assert_ne!(wild.bond.owner, 0, "{throws}");
    assert!(throws >= 1 && mounted == throws + 1, "{throws} {mounted}");
    assert!(way / f64::from(mounted) > 1.0, "it ran around: {way}");
}

#[test]
fn wild_horses_run_around_with_their_riders() {
    let mut site = yard();
    let mob = horse(&mut site, 1, 1);
    interact(&mut site.client, &mob);
    let start = now(&site, &mob).motion.spot;
    let mut far = 0.0f32;
    for _ in 0..200 {
        adjust(&site, &mob, |mob| mob.swell = 0);
        site.client.wait(1);
        if !rides(&site, &mob) {
            interact(&mut site.client, &mob); // it is right beside the player
            continue;
        }
        let spot = now(&site, &mob).motion.spot;
        far = far.max(start.square_to(&spot));
        let [x, y, z] = spot.exact();
        assert_near(place(&site), [x, y + SEAT, z]);
    }
    assert!(far > 9.0, "{far}");
}

#[test]
fn wild_horses_do_not_like_things_in_hands() {
    let mut site = yard();
    let mob = horse(&mut site, 1, 1);
    for item in [SADDLE, STICK] {
        site.give(HAND, item, 1);
        interact(&mut site.client, &mob);
        let packets = site.client.read();
        assert!(!rides(&site, &mob));
        assert!(!now(&site, &mob).build.has_saddle);
        assert_eq!(count(&packets, SOUND_HORSE_ANGRY), 1);
        assert_eq!(site.slot(HAND).count, 1);
        site.client.wait(25);
        assert!(!now(&site, &mob).is_in(mood::REARS));
    }
}

#[test]
fn food_heals_and_calms() {
    let meals = [
        (WHEAT, 2.0, 3),
        (SUGAR, 1.0, 3),
        (HAY_BLOCK, 20.0, 0),
        (APPLE, 3.0, 3),
        (CARROT, 3.0, 3),
        (RED_MUSHROOM, 3.0, 3),
        (GOLDEN_CARROT, 4.0, 5),
        (GOLDEN_APPLE, 10.0, 10),
    ];
    let mut site = yard();
    let mob = horse(&mut site, 1, 1);
    for (item, heals, calms) in meals {
        adjust(&site, &mob, |mob| {
            mob.health = 5.0;
            mob.swell = 0;
        });
        site.give(HAND, item, 2);
        interact(&mut site.client, &mob);
        let fed = now(&site, &mob);
        let most: f32 = 20.0;
        assert_eq!(fed.health, most.min(5.0 + heals), "{item}");
        assert_eq!(fed.swell, calms, "{item}");
        assert_eq!(site.slot(HAND).count, 1);
        let packets = site.client.wait(1);
        assert_eq!(count(&packets, SOUND_HORSE_EAT), 1);
        let looks = about(&packets, clientbound::SET_ENTITY_DATA, &mob);
        assert!(contains(looks.last().unwrap(), &[18, 0, 64]), "it chews");
        let health = [&[9, 3][..], &fed.health.to_be_bytes()].concat();
        assert!(contains(looks.last().unwrap(), &health));
    }
    // Hay doesn't make a healthy one any better.
    adjust(&site, &mob, |mob| mob.health = 20.0);
    site.give(HAND, HAY_BLOCK, 2);
    interact(&mut site.client, &mob);
    assert_eq!(site.slot(HAND).count, 2);
    assert!(!rides(&site, &mob));
    site.give(HAND, WHEAT, 2);
    interact(&mut site.client, &mob);
    assert_eq!(site.slot(HAND).count, 1, "a wild one still gets calmer");
    adjust(&site, &mob, |mob| mob.bond.owner = Bond::SOMEONE);
    interact(&mut site.client, &mob);
    assert_eq!(site.slot(HAND).count, 1, "a tame one doesn't need that");
}

#[test]
fn saddles_and_armour_are_put_on() {
    let mut site = yard();
    let mob = tame(&mut site, 1, 1);
    site.client.wait(5);
    for item in [SADDLE, DIAMOND_HORSE_ARMOR] {
        site.give(HAND, item, 1);
        interact(&mut site.client, &mob);
        assert!(site.slot(HAND).is_empty() && !rides(&site, &mob));
    }
    let build = now(&site, &mob).build;
    assert_eq!(build.items(), [SADDLE, DIAMOND_HORSE_ARMOR]);
    let packets = site.client.wait(1);
    assert_eq!(count(&packets, SOUND_HORSE_SADDLE), 1);
    assert_eq!(count(&packets, SOUND_HORSE_ARMOR), 1);
    let shown = about(&packets, clientbound::SET_EQUIPMENT, &mob);
    assert_eq!(shown.last().unwrap()[0], 6 | 0x80, "the armour comes first");
    // A second one stays in the hand, and the player gets on.
    site.give(HAND, SADDLE, 1);
    interact(&mut site.client, &mob);
    assert_eq!(site.slot(HAND).count, 1);
    assert!(rides(&site, &mob));
}

fn strength(site: &mut Site, mob: &Mob, harm: f32) -> f32 {
    adjust(site, mob, |mob| mob.health = 20.0);
    site.client.wait(25);
    let before = now(site, mob).health;
    with(site, |p| p.sprinting = false);
    site.give(HAND, DIAMOND_SWORD, 1);
    site.client.wait(25);
    site.client
        .write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
    let after = now(site, mob).health;
    assert!(after < before && harm > 0.0);
    before - after
}

#[test]
fn armour_protects_horses() {
    let mut site = yard();
    let mob = tame(&mut site, 1, 1);
    let bare = strength(&mut site, &mob, 7.0);
    assert_eq!(bare, 7.0);
    bring(&site, &mob, site.beside(1, 0, 1));
    adjust(&site, &mob, |mob| mob.build.armour = 4); // diamond
    let less = strength(&mut site, &mob, 7.0);
    // 11 points, and the toughness of 2: 11 - 7 / (2 + 2 / 4) = 8.2 of 25.
    assert!((less - 7.0 * (1.0 - 8.2 / 25.0)).abs() < 0.01, "{less}");
}

/// A click in the window that is open: 0 for a normal one, 1 with the shift key.
fn click(site: &mut Site, number: i32, slot: i16, mode: i32) {
    site.client.write(serverbound::CONTAINER_CLICK, |p| {
        p.varint(number);
        p.varint(0);
        p.i16(slot);
        p.u8(0);
        p.varint(mode);
        p.varint(0);
        p.varint(0); // nothing in the hand
    });
}

fn window(packets: &[Packet], mob: &Mob) -> i32 {
    let opened = packets
        .iter()
        .find(|p| p.0 == clientbound::MOUNT_SCREEN_OPEN);
    let mut p = Reader(&opened.expect("a window opens").1);
    let number = p.varint().unwrap();
    assert_eq!(p.varint(), Some(0), "no chest");
    assert_eq!(p.i32(), Some(mob.id.into()));
    assert!(p.0.is_empty());
    number
}

#[test]
fn horses_have_a_window() {
    let mut site = yard();
    let mob = tame(&mut site, 1, 1);
    site.give(HAND, SADDLE, 1);
    site.give(HAND + 1, IRON_HORSE_ARMOR, 1);
    site.give(HAND + 2, DIRT, 5);
    site.client.read();
    sneak(&mut site.client, true);
    interact(&mut site.client, &mob);
    let number = window(&site.client.read(), &mob);
    assert!(!rides(&site, &mob));
    // After the two places of the horse come 27 of the inventory, and then the hotbar.
    const HOTBAR: i16 = 2 + 27;
    click(&mut site, number, HOTBAR + 2, 1);
    assert_eq!(now(&site, &mob).build.items(), [0, 0], "dirt fits nowhere");
    click(&mut site, number, HOTBAR, 1);
    assert_eq!(now(&site, &mob).build.items(), [SADDLE, 0]);
    click(&mut site, number, HOTBAR + 1, 1);
    assert_eq!(now(&site, &mob).build.items(), [SADDLE, IRON_HORSE_ARMOR]);
    assert!(site.slot(HAND).is_empty() && site.slot(HAND + 1).is_empty());
    assert_eq!(site.count(DIRT), 5);
    // Taking the armour and trying to put it where the saddle belongs.
    click(&mut site, number, 1, 0);
    assert_eq!(now(&site, &mob).build.items(), [SADDLE, 0]);
    click(&mut site, number, 0, 0);
    assert_eq!(now(&site, &mob).build.items(), [SADDLE, 0]);
    click(&mut site, number, 1, 0);
    assert_eq!(now(&site, &mob).build.items(), [SADDLE, IRON_HORSE_ARMOR]);
    click(&mut site, number, 0, 1);
    assert_eq!(now(&site, &mob).build.items(), [0, IRON_HORSE_ARMOR]);
    assert_eq!(site.count(SADDLE), 1);
    // It closes as soon as the horse is too far away.
    site.client.read();
    bring(&site, &mob, site.beside(12, 0, 12));
    let packets = site.client.wait(2);
    assert!(packets.iter().any(|p| p.0 == clientbound::CONTAINER_CLOSE));
    click(&mut site, number, 1, 1);
    assert_eq!(now(&site, &mob).build.items(), [0, IRON_HORSE_ARMOR]);
}

#[test]
fn riders_open_the_window_with_their_own_key() {
    let mut site = yard();
    let mob = horse(&mut site, 1, 1);
    adjust(&site, &mob, |mob| mob.swell = 0);
    interact(&mut site.client, &mob);
    command(&mut site.client, OPEN);
    let is_open = |p: &Packet| p.0 == clientbound::MOUNT_SCREEN_OPEN;
    assert!(!site.client.read().iter().any(is_open), "a wild one");
    adjust(&site, &mob, |mob| mob.bond.owner = Bond::SOMEONE);
    if !rides(&site, &mob) {
        interact(&mut site.client, &mob);
    }
    command(&mut site.client, OPEN);
    window(&site.client.read(), &mob);
    assert!(rides(&site, &mob));
}

#[test]
fn special_things_are_not_lost_on_horses() {
    let mut site = yard();
    let mob = tame(&mut site, 1, 1);
    let named = Stack {
        extra: 7,
        ..Stack::one(SADDLE)
    };
    with(&site, |p| p.inventory.set(HAND as i32, named));
    interact(&mut site.client, &mob);
    assert!(!now(&site, &mob).build.has_saddle);
    assert_eq!(site.slot(HAND).item, SADDLE);
}

#[test]
fn riders_steer_horses_with_a_saddle() {
    let mut site = yard();
    let mob = saddled(&mut site, 1, 1);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(-3, 0, 0)), 0.0, 0.0);
    site.client.wait(5);
    other.read();
    interact(&mut site.client, &mob);
    let packets = site.client.read();
    let crew = about(&packets, clientbound::SET_PASSENGERS, &mob);
    let own = with(&site, |p| p.id) as u8;
    assert_eq!(crew, [[1, own]]);
    // What its client has to know: how fast it is, how high it jumps, how healthy it can be.
    let told = about(&packets, clientbound::UPDATE_ATTRIBUTES, &mob);
    let build = now(&site, &mob).build;
    let mut p = Reader(&told[0]);
    assert_eq!(p.varint(), Some(3));
    for (attribute, value) in [
        (ATTRIBUTE_MOVEMENT_SPEED, build.pace()),
        (ATTRIBUTE_JUMP_STRENGTH, build.leap()),
        (ATTRIBUTE_MAX_HEALTH, 20.0),
    ] {
        assert_eq!(p.varint(), Some(attribute));
        assert!((p.f64().unwrap() - f64::from(value)).abs() < 1e-6);
        assert_eq!(p.varint(), Some(0));
    }
    let seen = other.read();
    let crew = about(&seen, clientbound::SET_PASSENGERS, &mob);
    assert_eq!(crew, [[1, own]]);
    assert!(about(&seen, clientbound::UPDATE_ATTRIBUTES, &mob).is_empty());

    let [x, y, z] = now(&site, &mob).motion.spot.exact();
    let mut gallops = 0;
    for step in 1..=20 {
        let at = [x, y, z + 0.5 * f64::from(step)];
        lead(&mut site.client, at, -30.0, true);
        gallops += count(&other.wait(1), SOUND_HORSE_GALLOP);
        assert_near(now(&site, &mob).motion.spot.exact(), at);
        assert_near(place(&site), [at[0], at[1] + SEAT, at[2]]);
    }
    assert_eq!(gallops, 2);
    other.wait(40);
    let still = now(&site, &mob);
    assert_near(still.motion.spot.exact(), [x, y, z + 10.0]);
    assert!((still.shown.yaw as i8 as f32 * 360.0 / 256.0 + 30.0).abs() < 1.5);

    // Without a saddle, it does what it wants.
    adjust(&site, &mob, |mob| mob.build.has_saddle = false);
    lead(&mut site.client, [x, y, z], 0.0, true);
    assert_near(now(&site, &mob).motion.spot.exact(), [x, y, z + 10.0]);
    assert!(rides(&site, &mob));
}

#[test]
fn riders_get_off_beside_their_horse() {
    let mut site = yard();
    let mob = saddled(&mut site, 1, 1);
    interact(&mut site.client, &mob);
    let [x, y, z] = now(&site, &mob).motion.spot.exact();
    lead(&mut site.client, [x, y, z], 0.0, true); // to the south, so that west is right
    site.client.wait(2);
    sneak(&mut site.client, true);
    let packets = site.client.read();
    assert!(!rides(&site, &mob));
    let crew = about(&packets, clientbound::SET_PASSENGERS, &mob);
    assert_eq!(crew, [[0]]);
    let order = |kind: i32| packets.iter().position(|p| p.0 == kind).unwrap();
    assert!(order(clientbound::SET_PASSENGERS) < order(clientbound::PLAYER_POSITION));
    assert_near(place(&site), [x - 0.9983, y, z]);

    // With a wall on that side, they get off on the other one.
    let mob = bring(&site, &mob, site.beside(1, 0, 1));
    for dy in 1..=3 {
        for dz in 0..=2 {
            put(&site.game, site.beside(0, dy, dz), block::STONE);
        }
    }
    sneak(&mut site.client, false);
    interact(&mut site.client, &mob);
    assert!(rides(&site, &mob));
    lead(&mut site.client, [x, y, z], 0.0, true);
    sneak(&mut site.client, true);
    assert_near(place(&site), [x + 0.9983, y, z]);
}

#[test]
fn horses_rear_when_they_jump_and_fall_softly() {
    let mut site = yard();
    let mob = saddled(&mut site, 1, 1);
    interact(&mut site.client, &mob);
    site.client.wait(3);
    command(&mut site.client, LEAP);
    let packets = site.client.wait(2);
    assert_eq!(count(&packets, SOUND_HORSE_JUMP), 1);
    let looks = about(&packets, clientbound::SET_ENTITY_DATA, &mob);
    assert!(contains(looks.last().unwrap(), &[18, 0, 32 | 2]));
    let looks = site.client.wait(25);
    let looks = about(&looks, clientbound::SET_ENTITY_DATA, &mob);
    assert!(contains(looks.last().unwrap(), &[18, 0, 2]), "only tame");

    let [x, y, z] = now(&site, &mob).motion.spot.exact();
    let own = site.health().0;
    // How high it falls from, what it feels, and what its rider feels.
    for (height, harm, own_harm) in [(0.8, 0.0, 0.0), (7.5, 0.0, 0.0), (10.0, 2.0, 7.0)] {
        adjust(&site, &mob, |mob| mob.health = 20.0);
        with(&site, |p| p.body.food = 17);
        site.client.wait(25);
        lead(&mut site.client, [x, y + height, z], 0.0, false);
        let steps = 10;
        for step in 1..=steps {
            let part = f64::from(steps - step) / f64::from(steps);
            lead(
                &mut site.client,
                [x, y + height * part, z],
                0.0,
                step == steps,
            );
            site.client.wait(1);
        }
        assert_eq!(now(&site, &mob).health, 20.0 - harm, "{height}");
        assert_eq!(site.health().0, own - own_harm, "{height}");
    }
}

#[test]
fn dead_horses_leave_what_they_wore() {
    let mut site = yard();
    let mob = saddled(&mut site, 1, 1);
    adjust(&site, &mob, |mob| {
        mob.build.armour = 3;
        mob.health = 1.0;
    });
    interact(&mut site.client, &mob);
    assert!(rides(&site, &mob));
    adjust(&site, &mob, |mob| mob.health = 0.5);
    let [x, y, z] = now(&site, &mob).motion.spot.exact();
    lead(&mut site.client, [x, y + 20.0, z], 0.0, false);
    lead(&mut site.client, [x, y, z], 0.0, true);
    site.client.wait(1);
    assert!(!rides(&site, &mob));
    let items = items(&site);
    assert!(items.contains(&SADDLE) && items.contains(&GOLDEN_HORSE_ARMOR));
}

#[test]
fn arrows_of_riders_miss_their_own_horse() {
    const LET_GO: i32 = 6;
    let mut site = yard();
    let mob = saddled(&mut site, 1, 1);
    interact(&mut site.client, &mob);
    assert!(rides(&site, &mob));
    let shoot = |site: &mut Site| {
        site.give(HAND, BOW, 1);
        site.give(HAND + 1, ARROW, 1);
        adjust(site, &mob, |mob| mob.health = 20.0);
        site.client.use_item(0.0, 75.0);
        site.client.wait(25);
        site.client.act(LET_GO, (0, 0, 0));
        assert_eq!(site.count(ARROW), 0, "it was shot");
        site.client.wait(20);
        now(site, &mob).health
    };
    assert_eq!(shoot(&mut site), 20.0);
    // From the same place, but beside it.
    with(&site, |p| p.seat = None);
    assert!(shoot(&mut site) < 20.0);
}

#[test]
fn riders_get_off_under_water() {
    let mut site = yard();
    let mob = saddled(&mut site, 1, 1);
    interact(&mut site.client, &mob);
    site.client.wait(5);
    assert!(rides(&site, &mob));
    for dx in -1..=3 {
        for dz in -1..=3 {
            for dy in 1..=5 {
                put(&site.game, site.beside(dx, dy, dz), block::WATER);
            }
        }
    }
    site.client.wait(1);
    assert!(!rides(&site, &mob));
}

#[test]
fn only_one_can_ride() {
    let mut site = yard();
    let mob = saddled(&mut site, 1, 1);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(2, 0, 2)), 0.0, 0.0);
    interact(&mut site.client, &mob);
    interact(&mut other, &mob);
    let game = site.game.borrow();
    let seats = game.players.iter().flatten().filter(|p| p.seat.is_some());
    assert_eq!(seats.count(), 1);
}

#[test]
fn golden_food_brings_foals() {
    let mut site = yard();
    let parents = [(1, 1), (3, 1)].map(|(dx, dz)| {
        let mob = tame(&mut site, dx, dz);
        adjust(&site, &mob, |mob| {
            (mob.coat.colour, mob.bond.variant) = (2, 3);
            (mob.build.speed, mob.build.jump) = (20, 10);
        })
    });
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    site.give(HAND, GOLDEN_CARROT, 4);
    let mut packets = Vec::new();
    for mob in &parents {
        interact(&mut site.client, mob);
        packets.extend(site.client.read());
        assert!(events(&packets, mob).contains(&18));
        interact(&mut site.client, mob);
    }
    assert_eq!(site.slot(HAND).count, 2, "once is enough");
    site.give(HAND, GOLDEN_CARROT, 0);
    for _ in 0..300 {
        site.client.wait(1);
        if all(&site).len() > 2 {
            break;
        }
    }
    let foal = all(&site).into_iter().find(Mob::is_young).expect("a foal");
    assert_eq!((foal.species, foal.bond.owner), (Species::Horse, 0));
    assert!(foal.build.speed.abs_diff(20) <= 5 && foal.build.jump.abs_diff(10) <= 3);
    // Nobody can ride it, but it grows up faster with food.
    site.client.stand(foal.motion.spot.exact(), 0.0, 0.0);
    interact(&mut site.client, &foal);
    assert!(!rides(&site, &foal));
    site.give(HAND, HAY_BLOCK, 1);
    interact(&mut site.client, &foal);
    assert!(now(&site, &foal).age >= foal.age + 180 * 20);
    assert!(site.slot(HAND).is_empty());
}

#[test]
fn wild_horses_have_no_foals() {
    let mut site = yard();
    let mob = horse(&mut site, 1, 1);
    site.give(HAND, GOLDEN_CARROT, 1);
    interact(&mut site.client, &mob);
    assert!(!events(&site.client.read(), &mob).contains(&18));
    assert!(site.slot(HAND).is_empty(), "but it gets calmer");
}

#[test]
fn horses_are_remembered() {
    let flash = Ram::new();
    let mut site = yard_on(&flash);
    let mob = saddled(&mut site, 1, 1);
    let old = adjust(&site, &mob, |mob| {
        mob.build = Build {
            speed: 27,
            jump: 11,
            health: 14,
            has_saddle: true,
            armour: 6,
        };
        (mob.coat.colour, mob.bond.variant, mob.health) = (6, 4, 28.0);
    });
    site.game.borrow_mut().store_all();
    let site = yard_on(&flash);
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let mut site = site;
    site.client.wait(200);
    let all = all(&site);
    assert_eq!(all.len(), 1);
    let new = &all[0];
    assert_eq!(new.build, old.build);
    assert_eq!((new.coat.colour, new.bond), (6, old.bond));
    assert_eq!(new.health, 28.0);
    assert!(!new.is_young(), "{}", new.age);
}

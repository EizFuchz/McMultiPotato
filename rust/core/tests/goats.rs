//! Goats: how they jump, ram others and lose their horns, and what the horns do.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::{At, Site, above, put},
};
use mc_core::{
    bytes::{Put, Reader},
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    goats::{self, Deed, looks},
    herds::Species,
    inventory::Stack,
    mobs::{MAX_ANIMALS, Mob},
    monsters::MAX_MONSTERS,
    walking::Spot,
};

const UP: i32 = 1;

/// A big platform where nothing comes by itself.
fn yard() -> Site {
    let site = Site::new();
    for dx in -28..=28 {
        for dz in -28..=28 {
            put(&site.game, site.beside(dx, 0, dz), block::STONE);
        }
    }
    site
}

fn all(game: &SharedGame) -> Vec<Mob> {
    let game = game.borrow();
    let all = game.mobs.list().iter().flatten();
    all.filter(|mob| mob.motion.spot.cell.y > 150)
        .copied()
        .collect()
}

fn now(site: &Site, mob: &Mob) -> Option<Mob> {
    let all = all(&site.game);
    all.into_iter().find(|other| other.id == mob.id)
}

fn adjust(site: &Site, mob: &Mob, act: impl FnOnce(&mut Mob)) {
    let mut game = site.game.borrow_mut();
    let mob = game.mobs.all_mut().find(|m| m.id == mob.id).unwrap();
    act(mob);
}

/// Lets something grown up come out of a spawn egg on a block. The player stays in creative mode.
fn hatch(site: &mut Site, species: Species, at: At) -> Mob {
    let limit = |site: &Site, animals, monsters| {
        let mut game = site.game.borrow_mut();
        (game.mobs.limit, game.mobs.monster_limit) = (animals, monsters);
    };
    limit(site, MAX_ANIMALS, MAX_MONSTERS);
    let before: Vec<u16> = all(&site.game).iter().map(|mob| mob.id).collect();
    let own = site.game.borrow().players[0].as_ref().unwrap().at;
    site.client.command("gamemode creative");
    site.client.stand(above((at.0, at.1, at.2 + 2)), 0.0, 0.0);
    site.client.hold(species.egg().into());
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.stand(own, 0.0, 0.0);
    limit(site, 0, 0);
    let now = all(&site.game);
    let new = now.iter().find(|m| !before.contains(&m.id)).unwrap();
    assert_eq!(new.species, species);
    adjust(site, new, |mob| mob.age = 0);
    *new
}

fn sounds(packets: &[Packet], sound: i32) -> usize {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    let sounds = sounds.filter(|p| Reader(&p.1).varint() == Some(sound + 1));
    sounds.count()
}

/// How far something is from a place.
fn away(site: &Site, mob: &Mob, from: At) -> f32 {
    let mob = now(site, mob).unwrap();
    mob.motion.spot.square_to(&Spot::new(above(from))).sqrt()
}

/// A goat with both horns that is in no hurry.
fn goat(site: &mut Site, at: At) -> Mob {
    let goat = hatch(site, Species::Goat, at);
    adjust(site, &goat, |goat| {
        (goat.coat.colour, goat.pause, goat.swell) = (0, 5000, 100);
    });
    now(site, &goat).unwrap()
}

fn events(packets: &[Packet], id: u16) -> Vec<u8> {
    let events = packets.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
    let own = events.filter(|p| p.1[..4] == i32::from(id).to_be_bytes());
    own.map(|p| p.1[4]).collect()
}

/// How high it is above the floor.
fn height(site: &Site, mob: &Mob) -> f32 {
    let spot = mob.motion.spot;
    (spot.cell.y - site.floor.1 - 1) as f32 + spot.part[1]
}

#[test]
fn goats_jump_to_places_that_they_cant_walk_to() {
    let mut site = yard();
    // Everything around is a ledge, three blocks high.
    for dx in -9i32..=9 {
        for dz in -9i32..=9 {
            if dx.abs().max(dz.abs()) > 2 {
                for dy in 1..=3 {
                    put(&site.game, site.beside(dx, dy, dz), block::STONE);
                }
            }
        }
    }
    site.client.stand(above(site.beside(12, 0, 12)), 0.0, 0.0);
    let (mut highest, mut flights) = (0.0f32, 0);
    for _ in 0..6 {
        let at = site.beside(0, 0, 0);
        let goat = goat(&mut site, at);
        adjust(&site, &goat, |mob| mob.swell = 0);
        let (mut aimed, mut flew) = (0, 0);
        let mut packets = Vec::new();
        for _ in 0..600 {
            packets.extend(site.client.wait(1));
            let mob = now(&site, &goat).unwrap();
            highest = highest.max(height(&site, &mob));
            aimed += u32::from(mob.plan.deed == Deed::Aims);
            flew += u32::from(mob.plan.deed == Deed::Flies);
            if flew > 0 && mob.plan.deed == Deed::Nothing {
                break;
            }
            if mob.plan.deed == Deed::Nothing {
                // It only found places where it can walk to.
                adjust(&site, &goat, |mob| mob.swell = 0);
            }
        }
        assert!(aimed >= 39 && (10..60).contains(&flew), "{aimed} {flew}");
        let mob = now(&site, &goat).unwrap();
        println!("{flew} ticks in the air, now {} high", height(&site, &mob));
        assert!((60..=120).contains(&mob.swell));
        assert_eq!(sounds(&packets, SOUND_GOAT_LONG_JUMP), 1);
        assert_eq!(sounds(&packets, SOUND_GOAT_STEP), 1);
        flights += u32::from(height(&site, &mob) == 3.0);
        assert_eq!(mob.health, 10.0);
        adjust(&site, &goat, |mob| mob.dying = 1);
        site.client.wait(25);
    }
    println!("{flights} landed on the ledge, up to {highest}");
    assert!(flights >= 5 && highest > 4.0);
}

/// Lets a goat run at the player, until it begins with that.
fn provoke(site: &mut Site, goat: &Mob) -> Vec<Packet> {
    adjust(site, goat, |mob| mob.pause = 0);
    let mut packets = Vec::new();
    for _ in 0..200 {
        packets.extend(site.client.wait(1));
        if now(site, goat).unwrap().plan.deed == Deed::Runs {
            assert_eq!(events(&packets, goat.id).last(), Some(&58));
            assert_eq!(sounds(&packets, SOUND_GOAT_PREPARE_RAM), 1);
            return packets;
        }
    }
    panic!("it doesn't run: {:?}", now(site, goat).unwrap().plan);
}

#[test]
fn goats_ram_who_stands_still() {
    let mut site = yard();
    let at = site.beside(6, 0, 3);
    let goat = goat(&mut site, at);
    site.client.command("gamemode survival");
    site.client.wait(80); // nobody can be hurt right after joining
    provoke(&mut site, &goat);
    let before = site.health().0;
    let packets = site.client.wait(20);
    // A bit of it has grown back already.
    assert!((2.0..3.0).contains(&(before.ceil() - site.health().0.floor())));
    assert_eq!(sounds(&packets, SOUND_GOAT_RAM_IMPACT), 1);
    assert_eq!(events(&packets, goat.id), [59]);
    let id = site.game.borrow().players[0].as_ref().unwrap().id;
    let pushes = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_MOTION)
        .filter(|p| Reader(&p.1).varint() == Some(id));
    assert_eq!(pushes.count(), 1);
    let pause = now(&site, &goat).unwrap().pause;
    assert!((580..=6000).contains(&pause), "{pause}");

    // Sheep fly far, and young goats are not that strong.
    site.client.command("gamemode creative");
    let far = |site: &mut Site, is_young: bool| {
        let at = site.beside(-10, 0, 0);
        let sheep = hatch(site, Species::Sheep, at);
        adjust(site, &goat, |mob| {
            mob.motion.spot = Spot::new(above((at.0 + 5, at.1, at.2 + 1)));
            mob.age = if is_young { -2000 } else { 0 };
            mob.pause = 0;
        });
        let mut last = at;
        for _ in 0..1200 {
            site.client.wait(1);
            let mob = now(site, &sheep).unwrap();
            if mob.health < 8.0 {
                assert_eq!(mob.health, if is_young { 7.0 } else { 6.0 });
                site.client.wait(15);
                let way = away(site, &sheep, last);
                adjust(site, &sheep, |mob| mob.dying = 1);
                site.client.wait(25);
                return way;
            }
            let cell = mob.motion.spot.cell;
            last = (cell.x, cell.y - 1, cell.z);
            if now(site, &goat).unwrap().plan.deed == Deed::Nothing {
                adjust(site, &goat, |mob| mob.pause = 0);
            }
        }
        panic!("it never hits the sheep");
    };
    let ways = [far(&mut site, false), far(&mut site, true)];
    println!("a sheep flies {ways:?} blocks");
    assert!(ways[0] > 5.0 && ways[0] > 1.5 * ways[1]);

    // Without mob_griefing, only players have to be careful.
    site.client.command("gamerule mob_griefing false");
    let at = site.beside(0, 0, 5);
    hatch(&mut site, Species::Sheep, at);
    adjust(&site, &goat, |mob| mob.pause = 0);
    site.client.wait(3);
    assert!(now(&site, &goat).unwrap().pause > 590);
}

#[test]
fn horns_break_at_hard_blocks() {
    let mut site = yard();
    for d in [-1, 1] {
        for dy in 1..=2 {
            put(&site.game, site.beside(d, dy, 0), block::OAK_LOG);
            put(&site.game, site.beside(0, dy, d), block::GLASS);
        }
    }
    put(&site.game, site.beside(1, 1, 0), block::AIR);
    put(&site.game, site.beside(1, 2, 0), block::AIR);
    let at = site.beside(6, 0, 2);
    let goat = goat(&mut site, at);
    let mut horns = Vec::new();
    for round in 0..3 {
        site.client.command("gamemode survival");
        site.client.stand(above(site.floor), 0.0, 0.0);
        site.client.wait(80);
        provoke(&mut site, &goat);
        site.client.command("gamemode creative");
        site.client.stand(above(site.beside(0, 2, 9)), 0.0, 0.0);
        let packets = site.client.wait(20);
        assert_eq!(sounds(&packets, SOUND_GOAT_RAM_IMPACT), 1);
        let breaks = sounds(&packets, SOUND_GOAT_HORN_BREAK);
        assert_eq!(breaks, usize::from(round < 2));
        horns.push(now(&site, &goat).unwrap().coat.colour);
        // It gets out of the way of the next round.
        adjust(&site, &goat, |mob| {
            mob.motion.spot = Spot::new(above(at));
        });
    }
    let both = looks::NO_LEFT_HORN | looks::NO_RIGHT_HORN;
    assert!(horns[0] != 0 && horns[0] != both);
    assert_eq!(horns[1..], [both; 2]);
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let all: Vec<Stack> = items.map(|loose| loose.stack).collect();
    drop(game);
    // The player has picked up the first one before the next round.
    let own = (0..46).map(|slot| site.slot(slot));
    let own: Vec<Stack> = own.filter(|stack| stack.item == GOAT_HORN).collect();
    let all = [own, all].concat();
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0] == all[1] && all[0].item == GOAT_HORN && all[0].count == 1);
}

#[test]
fn goats_give_milk_and_have_young_ones() {
    let mut site = yard();
    let places = [site.beside(1, 0, 0), site.beside(2, 0, 0)];
    let parents = places.map(|at| goat(&mut site, at));
    for parent in &parents {
        adjust(&site, parent, |mob| {
            mob.coat.colour = looks::SCREAMS | looks::NO_LEFT_HORN
        });
    }
    site.client.stand(above(site.beside(1, 0, 2)), 0.0, 0.0);
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let touch = |site: &mut Site, id: u16| {
        site.client.write(serverbound::INTERACT, |p| {
            p.varint(id.into());
            p.varint(0); // main hand
            p.u8(0); // the middle
            p.bool(false);
        });
    };
    site.client.command("gamemode survival");
    site.give(36, BUCKET, 1);
    touch(&mut site, parents[0].id);
    let packets = site.client.wait(2);
    assert_eq!(site.slot(36).item, MILK_BUCKET);
    const SCREAMING_MILK: i32 = SOUND_GOAT_MILK + 9;
    assert_eq!(sounds(&packets, SCREAMING_MILK), 1);

    site.client.command("gamemode creative");
    site.client.hold(WHEAT.into());
    for parent in &parents {
        touch(&mut site, parent.id);
    }
    site.client.hold(0);
    site.client.wait(120);
    let young = all(&site.game).into_iter().find(Mob::is_young).unwrap();
    assert_eq!((young.size().half, young.size().height), (0.225, 0.65));
    assert_eq!(young.coat.colour, looks::SCREAMS);
}

#[test]
fn goats_live_on_mountains() {
    use mc_core::herds;
    let game = start_with_animals(&Ram::new());
    let game = game.borrow();
    let (mut groups, mut rabbits, mut all) = (0, 0, 0);
    let (mut screaming, mut hurt) = (0, 0);
    for x in -200..200 {
        for z in -200..200 {
            let herd = herds::herd(&game.world.terrain, (x, z));
            let goats: Vec<_> = herd.iter().flatten().collect();
            let goats = goats.iter().filter(|a| a.species == Species::Goat);
            groups += usize::from(goats.clone().count() > 0);
            let middle = game.world.terrain.column(x * 16 + 8, z * 16 + 8).kind;
            rabbits += usize::from(
                middle == mc_core::terrain::Kind::Peaks
                    && herd.iter().flatten().any(|a| a.species == Species::Rabbit),
            );
            for goat in goats {
                all += 1;
                screaming += usize::from(goat.coat.colour & looks::SCREAMS != 0);
                let lost = goat.coat.colour & !looks::SCREAMS;
                assert!(lost == 0 || goat.age == 0);
                hurt += usize::from(lost != 0);
            }
        }
    }
    println!("{groups} groups, {all} goats, {screaming} scream, {hurt} with one horn");
    println!("{rabbits} groups of rabbits on mountains");
    assert!(groups > 10 && all > groups * 3 / 2 && all < groups * 5 / 2);
    assert!(screaming < all / 10 && hurt < all / 3);
}

#[test]
fn horns_are_heard_far_away() {
    let mut site = Site::new();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.read();
    const SING: u16 = 7;
    let mut horn = Stack::one(GOAT_HORN);
    horn.damage = SING;
    let own = |game: &SharedGame| game.borrow().players[0].as_ref().unwrap().inventory.get(36);
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .inventory
        .put(36, horn);
    site.client.use_item(0.0, 0.0);
    let packets = site.client.wait(1);
    assert_eq!(sounds(&packets, SOUND_GOAT_HORN_SOUND_0 + 1), 0);
    let waits = |packets: &[Packet]| {
        let all = packets.iter().filter(|p| p.0 == clientbound::COOLDOWN);
        all.count()
    };
    assert_eq!(waits(&packets), 1);
    assert_eq!(sounds(&other.read(), SOUND_GOAT_HORN_SOUND_0 + 1), 1);

    // It can't be used again so soon.
    site.client.wait(100);
    site.client.use_item(0.0, 0.0);
    site.client.wait(1);
    assert_eq!(sounds(&other.read(), SOUND_GOAT_HORN_SOUND_0 + 1), 0);
    site.client.wait(40);
    site.client.use_item(0.0, 0.0);
    site.client.wait(1);
    assert_eq!(sounds(&other.read(), SOUND_GOAT_HORN_SOUND_0 + 1), 1);

    // Clients in creative mode tell which one they want.
    site.client.command("gamemode creative");
    site.client.write(serverbound::SET_CREATIVE_MODE_SLOT, |p| {
        p.i16(36);
        p.varint(1);
        p.varint(GOAT_HORN.into());
        p.varint(1);
        p.varint(0);
        p.varint(COMPONENT_INSTRUMENT);
        p.varint(1);
        p.varint(goats::KINDS.into());
    });
    site.client.wait(1);
    assert_eq!(own(&site.game).damage, goats::KINDS);
}

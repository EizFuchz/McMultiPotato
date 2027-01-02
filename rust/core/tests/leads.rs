//! Name tags, leads, and the knots on fences.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::{At, Site, above, look, put},
};
use mc_core::{
    blocks::Pos,
    bytes::{Put, Reader},
    extras::Extra,
    generated::ids::{
        block::{self, AIR, OAK_FENCE, STONE},
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    inventory::Stack,
    leads::End,
    mobs::{MAX_ANIMALS, Mob},
    monsters::MAX_MONSTERS,
    ornaments::Kind,
    pets::mark,
};

const UP: i32 = 1;
const HAND: usize = 36;

/// A big platform where nothing comes by itself.
fn yard(flash: &Ram) -> Site {
    let site = Site::on(flash);
    for dx in -20..=20 {
        for dz in -20..=20 {
            put(&site.game, site.beside(dx, 0, dz), STONE);
        }
    }
    site
}

fn all(site: &Site) -> Vec<Mob> {
    let game = site.game.borrow();
    let all = game.mobs.list().iter().flatten();
    all.filter(|mob| mob.motion.spot.cell.y > 150)
        .copied()
        .collect()
}

fn now(site: &Site, mob: &Mob) -> Mob {
    *all(site).iter().find(|other| other.id == mob.id).unwrap()
}

fn adjust(site: &Site, mob: &Mob, act: impl FnOnce(&mut Mob)) {
    let mut game = site.game.borrow_mut();
    act(game.mobs.all_mut().find(|m| m.id == mob.id).unwrap());
}

/// Lets something come out of a spawn egg on a block.
fn hatch(site: &mut Site, species: Species, at: At) -> Mob {
    let limits = |site: &Site, animals, monsters| {
        let mut game = site.game.borrow_mut();
        (game.mobs.limit, game.mobs.monster_limit) = (animals, monsters);
    };
    limits(site, MAX_ANIMALS, MAX_MONSTERS);
    let before: Vec<u16> = all(site).iter().map(|mob| mob.id).collect();
    site.client.command("gamemode creative");
    site.client.hold(species.egg().into());
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.command("gamemode survival");
    limits(site, 0, 0);
    let new = all(site).into_iter().find(|mob| !before.contains(&mob.id));
    let new = new.unwrap();
    adjust(site, &new, |mob| mob.age = 0);
    now(site, &new)
}

/// Gives a player a name tag from an anvil.
fn give_tag(site: &Site, name: &str) {
    let mut game = site.game.borrow_mut();
    let mut extra = Extra::default();
    extra.set_name(name);
    let tag = Stack::new(NAME_TAG.into(), 2);
    let tag = game.world.edits.with_extra(tag, &extra).unwrap().unwrap();
    let player = game.players[0].as_mut().unwrap();
    player.inventory.put(HAND, tag);
}

fn interact(client: &mut TestClient, id: i32) {
    client.write(serverbound::INTERACT, |p| {
        p.varint(id);
        p.varint(0); // main hand
        p.u8(0); // the middle
        p.bool(false);
    });
}

/// The names that came for an animal.
fn names(packets: &[Packet], mob: &Mob) -> Vec<String> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let names = data.filter_map(|(_, contents)| {
        let mut p = Reader(contents);
        if p.varint() != Some(mob.id.into()) || p.take(4)? != [2, 6, 1, 8] {
            return None;
        }
        let len = usize::from(u16::from_be_bytes([p.u8()?, p.u8()?]));
        let name = p.take(len)?;
        assert_eq!(p.u8(), Some(0xFF));
        Some(String::from_utf8(name.to_vec()).unwrap())
    });
    names.collect()
}

/// What an animal is tied to, each time that the client was told.
fn links(packets: &[Packet], mob: &Mob) -> Vec<i32> {
    let links = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_LINK);
    let links = links.map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.i32().unwrap(), p.i32().unwrap())
    });
    links
        .filter(|(id, _)| *id == i32::from(mob.id))
        .map(|link| link.1)
        .collect()
}

fn sounds(packets: &[Packet]) -> Vec<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    let sounds = sounds.map(|p| Reader(&p.1).varint().unwrap() - 1);
    let of_leads = [
        SOUND_LEAD_TIED,
        SOUND_LEAD_UNTIED,
        SOUND_LEAD_BREAK,
        SOUND_SHEARS_SNIP,
    ];
    sounds.filter(|sound| of_leads.contains(sound)).collect()
}

/// How many leads lie on the ground.
fn leads_around(site: &Site) -> u32 {
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let leads = items.filter(|item| item.stack.item == LEAD);
    leads.map(|item| u32::from(item.stack.count)).sum()
}

/// The knots around, and the numbers of their entities.
fn knots(site: &Site) -> Vec<(At, i32)> {
    let game = site.game.borrow();
    let all = (0..).map_while(|place| (place < 64).then(|| (place, game.ornaments.get(place))));
    let knots = all.filter_map(|(place, one)| {
        let one = one.filter(|one| one.kind() == Some(Kind::Knot))?;
        let Pos { x, y, z } = one.cell();
        Some(((x, y, z), 65535 - place as i32))
    });
    knots.collect()
}

/// Lets the first player join again, and returns all that they are told.
fn come_back(game: &SharedGame) -> (TestClient, Vec<Packet>) {
    let mut client = TestClient::on(game, "Tester_1");
    let (_, mut packets) = client.join();
    packets.extend(client.wait(100));
    (client, packets)
}

fn away(site: &Site, mob: &Mob, at: [f64; 3]) -> f64 {
    let own = now(site, mob).motion.spot.exact();
    let (x, z) = (own[0] - at[0], own[2] - at[2]);
    (x * x + z * z).sqrt()
}

#[test]
fn name_tags_give_names() {
    let flash = Ram::new();
    let mut site = yard(&flash);
    let at = site.beside(1, 0, 2);
    let cow = hatch(&mut site, Species::Cow, at);
    // One without a name does nothing.
    site.give(HAND, NAME_TAG, 1);
    interact(&mut site.client, cow.id.into());
    site.client.wait(5);
    assert_eq!((site.slot(HAND).count, now(&site, &cow).tag.name), (1, 0));

    give_tag(&site, "Frau Müller");
    interact(&mut site.client, cow.id.into());
    let packets = site.client.wait(5);
    assert_eq!(names(&packets, &cow), ["Frau Müller"]);
    assert_eq!(site.slot(HAND).count, 1);

    // Monsters can have one too.
    let at = site.beside(-1, 0, 2);
    let creeper = hatch(&mut site, Species::Creeper, at);
    give_tag(&site, "Bob");
    site.client.command("gamemode creative");
    interact(&mut site.client, creeper.id.into());
    assert_eq!(names(&site.client.wait(5), &creeper), ["Bob"]);
    assert_eq!(site.slot(HAND).count, 2);

    // Its young ones don't inherit it.
    site.client.hold(COW_SPAWN_EGG.into());
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    interact(&mut site.client, cow.id.into());
    let calf = all(&site).into_iter().find(Mob::is_young).unwrap();
    assert_eq!(calf.tag.name, 0);
    drop(site);

    // Animals keep it after a restart.
    let game = start_with_animals(&flash);
    let (_client, packets) = come_back(&game);
    let game = game.borrow();
    let named = game.mobs.animals().find(|mob| mob.tag.name != 0).unwrap();
    assert_eq!(named.species, Species::Cow);
    assert_eq!(names(&packets, named), ["Frau Müller"]);
}

#[test]
fn animals_follow_whoever_leads_them() {
    let mut site = yard(&Ram::new());
    let at = site.beside(0, 0, 3);
    let cow = hatch(&mut site, Species::Cow, at);
    let own = site.game.borrow().players[0].as_ref().unwrap().id;
    site.give(HAND, LEAD, 2);
    interact(&mut site.client, cow.id.into());
    let packets = site.client.wait(5);
    assert_eq!(links(&packets, &cow), [own]);
    assert_eq!(sounds(&packets), [SOUND_LEAD_TIED]);
    assert_eq!(site.slot(HAND).count, 1);
    site.give(HAND, 0, 0);

    // It comes along, and doesn't walk away.
    for step in 1..=12 {
        let at = site.beside(-step, 0, 0);
        site.client.stand(above(at), 0.0, 0.0);
        site.client.wait(10);
    }
    let at = above(site.beside(-12, 0, 0));
    for _ in 0..10 {
        site.client.wait(40);
        let away = away(&site, &cow, at);
        assert!((0.5..3.6).contains(&away), "{away}");
    }

    // Another click takes the lead off.
    interact(&mut site.client, cow.id.into());
    let packets = site.client.wait(5);
    assert_eq!(links(&packets, &cow), [0]);
    assert_eq!(sounds(&packets), [SOUND_LEAD_UNTIED]);
    assert_eq!(leads_around(&site), 1);

    // It breaks if the player is too far away at once.
    site.give(HAND, LEAD, 1);
    interact(&mut site.client, cow.id.into());
    site.client.wait(2);
    assert_eq!(now(&site, &cow).held_by(), Some(End::Player(0)));
    let at = site.beside(5, 0, 0);
    site.client.stand(above(at), 0.0, 0.0);
    let packets = site.client.wait(5);
    assert_eq!(links(&packets, &cow), [0]);
    assert_eq!(sounds(&packets), [SOUND_LEAD_BREAK]);
    assert_eq!(leads_around(&site), 2);

    // Monsters can't be led.
    let at = site.beside(5, 0, 2);
    let creeper = hatch(&mut site, Species::Creeper, at);
    site.give(HAND, LEAD, 1);
    interact(&mut site.client, creeper.id.into());
    assert_eq!(site.slot(HAND).count, 1);
}

#[test]
fn leads_pull() {
    let mut site = yard(&Ram::new());
    let at = site.beside(0, 0, 3);
    let wolf = hatch(&mut site, Species::Wolf, at);
    let owner = {
        let game = site.game.borrow();
        mark(&game.players[0].as_ref().unwrap().name)
    };
    adjust(&site, &wolf, |wolf| {
        (wolf.bond.owner, wolf.bond.waits, wolf.health) = (owner, true, 40.0);
    });
    site.give(HAND, LEAD, 1);
    interact(&mut site.client, wolf.id.into());
    site.client.wait(5);
    assert!(now(&site, &wolf).is_tied_to(0));
    // It sits, and is dragged until the lead isn't tight any more.
    let at = site.beside(0, 0, -7);
    site.client.stand(above(at), 0.0, 0.0);
    assert!(away(&site, &wolf, above(at)) > 9.0);
    site.client.wait(100);
    let far = away(&site, &wolf, above(at));
    assert!((2.0..6.6).contains(&far), "{far}");
    assert!(now(&site, &wolf).bond.sits);

    // Standing pets on a lead don't appear next to their owner, as others do.
    adjust(&site, &wolf, |wolf| wolf.bond.waits = false);
    let at = site.beside(0, 0, 18);
    site.client.stand(above(at), 0.0, 0.0);
    site.client.wait(1);
    assert_eq!(leads_around(&site), 1);
    site.client.wait(40);
    assert!(away(&site, &wolf, above(at)) < 6.0);
}

trait IsTied {
    fn is_tied_to(&self, slot: usize) -> bool;
}

impl IsTied for Mob {
    fn is_tied_to(&self, slot: usize) -> bool {
        self.held_by() == Some(End::Player(slot))
    }
}

/// A fence with two cows tied to it.
fn tied_cows(flash: &Ram) -> (Site, At, [Mob; 2]) {
    let mut site = yard(flash);
    let post = site.beside(2, 1, 2);
    put(&site.game, post, OAK_FENCE);
    let cows = [0, 3].map(|dx| {
        let at = site.beside(dx, 0, 3);
        hatch(&mut site, Species::Cow, at)
    });
    site.give(HAND, LEAD, 2);
    for cow in &cows {
        interact(&mut site.client, cow.id.into());
    }
    assert!(site.slot(HAND).is_empty());
    site.client.click(post, 2, [0.5; 3]);
    let packets = site.client.wait(5);
    let knots = knots(&site);
    assert_eq!(knots.len(), 1);
    assert_eq!(knots[0].0, post);
    for cow in &cows {
        assert_eq!(links(&packets, cow).last(), Some(&knots[0].1));
    }
    let tied = [SOUND_LEAD_TIED; 3];
    assert!(tied.ends_with(&sounds(&packets)));
    (site, post, cows)
}

#[test]
fn fences_hold_leads() {
    let flash = Ram::new();
    let (mut site, post, cows) = tied_cows(&flash);
    let (x, y, z) = post;
    let end = Some(End::Knot(Pos { x, y, z }));
    site.client.wait(200);
    for cow in &cows {
        assert_eq!(now(&site, cow).held_by(), end);
        assert!(away(&site, cow, above(post)) < 3.5);
    }
    drop(site);

    // They are still tied after a restart.
    let game = start_with_animals(&flash);
    let (client, packets) = come_back(&game);
    let mut site = Site {
        game,
        client,
        floor: (x - 2, y - 1, z - 2),
    };
    let knot = knots(&site);
    assert_eq!((knot.len(), knot[0].0), (1, post));
    let cows = all(&site);
    assert_eq!(cows.len(), 2);
    for cow in &cows {
        assert_eq!(cow.held_by(), end);
        assert_eq!(links(&packets, cow).last(), Some(&knot[0].1));
    }

    // A click takes them all along, and another one ties them again.
    site.client.command("gamemode survival");
    let at = site.beside(1, 0, 1);
    site.client.stand(above(at), 0.0, 0.0);
    interact(&mut site.client, knot[0].1);
    site.client.wait(5);
    assert_eq!(knots(&site), []);
    assert!(cows.iter().all(|cow| now(&site, cow).is_tied_to(0)));
    site.client.click(post, 2, [0.5; 3]);
    site.client.wait(5);
    let knot = knots(&site)[0].1;
    assert!(cows.iter().all(|cow| now(&site, cow).held_by() == end));

    // Shears cut one of them off.
    site.give(HAND, SHEARS, 1);
    interact(&mut site.client, cows[0].id.into());
    let packets = site.client.wait(5);
    assert_eq!(sounds(&packets), [SOUND_SHEARS_SNIP]);
    assert_eq!((site.slot(HAND).damage, leads_around(&site)), (1, 1));
    assert_eq!(knots(&site)[0].1, knot);

    // A blow unties the rest.
    (site.client).write(serverbound::ATTACK, |p| p.varint(knot));
    let packets = site.client.wait(5);
    assert_eq!(sounds(&packets), [SOUND_LEAD_UNTIED]);
    assert_eq!((knots(&site).len(), leads_around(&site)), (0, 2));
    assert!(cows.iter().all(|cow| now(&site, cow).held_by().is_none()));
}

#[test]
fn leads_fall_when_nothing_holds_them() {
    // A fence that is gone.
    let (mut site, post, cows) = tied_cows(&Ram::new());
    site.client.command("gamemode creative");
    site.client.dig(post);
    site.client.wait(70);
    assert_eq!((look(&site.game, post), knots(&site).len()), (AIR, 0));
    assert_eq!(leads_around(&site), 2);

    // An animal that dies.
    put(&site.game, post, block::NETHER_BRICK_FENCE);
    site.client.hold(LEAD.into());
    interact(&mut site.client, cows[0].id.into());
    site.client.hold(0);
    site.client.click(post, 2, [0.5; 3]);
    site.client.wait(5);
    assert_eq!(knots(&site).len(), 1);
    adjust(&site, &cows[0], |cow| cow.health = 1.0);
    (site.client).write(serverbound::ATTACK, |p| p.varint(cows[0].id.into()));
    site.client.wait(5);
    assert_eq!((knots(&site).len(), leads_around(&site)), (0, 3));

    // A player who leaves.
    site.client.hold(LEAD.into());
    interact(&mut site.client, cows[1].id.into());
    site.client.wait(2);
    assert!(now(&site, &cows[1]).is_tied_to(0));
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.now = site.client.now;
    site.game.borrow_mut().players[0] = None;
    other.wait(2);
    assert!(now(&site, &cows[1]).held_by().is_none());
    assert_eq!(leads_around(&site), 4);
}

/// What a player reads in the chat.
fn chat(packets: &[Packet]) -> String {
    let all = packets.iter().filter(|p| p.0 == clientbound::SYSTEM_CHAT);
    all.map(|p| String::from_utf8_lossy(&p.1)).collect()
}

#[test]
fn names_are_in_stories_about_deaths() {
    let mut site = yard(&Ram::new());
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(-9, 0, 0)), 0.0, 0.0);
    other.command("time set midnight");

    // A wolf with a name tells its owner, and nobody else.
    let place = site.beside(2, 0, 0);
    for name in [None, Some("Rex")] {
        let wolf = hatch(&mut site, Species::Wolf, place);
        if let Some(name) = name {
            give_tag(&site, name);
            interact(&mut site.client, wolf.id.into());
        }
        let owner = mark(&site.game.borrow().players[0].as_ref().unwrap().name);
        adjust(&site, &wolf, |mob| {
            (mob.bond.owner, mob.health) = (owner, 0.5);
        });
        site.give(HAND, IRON_AXE, 1);
        site.client.read();
        other.read();
        site.client
            .write(serverbound::ATTACK, |p| p.varint(wolf.id.into()));
        let story = chat(&site.client.wait(5));
        assert!(story.contains("death.attack.player"), "{story}");
        assert!(story.contains(name.unwrap_or("entity.minecraft.wolf")));
        assert!(story.contains("Tester_1"));
        assert!(chat(&other.read()).is_empty());
    }

    // A zombie with a name kills its first player.
    let zombie = hatch(&mut site, Species::Zombie, place);
    give_tag(&site, "Größe 9");
    interact(&mut site.client, zombie.id.into());
    site.give(HAND, 0, 0);
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .body
        .health = 0.5;
    site.client.wait(1);
    site.client.read();
    let packets = site.client.wait(200);
    let story = chat(&packets);
    assert!(story.contains("death.attack.mob\t"), "{story}");
    assert!(story.contains("Größe 9"), "{story}");
    let screen = packets
        .iter()
        .find(|p| p.0 == clientbound::PLAYER_COMBAT_KILL);
    let screen = String::from_utf8_lossy(&screen.unwrap().1).into_owned();
    assert!(screen.contains("Größe 9"));
}

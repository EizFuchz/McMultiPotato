//! What monsters wear and hold. Most of them have nothing, or only their bow.

use crate::{
    difficulty::Difficulty,
    generated::ids::item::*,
    herds::Species,
    inventory::{Armour, Stack},
    items::Item,
    mining::Random,
};

/// The helmets, from the worst to the best. What belongs to them follows from the chestplate down.
const HELMETS: [u16; 6] = [
    LEATHER_HELMET,
    COPPER_HELMET,
    GOLDEN_HELMET,
    CHAINMAIL_HELMET,
    IRON_HELMET,
    DIAMOND_HELMET,
];
const _: () = assert!(LEATHER_BOOTS == LEATHER_HELMET + 3 && DIAMOND_BOOTS == DIAMOND_HELMET + 3);

/// What a monster has in its hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Nothing,
    Bow,
    Sword,
    Spear,
    Shovel,
    Trident,
    Rod,
}

impl Tool {
    pub fn item(self) -> u16 {
        match self {
            Self::Nothing => 0,
            Self::Bow => BOW,
            Self::Sword => IRON_SWORD,
            Self::Spear => IRON_SPEAR,
            Self::Shovel => IRON_SHOVEL,
            Self::Trident => TRIDENT,
            Self::Rod => FISHING_ROD,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gear {
    pub tool: Tool,
    /// What the armour is made of, from 0 for leather to 5 for diamond.
    pub kind: u8,
    /// The pieces of armour, one bit each from the helmet to the boots.
    pub worn: u8,
    /// Whether it can break doors when the world is hard.
    pub breaks_doors: bool,
    /// Whether it has a nautilus shell in its other hand, which it always drops.
    pub has_shell: bool,
}

impl Gear {
    const HELMET: u8 = 1;
    const PIECES: u8 = 4;

    /// Picks something for a monster that appears. `special` is how dangerous the world is, from 0
    /// to 1: without that, nobody wears armour.
    pub fn pick(
        species: Species,
        difficulty: Difficulty,
        special: f32,
        random: &mut Random,
    ) -> Self {
        let mut gear = Self::default();
        if !species.is_zombie() && !species.is_archer() {
            return gear;
        }
        if species == Species::Drowned {
            gear.tool = match random.below(160) {
                0..10 => Tool::Trident,
                10..16 => Tool::Rod,
                _ => Tool::Nothing,
            };
            gear.has_shell = random.below(100) < 3;
            return gear;
        }
        let is_hard = difficulty == Difficulty::Hard;
        let mut happens = |share: f32| random.below(1 << 16) < (share * 65536.0) as u32;
        if happens(0.15 * special) {
            let better = (0..3).filter(|_| happens(0.1087)).count();
            let last = if is_hard { 0.1 } else { 0.25 };
            let more = (1..Self::PIECES).take_while(|_| !happens(last)).count();
            gear.worn = (1 << (more + 1)) - 1;
            gear.kind = better as u8;
        }
        gear.breaks_doors = species.is_zombie() && happens(0.1 * special);
        let is_armed = species.is_zombie() && happens(if is_hard { 0.05 } else { 0.01 });
        if gear.worn != 0 {
            gear.kind += random.below(3) as u8;
        }
        gear.tool = match is_armed.then(|| random.below(6)) {
            None if species.is_archer() => Tool::Bow,
            None => Tool::Nothing,
            Some(0) => Tool::Sword,
            Some(1) => Tool::Spear,
            Some(_) => Tool::Shovel,
        };
        gear
    }

    /// The items in the order of the client: the hands, then the armour from the boots up.
    pub fn items(self) -> [u16; 6] {
        let piece = |i: u8| match self.worn & (1 << i) {
            0 => 0,
            _ => HELMETS[usize::from(self.kind)] + u16::from(i),
        };
        let shell = if self.has_shell { NAUTILUS_SHELL } else { 0 };
        let pieces = [piece(3), piece(2), piece(1), piece(0)];
        [
            self.tool.item(),
            shell,
            pieces[0],
            pieces[1],
            pieces[2],
            pieces[3],
        ]
    }

    /// How well it protects the monster.
    pub(crate) fn armour(self) -> Armour {
        Armour::of(self.items().into_iter().skip(2))
    }

    /// How much more its blows hurt.
    pub(crate) fn harm(self) -> f32 {
        f32::from(Item::of(self.tool.item()).damage) / 10.0
    }

    /// Lets the sun wear out the helmet, which was worn out this much before. Returns whether there
    /// was one.
    pub(crate) fn shades(&mut self, worn_out: &mut u16, random: &mut Random) -> bool {
        if self.worn & Self::HELMET == 0 {
            return false;
        }
        *worn_out += random.below(2) as u16;
        if *worn_out >= Item::of(HELMETS[usize::from(self.kind)]).durability {
            self.worn &= !Self::HELMET;
        }
        true
    }
}

/// What a monster drops of its things, which are worn out more or less.
pub(crate) fn used(item: u16, random: &mut Random) -> Stack {
    let mut stack = Stack::one(item);
    let most = u32::from(Item::of(item).durability);
    let better = random.below(most.saturating_sub(3).max(1));
    stack.damage = (most - random.below(1 + better)).min(most.max(1) - 1) as u16;
    stack
}

#[cfg(test)]
mod tests {
    use std::vec::Vec;

    use super::*;

    const MANY: usize = 40_000;

    fn pick(species: Species, difficulty: Difficulty, special: f32) -> Vec<Gear> {
        let mut random = Random::new(7);
        let pick = |_| Gear::pick(species, difficulty, special, &mut random);
        (0..MANY).map(pick).collect()
    }

    /// How many out of 1000 are like this.
    fn share(all: &[Gear], is_it: impl Fn(&Gear) -> bool) -> f32 {
        all.iter().filter(|gear| is_it(gear)).count() as f32 * 1000.0 / all.len() as f32
    }

    fn near(a: f32, b: f32, by: f32) {
        assert!((a - b).abs() < by, "{a} instead of {b}");
    }

    #[test]
    fn some_zombies_are_armed() {
        for (difficulty, armed) in [(Difficulty::Normal, 10.0), (Difficulty::Hard, 50.0)] {
            let all = pick(Species::Zombie, difficulty, 0.0);
            assert!(
                all.iter().all(|gear| gear.worn == 0),
                "not in a young world"
            );
            near(share(&all, |g| g.tool != Tool::Nothing), armed, 4.0);
            near(share(&all, |g| g.tool == Tool::Sword), armed / 6.0, 2.0);
            near(share(&all, |g| g.tool == Tool::Spear), armed / 6.0, 2.0);
        }
        let all = pick(Species::Stray, Difficulty::Hard, 0.0);
        assert!(all.iter().all(|gear| gear.tool == Tool::Bow));
        for species in [Species::Creeper, Species::Spider, Species::Cow] {
            let all = pick(species, Difficulty::Hard, 1.0);
            assert!(all.iter().all(|gear| *gear == Gear::default()));
        }
    }

    #[test]
    fn few_drowned_have_tridents() {
        for difficulty in [Difficulty::Easy, Difficulty::Hard] {
            let all = pick(Species::Drowned, difficulty, 1.0);
            near(share(&all, |g| g.tool == Tool::Trident), 62.5, 4.0);
            near(share(&all, |g| g.tool == Tool::Rod), 37.5, 4.0);
            near(share(&all, |g| g.has_shell), 30.0, 4.0);
            assert!(all.iter().all(|gear| gear.worn == 0 && !gear.breaks_doors));
        }
    }

    #[test]
    fn armour_depends_on_the_danger() {
        let shares = [
            (Difficulty::Normal, 0.25, 0.75),
            (Difficulty::Hard, 1.0, 0.9),
        ];
        for (difficulty, special, goes_on) in shares {
            let all = pick(Species::Skeleton, difficulty, special);
            near(share(&all, |g| g.worn != 0), 150.0 * special, 8.0);
            let armoured: Vec<Gear> = all.into_iter().filter(|g| g.worn != 0).collect();
            // A helmet comes first, and then one piece after the other.
            assert!(armoured.iter().all(|g| [1, 3, 7, 15].contains(&g.worn)));
            let full = 1000.0 * goes_on * goes_on * goes_on;
            near(share(&armoured, |g| g.worn == 15), full, 50.0);
            // Three times, it gets better with a chance of 10.87%.
            let worst = 1000.0 / 3.0 * 0.8913_f32.powi(3);
            near(share(&armoured, |g| g.kind == 0), worst, 45.0);
            let best = share(&armoured, |g| g.kind == 5);
            assert!(best < 3.0, "diamonds are rare: {best}");
        }
    }

    #[test]
    fn things_are_used() {
        let mut random = Random::new(7);
        for item in [BOW, IRON_SWORD, DIAMOND_BOOTS, LEATHER_HELMET] {
            let most = Item::of(item).durability;
            let all: Vec<u16> = (0..1000).map(|_| used(item, &mut random).damage).collect();
            assert!(all.iter().all(|damage| (4..=most).contains(damage)));
            let middle = all.iter().map(|&d| f32::from(d)).sum::<f32>() / 1000.0;
            near(middle / f32::from(most), 0.75, 0.05);
        }
    }

    #[test]
    fn items_are_in_the_order_of_the_client() {
        let gear = Gear {
            tool: Tool::Shovel,
            kind: 4,
            worn: 0b1011,
            ..Gear::default()
        };
        let expected = [IRON_SHOVEL, 0, IRON_BOOTS, 0, IRON_CHESTPLATE, IRON_HELMET];
        assert_eq!(gear.items(), expected);
        assert_eq!(gear.armour().points, 2 + 6 + 2);
        assert_eq!(gear.harm(), 3.5);
    }
}

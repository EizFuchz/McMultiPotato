//! Compares the stored changes with a simple model, also after power cuts at random moments.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use mc_core::{
    cache::{Cached, Memory},
    edits::{Edits, Failed, Flash, Index, PLACES, SECTOR_BYTES},
    effects::{Effect, Effects},
    experience::Experience,
    game::{Mode, Name},
    generated::ids::BLOCK_STATES,
    inventory::Inventory,
    places::{self, Condition, Place},
};

struct Random(u64);

impl Random {
    fn next(&mut self, below: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as u32) % below
    }
}

/// Flash memory in RAM that follows the rules of the real one.
struct Chip {
    words: Vec<u32>,
    erased: Vec<u32>,
    /// How often something was written or erased.
    steps: u32,
    reads: u32,
    /// Writing steps until the power fails, and random numbers for the damage that does.
    power: Option<u32>,
    random: Random,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Chip>>);

fn new_chip(sectors: usize, fill: u32) -> Shared {
    Shared(Rc::new(RefCell::new(Chip {
        words: vec![fill; sectors * SECTOR_BYTES as usize / 4],
        erased: vec![0; sectors],
        steps: 0,
        reads: 0,
        power: None,
        random: Random(7),
    })))
}

impl Chip {
    /// Whether the power fails during this step.
    fn fails(&mut self) -> bool {
        self.steps += 1;
        match &mut self.power {
            Some(0) => panic!("used after the power cut"),
            Some(steps) => {
                *steps -= 1;
                *steps == 0
            }
            None => false,
        }
    }

    fn noise(&mut self) -> u32 {
        // Mostly few or most bits, sometimes a mix.
        let noise = |r: &mut Random| r.next(1 << 16) << 16 | r.next(1 << 16);
        match self.random.next(4) {
            0 => 0,
            1 => u32::MAX,
            2 => noise(&mut self.random),
            _ => noise(&mut self.random) | noise(&mut self.random),
        }
    }
}

impl Flash for Shared {
    fn read(&mut self, offset: u32, words: &mut [u32]) -> Result<(), Failed> {
        let start = offset as usize / 4;
        let mut chip = self.0.borrow_mut();
        chip.reads += 1;
        words.copy_from_slice(&chip.words[start..start + words.len()]);
        Ok(())
    }

    fn write(&mut self, offset: u32, words: &[u32]) -> Result<(), Failed> {
        assert_eq!(offset % 4, 0);
        assert!(
            offset % 256 + words.len() as u32 * 4 <= 256,
            "crosses a page"
        );
        let mut chip = self.0.borrow_mut();
        let fails = chip.fails();
        for (i, &word) in words.iter().enumerate() {
            let at = offset as usize / 4 + i;
            let kept = if fails { chip.noise() } else { 0 };
            chip.words[at] &= word | kept;
        }
        if fails { Err(Failed::Broken) } else { Ok(()) }
    }

    fn erase_sector(&mut self, offset: u32) -> Result<(), Failed> {
        assert_eq!(offset % SECTOR_BYTES, 0);
        let mut chip = self.0.borrow_mut();
        let fails = chip.fails();
        chip.erased[(offset / SECTOR_BYTES) as usize] += 1;
        let start = offset as usize / 4;
        for at in start..start + SECTOR_BYTES as usize / 4 {
            let set = if fails { chip.noise() } else { u32::MAX };
            chip.words[at] |= set;
        }
        if fails { Err(Failed::Broken) } else { Ok(()) }
    }
}

type Model = BTreeMap<(i32, i32, i32), u16>;

fn check(edits: &mut Edits<impl Flash>, model: &Model) {
    let mut chunks: BTreeMap<(i32, i32), BTreeMap<u32, u16>> = BTreeMap::new();
    for (&(x, y, z), &state) in model {
        assert_eq!(edits.get(x, y, z), Ok(Some(state)), "at {x} {y} {z}");
        let position = mc_core::edits::position(x, y, z);
        chunks
            .entry((x >> 4, z >> 4))
            .or_default()
            .insert(position, state);
    }
    for (chunk, expected) in chunks {
        let mut found = BTreeMap::new();
        let add = |position, state| {
            found.entry(position).or_insert(state);
        };
        edits.for_each(chunk, add).unwrap();
        let wrong = |(p, s): &(u32, u16)| expected.get(p) != Some(s);
        let wrong: Vec<(u32, u16)> = found.clone().into_iter().filter(wrong).collect();
        assert_eq!(wrong, [], "in chunk {chunk:?}");
        assert_eq!(found.len(), expected.len(), "in chunk {chunk:?}");
    }
}

fn random_change(random: &mut Random, chunks: u32, blocks: u32) -> ((i32, i32, i32), u16) {
    let chunk = random.next(chunks) as i32 * 7919 - 20_000;
    let block = random.next(blocks) as i32;
    let x = chunk * 16 + block % 16;
    let y = [-64, 60, 319][random.next(3) as usize];
    let z = -chunk * 16 + block / 16 % 16;
    ((x, y, z), random.next(BLOCK_STATES) as u16)
}

#[test]
fn stores_changes_and_finds_them_again() {
    // Rubbish on a new chip must not get in the way.
    for fill in [u32::MAX, 0, 0x1234_5678] {
        let chip = new_chip(12, fill);
        let mut index = Index::new();
        let mut memory = Memory::new();
        let cached = Cached::new(chip.clone(), &mut memory);
        let mut edits = Edits::open(cached, 12, 1, &mut index).unwrap();
        assert_eq!(edits.get(1, 2, 3), Ok(None));
        let mut model = Model::new();
        let mut random = Random(fill.into());
        for i in 0..20_000 {
            if i % 10 == 0 {
                edits.tidy_up().unwrap();
            }
            let ((x, y, z), state) = random_change(&mut random, 8, 256);
            edits.set(x, y, z, state).unwrap();
            model.insert((x, y, z), state);
        }
        check(&mut edits, &model);

        let mut index = Index::new();
        let mut edits = Edits::open(chip.clone(), 12, 1, &mut index).unwrap();
        check(&mut edits, &model);

        // Another world must not see them.
        let mut index = Index::new();
        let mut edits = Edits::open(chip.clone(), 12, 2, &mut index).unwrap();
        assert_eq!(edits.usage().0, 0);
        let &(x, y, z) = model.keys().next().unwrap();
        assert_eq!(edits.get(x, y, z), Ok(None));

        let erased = &chip.0.borrow().erased;
        let (least, most) = (erased.iter().min().unwrap(), erased.iter().max().unwrap());
        println!("sectors erased {least} to {most} times");
        assert!(*most <= least * 2 + 4, "uneven wear: {erased:?}");
    }
}

#[test]
fn a_review_finds_the_newest_changes_and_their_neighbours() {
    const SECTORS: usize = 12;
    let chip = new_chip(SECTORS, u32::MAX);
    let mut index = Index::new();
    let mut edits = Edits::open(chip, SECTORS as u16, 1, &mut index).unwrap();
    let mut random = Random(3);
    for round in 0..8 {
        let mut model = BTreeMap::new();
        for _ in 0..400 {
            let chunk = (random.next(3) as i32, round);
            let position = random.next(4) * 256 + random.next(64);
            // Few states, so that outdated changes often have the same one.
            let state = random.next(3) as u16;
            edits.set_at(chunk, position, state).unwrap();
            model.insert((chunk, position), state);
        }

        let mut found = BTreeMap::new();
        for page in 0..SECTORS as u16 * 16 {
            let Some(chunk) = edits.owner(page).unwrap().filter(|c| c.1 == round) else {
                continue;
            };
            let stored = edits.page(page).unwrap();
            let review = edits.review(chunk, page, &stored).unwrap();
            for place in 0..PLACES {
                let Some((position, state)) = stored.change(place) else {
                    assert_eq!(review.newest >> place & 1, 0);
                    continue;
                };
                let near = |position: Option<u32>| model.get(&(chunk, position?)).copied();
                assert_eq!(review.above[place], near(Some(position + 256)));
                assert_eq!(review.below[place], near(position.checked_sub(256)));
                if review.newest >> place & 1 == 1 {
                    assert_eq!(found.insert((chunk, position), state), None);
                }
            }
        }
        assert_eq!(found, model);
    }
}

/// Looking at some heights finds the same as looking at everything, but reads less.
#[test]
fn some_heights_need_fewer_reads() {
    const SECTORS: usize = 64;
    const CHUNK: (i32, i32) = (3, -2);
    let chip = new_chip(SECTORS, u32::MAX);
    let mut index = Index::new();
    let mut edits = Edits::open(chip.clone(), SECTORS as u16, 1, &mut index).unwrap();
    let (mut model, mut random) = (BTreeMap::new(), Random(21));
    // A tower that grows from the bottom to the top of the world, with some changes elsewhere.
    for layer in 0..384 {
        for i in 0..30 {
            let is_elsewhere = i == 0 && layer % 4 == 0;
            let layer = if is_elsewhere {
                random.next(384)
            } else {
                layer
            };
            let position = layer * 256 + random.next(256);
            let state = random.next(BLOCK_STATES) as u16;
            edits.set_at(CHUNK, position, state).unwrap();
            model.insert(position, state);
        }
        edits.tidy_up().unwrap();
    }
    let (_, pages) = edits.usage();
    let mut index = Index::new();
    let again = Edits::open(chip.clone(), SECTORS as u16, 1, &mut index).unwrap();
    for mut edits in [edits, again] {
        let used = edits.usage().0;
        assert!(used > 150 && used < pages);
        let mut narrow = (0, 0);
        for _ in 0..500 {
            let low = random.next(500) as i32 - 130;
            let high = low + [0, 3, 12, 40][random.next(4) as usize];
            let is_there = |position: u32| (low..=high).contains(&((position >> 8) as i32 - 64));
            let before = edits.reads;
            let mut found = BTreeMap::new();
            let note = |position, state| {
                assert!(is_there(position));
                found.entry(position).or_insert(state);
            };
            edits.for_each_at(CHUNK, low..=high, note).unwrap();
            let reads = edits.reads - before;
            if high - low < 4 {
                (narrow.0, narrow.1) = (narrow.0 + reads, narrow.1 + used);
            }
            let expected = model.iter().filter(|(position, _)| is_there(**position));
            assert!(found.iter().eq(expected));
            if let Some((&wanted, &state)) = found.first_key_value() {
                let mut newest = None;
                let look = |position, state| {
                    if position == wanted {
                        newest.get_or_insert(state);
                    }
                    position == wanted
                };
                assert_eq!(edits.search(CHUNK, low..=high, look), Ok(true));
                assert_eq!(newest, Some(state));
            }
        }
        println!("{} of {} pages read for up to 4 layers", narrow.0, narrow.1);
        assert!(narrow.0 < narrow.1 / 3);
    }
}

#[test]
fn a_full_world_keeps_what_it_has() {
    let chip = new_chip(6, u32::MAX);
    let mut index = Index::new();
    let mut edits = Edits::open(chip.clone(), 6, 1, &mut index).unwrap();
    let (mut model, mut random) = (Model::new(), Random(3));
    let mut refused = 0;
    for i in 0..20_000 {
        if i % 10 == 0 {
            edits.tidy_up().unwrap();
        }
        let ((x, y, z), state) = random_change(&mut random, 40, 256);
        match edits.set(x, y, z, state) {
            Ok(()) => drop(model.insert((x, y, z), state)),
            Err(e) => {
                assert_eq!(e, Failed::Full);
                refused += 1;
            }
        }
    }
    println!("{} changes stored, {refused} refused", model.len());
    assert!(refused > 0);
    check(&mut edits, &model);
    let mut index = Index::new();
    let mut edits = Edits::open(chip, 6, 1, &mut index).unwrap();
    check(&mut edits, &model);
}

/// The same blocks change again and again, until several times the space has been written.
#[test]
fn space_of_outdated_changes_comes_back() {
    const SECTORS: usize = 64;
    let chip = new_chip(SECTORS, u32::MAX);
    let mut index = Index::new();
    let mut memory = Memory::new();
    let cached = Cached::new(chip.clone(), &mut memory);
    let mut edits = Edits::open(cached, SECTORS as u16, 1, &mut index).unwrap();
    let mut model = Model::new();
    let mut random = Random(5);
    let steps = || chip.0.borrow().steps;
    let (mut longest_set, mut longest_tidy) = (0, 0);
    for i in 0..300_000 {
        let at = [60, 24, 33].map(|size| random.next(size) as i32);
        let state = random.next(BLOCK_STATES) as u16;
        let before = steps();
        edits.set(at[0], at[1], at[2], state).unwrap();
        longest_set = longest_set.max(steps() - before);
        model.insert((at[0], at[1], at[2]), state);
        if i % 5 == 0 {
            let before = steps();
            edits.tidy_up().unwrap();
            longest_tidy = longest_tidy.max(steps() - before);
        }
    }
    let used = model.len() * 100 / (SECTORS * 16 * 58);
    println!("{used}% used, {longest_set} steps per change, {longest_tidy} for tidying");
    assert!(used >= 79);
    assert!(longest_set <= 4, "changes had to wait: {longest_set} steps");
    assert!(longest_tidy <= 64);
    check(&mut edits, &model);
}

#[test]
fn the_cache_never_shows_old_contents() {
    let mut chip = new_chip(4, u32::MAX);
    let mut memory = Memory::new();
    let mut cached = Cached::new(chip.clone(), &mut memory);
    let mut random = Random(13);
    for _ in 0..50_000 {
        let page = random.next(64) * 256;
        let word = random.next(64);
        match random.next(20) {
            0 => cached.erase_sector(page / 4096 * 4096).unwrap(),
            1..5 => cached
                .write(page + word * 4, &[random.next(1 << 16)])
                .unwrap(),
            _ => {
                let (mut found, mut expected) = ([0; 64], [0; 64]);
                cached.read(page, &mut found).unwrap();
                chip.read(page, &mut expected).unwrap();
                assert_eq!(found, expected);
            }
        }
    }
    assert!(chip.0.borrow().reads < 70_000, "it never helped");
}

/// Changing the same places again and again must not make lookups slower and slower.
#[test]
fn chunks_that_change_a_lot_stay_fast() {
    const SECTORS: usize = 368;
    // One place, a small building site, and a large one.
    for blocks in [1, 40, 256] {
        let chip = new_chip(SECTORS, u32::MAX);
        let mut index = Index::new();
        let mut edits = Edits::open(chip.clone(), SECTORS as u16, 1, &mut index).unwrap();
        let (mut model, mut random) = (Model::new(), Random(9));
        let mut most_reads = 0;
        for i in 0..100_000 {
            let ((x, y, z), state) = random_change(&mut random, 2, blocks);
            edits.set(x, y, z, state).unwrap();
            model.insert((x, y, z), state);
            if i % 50 == 0 {
                edits.tidy_up().unwrap();
                let before = chip.0.borrow().reads;
                edits.for_each((x >> 4, z >> 4), |_, _| {}).unwrap();
                most_reads = most_reads.max(chip.0.borrow().reads - before);
            }
        }
        let needed = (model.len() as u32 / 2).div_ceil(58);
        println!("{needed} pages needed, at most {most_reads} read");
        assert!(most_reads <= 2 * needed + 16);
        check(&mut edits, &model);
    }
}

#[test]
fn power_cuts_lose_nothing() {
    let chip = new_chip(10, u32::MAX);
    let (mut model, mut random) = (Model::new(), Random(11));
    let (mut cuts, mut lost) = (0, 0);
    while cuts < 3000 {
        let mut index = Index::new();
        let mut memory = Memory::new();
        let cached = Cached::new(chip.clone(), &mut memory);
        let mut edits = Edits::open(cached, 10, 1, &mut index).unwrap();
        check(&mut edits, &model);
        // Long and short times between power cuts, to hit every step.
        let longest = [5, 200, 1500][random.next(3) as usize];
        let steps = 1 + random.next(longest);
        chip.0.borrow_mut().power = Some(steps);
        loop {
            if random.next(8) == 0 && edits.tidy_up().is_err() {
                chip.0.borrow_mut().power = None;
                break;
            }
            let ((x, y, z), state) = random_change(&mut random, 8, 160);
            match edits.set(x, y, z, state) {
                Ok(()) => drop(model.insert((x, y, z), state)),
                Err(Failed::Full) => panic!("should not be full"),
                Err(Failed::Broken) => {
                    // The interrupted change may or may not have made it.
                    chip.0.borrow_mut().power = None;
                    let mut index = Index::new();
                    let mut edits = Edits::open(chip.clone(), 10, 1, &mut index).unwrap();
                    if edits.get(x, y, z) == Ok(Some(state)) {
                        model.insert((x, y, z), state);
                    } else {
                        lost += 1;
                    }
                    break;
                }
            }
        }
        cuts += 1;
    }
    println!("{cuts} power cuts, {lost} of the interrupted changes were lost");
}

const FRESH: Condition = Condition {
    seed: 0,
    mode: Mode::Survival,
    health: 20.0,
    food: 20,
    saturation: 5.0,
    home: None,
    experience: Experience {
        level: 0,
        progress: 0.0,
        total: 0,
    },
    effects: Effects(
        [Effect {
            kind: 0,
            level: 0,
            left: 0,
        }; 6],
    ),
    gold: 0.0,
    feats: 0,
};

/// A power cut while the place of a player is stored must not mix up two places.
#[test]
fn power_cuts_never_mix_places() {
    let chip = new_chip(10, u32::MAX);
    let mut random = Random(17);
    let names = ["Anna", "Bert", "a_long_name_1234"].map(|name| Name::new(name).unwrap());
    let mut known = [None; 3];
    let (mut new, mut lost) = (0, 0);
    for _ in 0..3_000 {
        let mut index = Index::new();
        let mut edits = Edits::open(chip.clone(), 10, 1, &mut index).unwrap();
        let mut coordinate = || (f64::from(random.next(1 << 30)) - 5e8) / 17.0;
        let place = Place {
            at: [coordinate(), coordinate().abs(), coordinate()],
            yaw: 0.0,
            pitch: -90.0,
            flying: random.next(2) == 0,
        };
        let who = random.next(3) as usize;
        chip.0.borrow_mut().power = Some(1 + random.next(45));
        let result = places::save(
            &mut edits,
            &names[who],
            &place,
            &Inventory::default(),
            &FRESH,
        );
        chip.0.borrow_mut().power = None;
        if result.is_ok() {
            let steps = chip.0.borrow().steps;
            places::save(
                &mut edits,
                &names[who],
                &place,
                &Inventory::default(),
                &FRESH,
            )
            .unwrap();
            assert_eq!(chip.0.borrow().steps, steps, "it was stored already");
            known[who] = Some(place);
        }
        let mut index = Index::new();
        let mut edits = Edits::open(chip.clone(), 10, 1, &mut index).unwrap();
        for (i, name) in names.iter().enumerate() {
            let found = places::load(&mut edits, name).0;
            if i == who && result.is_err() {
                assert!(found.is_none() || found == known[i] || found == Some(place));
                known[i] = found;
                new += u32::from(found == Some(place));
                lost += u32::from(found.is_none());
            } else {
                assert_eq!(found, known[i]);
            }
        }
    }
    println!("{new} new places made it despite the power cut, {lost} were lost");
}

/// After a power cut, every number is either the old or the new one. Forgetting all of them leaves
/// the old ones or nothing, but never something from long ago.
#[test]
fn power_cuts_leave_old_or_new_numbers() {
    const COUNT: usize = 81;
    let chip = new_chip(10, u32::MAX);
    let mut random = Random(23);
    let mut known = [[0u16; COUNT]; 6];
    let (mut old, mut new) = (0, 0);
    for _ in 0..4_000 {
        let mut index = Index::new();
        let mut edits = Edits::open(chip.clone(), 10, 1, &mut index).unwrap();
        let who = random.next(6) as usize;
        let chunk = |who: usize| (i32::MAX - 5, who as i32 - 3);
        chip.0.borrow_mut().power = Some(1 + random.next(25));
        // Sometimes a few, sometimes many. Changing one at a time should work too.
        let mut wanted = known[who];
        let forgets = random.next(4) == 0;
        let mut result = Ok(());
        if forgets {
            wanted = [0; COUNT];
            result = edits.forget(chunk(who));
        } else {
            let first = random.next(COUNT as u32) as usize;
            let count = random.next((COUNT - first) as u32 + 1) as usize;
            for number in &mut wanted[first..first + count] {
                *number = random.next(1600) as u16;
            }
            let numbers = &wanted[first..first + count];
            result = result.and(edits.store_numbers(chunk(who), first, numbers));
        }
        chip.0.borrow_mut().power = None;
        let mut index = Index::new();
        let mut edits = Edits::open(chip.clone(), 10, 1, &mut index).unwrap();
        for (i, known) in known.iter_mut().enumerate() {
            let mut found = [0; COUNT];
            edits.load_numbers(chunk(i), &mut found).unwrap();
            if i != who {
                assert_eq!(found, *known);
                continue;
            }
            for ((found, known), wanted) in found.iter().zip(*known).zip(wanted) {
                let fits = *found == wanted || result.is_err() && *found == known;
                assert!(fits, "{found} is neither {known} nor {wanted}");
                if known != wanted {
                    new += u32::from(*found == wanted);
                    old += u32::from(*found != wanted);
                }
            }
            *known = found;
        }
    }
    println!("{new} numbers were new, {old} were old");
    assert!(old > 1000 && new > 1000);
}

#[test]
fn many_numbers_need_few_writes() {
    let chip = new_chip(10, u32::MAX);
    let mut index = Index::new();
    let mut edits = Edits::open(chip.clone(), 10, 1, &mut index).unwrap();
    let numbers: Vec<u16> = (1..=81).collect();
    let steps = |chip: &Shared| chip.0.borrow().steps;
    edits.store_numbers((9, 9), 0, &numbers).unwrap();
    assert!(steps(&chip) <= 12, "{} steps", steps(&chip));
    let before = steps(&chip);
    edits.store_numbers((9, 9), 0, &numbers).unwrap();
    edits.store_numbers((9, 9), 80, &[81]).unwrap();
    assert_eq!(steps(&chip), before, "nothing is new");
    edits.store_numbers((9, 9), 40, &[7]).unwrap();
    assert_eq!(steps(&chip), before + 2);
    let mut found = [0; 81];
    edits.load_numbers((9, 9), &mut found).unwrap();
    assert_eq!((found[39], found[40], found[41]), (40, 7, 42));
}

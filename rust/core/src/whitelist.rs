//! Who can join, if the players don't want everyone to.
//!
//! The list is only needed when someone joins, so it stays in the flash chip. Names are all that
//! the server knows about players, and a client can claim any name. So this keeps out strangers who
//! come across the server, but nobody who knows a name from the list.

use crate::{
    edits::{Edits, Failed, Flash, MAX_NUMBERS, kept},
    game::{Game, Name},
};

/// How many names fit.
pub const MOST: usize = 16;
/// Each number holds two characters of a name.
const NUMBERS: usize = 8;
const ALL: usize = 1 + MOST * NUMBERS;
const _: () = assert!(ALL <= MAX_NUMBERS);
const CHARACTER_BITS: u32 = 7;

#[derive(Default)]
struct Whitelist {
    is_on: bool,
    names: [Option<Name>; MOST],
}

impl Whitelist {
    fn load<F: Flash>(edits: &mut Edits<F>) -> Result<Self, Failed> {
        let mut numbers = [0; ALL];
        edits.load_numbers(kept::WHITELIST, &mut numbers)?;
        let [is_on, rest @ ..] = &numbers;
        let mut list = Self {
            is_on: *is_on != 0,
            ..Self::default()
        };
        for (name, numbers) in list.names.iter_mut().zip(rest.as_chunks().0) {
            *name = name_of(numbers);
        }
        Ok(list)
    }

    fn store<F: Flash>(&self, edits: &mut Edits<F>) -> Result<(), Failed> {
        let mut numbers = [0; ALL];
        let [is_on, rest @ ..] = &mut numbers;
        *is_on = self.is_on.into();
        for (name, numbers) in self.names.iter().zip(rest.as_chunks_mut().0) {
            *numbers = name.as_ref().map_or([0; NUMBERS], numbers_of);
        }
        edits.store_numbers(kept::WHITELIST, 0, &numbers)
    }

    fn place(&self, name: &Name) -> Option<usize> {
        let is_it = |other: &Option<Name>| {
            (other.as_ref()).is_some_and(|other| other.as_str().eq_ignore_ascii_case(name.as_str()))
        };
        self.names.iter().position(is_it)
    }

    /// Returns whether the name is on the list now.
    fn add(&mut self, name: &Name) -> bool {
        let place = self.place(name);
        let Some(place) = place.or_else(|| self.names.iter().position(Option::is_none)) else {
            return false;
        };
        self.names[place] = Some(*name);
        true
    }

    /// Nobody could ever join again if an empty list counted.
    fn counts(&self) -> bool {
        self.is_on && self.names.iter().any(Option::is_some)
    }
}

fn numbers_of(name: &Name) -> [u16; NUMBERS] {
    let bytes = name.as_str().as_bytes();
    let character = |i: usize| bytes.get(i).map_or(0, |&byte| u16::from(byte));
    core::array::from_fn(|i| character(2 * i) | character(2 * i + 1) << CHARACTER_BITS)
}

fn name_of(numbers: &[u16; NUMBERS]) -> Option<Name> {
    let characters: [u8; 2 * NUMBERS] = core::array::from_fn(|i| {
        let number = numbers[i / 2] >> (i as u32 % 2 * CHARACTER_BITS);
        number as u8 & ((1 << CHARACTER_BITS) - 1)
    });
    let end = characters.iter().position(|&c| c == 0);
    Name::new(str::from_utf8(&characters[..end.unwrap_or(characters.len())]).ok()?)
}

impl<F: Flash> Game<'_, F> {
    /// Whether someone with this name can join.
    #[inline(never)]
    pub(crate) fn welcomes(&mut self, name: &Name) -> bool {
        // If the flash chip doesn't work, there are greater worries.
        Whitelist::load(&mut self.world.edits)
            .map_or(true, |list| !list.counts() || list.place(name).is_some())
    }

    /// Does what follows after `/whitelist`. Returns whether that makes sense.
    #[inline(never)]
    pub(crate) fn change_whitelist(&mut self, action: &str, name: &str) -> Result<bool, Failed> {
        let mut list = Whitelist::load(&mut self.world.edits)?;
        let name = Name::new(name);
        match (action, name) {
            ("on", None) => {
                list.is_on = true;
                // Without this, they could all lock themselves out. In the original, someone at
                // the server itself can still change the list then.
                for player in self.players.iter().flatten() {
                    list.add(&player.name);
                }
                self.say(&["Only players on the whitelist can join now"]);
            }
            ("off", None) => {
                list.is_on = false;
                self.say(&["Everyone can join now"]);
            }
            ("list", None) => {}
            ("add", Some(name)) => {
                let is_added = list.add(&name);
                let result = if is_added { "Added " } else { "No space for " };
                self.say(&[result, name.as_str()]);
            }
            ("remove", Some(name)) => {
                let Some(place) = list.place(&name) else {
                    self.say(&[name.as_str(), " is not on the whitelist"]);
                    return Ok(true);
                };
                list.names[place] = None;
                self.say(&["Removed ", name.as_str()]);
            }
            _ => return Ok(false),
        }
        list.store(&mut self.world.edits)?;
        self.tell_whitelist(&list);
        Ok(true)
    }

    fn tell_whitelist(&mut self, list: &Whitelist) {
        let mut parts = [""; 1 + 2 * MOST];
        parts[0] = match list.is_on {
            true => "Whitelist: ",
            false => "Whitelist, not in use: ",
        };
        let mut count = 1;
        for name in list.names.iter().flatten() {
            if count > 1 {
                parts[count] = ", ";
                count += 1;
            }
            parts[count] = name.as_str();
            count += 1;
        }
        if count == 1 {
            parts[0] = "The whitelist is empty, so everyone can join";
        }
        self.say(&parts[..count]);
    }
}

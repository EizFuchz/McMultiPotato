//! Turns what players write into Morse code, for a light on the board.

/// Letters that can wait. Longer messages are cut off.
const LETTERS: usize = 64;

/// A letter as Morse code: a 1, and then a 0 for each short sign and a 1 for each long one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letter(u8);

impl Letter {
    /// The end of a word.
    const SPACE: Self = Self(0b1);

    /// `None` if there is no Morse code for it.
    fn new(letter: char) -> Option<Self> {
        Some(Self(match letter.to_ascii_uppercase() {
            'A' => 0b1_01,
            'B' => 0b1_1000,
            'C' => 0b1_1010,
            'D' => 0b1_100,
            'E' => 0b1_0,
            'F' => 0b1_0010,
            'G' => 0b1_110,
            'H' => 0b1_0000,
            'I' => 0b1_00,
            'J' => 0b1_0111,
            'K' => 0b1_101,
            'L' => 0b1_0100,
            'M' => 0b1_11,
            'N' => 0b1_10,
            'O' => 0b1_111,
            'P' => 0b1_0110,
            'Q' => 0b1_1101,
            'R' => 0b1_010,
            'S' => 0b1_000,
            'T' => 0b1_1,
            'U' => 0b1_001,
            'V' => 0b1_0001,
            'W' => 0b1_011,
            'X' => 0b1_1001,
            'Y' => 0b1_1011,
            'Z' => 0b1_1100,
            '0' => 0b1_11111,
            '1' => 0b1_01111,
            '2' => 0b1_00111,
            '3' => 0b1_00011,
            '4' => 0b1_00001,
            '5' => 0b1_00000,
            '6' => 0b1_10000,
            '7' => 0b1_11000,
            '8' => 0b1_11100,
            '9' => 0b1_11110,
            '.' => 0b1_010101,
            ',' => 0b1_110011,
            '?' => 0b1_001100,
            '!' => 0b1_101011,
            '/' => 0b1_10010,
            ':' => 0b1_111000,
            '-' => 0b1_100001,
            '\'' => 0b1_011110,
            c if c.is_whitespace() => return Some(Self::SPACE),
            _ => return None,
        }))
    }

    /// Whether the light is on, and for how many times the length of a short sign. Ends with the
    /// pause before the next letter.
    pub fn steps(self) -> impl Iterator<Item = (bool, u32)> {
        let signs = self.0.ilog2();
        let steps = (0..signs).rev().flat_map(move |sign| {
            let is_long = self.0 >> sign & 1 == 1;
            [(true, if is_long { 3 } else { 1 }), (false, 1)]
        });
        // Together with the pauses before it, 3 after a letter and 7 after a word.
        steps.chain([(false, if self == Self::SPACE { 4 } else { 2 })])
    }
}

/// The letters that still have to be shown.
pub struct Morse {
    letters: [Letter; LETTERS],
    len: usize,
}

impl Morse {
    pub const fn new() -> Self {
        Self {
            letters: [Letter::SPACE; _],
            len: 0,
        }
    }

    /// Adds a message after those that are still waiting, as far as there is space.
    pub fn add(&mut self, message: &str) {
        // One place is left for the space at the end.
        for letter in message.chars().filter_map(Letter::new) {
            if self.len < LETTERS - 1 {
                self.push(letter);
            }
        }
        self.push(Letter::SPACE);
    }

    fn push(&mut self, letter: Letter) {
        let last = self.letters[..self.len].last();
        let is_needless = letter == Letter::SPACE && last.is_none_or(|&last| last == letter);
        if !is_needless && self.len < LETTERS {
            self.letters[self.len] = letter;
            self.len += 1;
        }
    }

    /// Takes out the next letter.
    pub fn next_letter(&mut self) -> Option<Letter> {
        let first = *self.letters[..self.len].first()?;
        self.letters.copy_within(1..self.len, 0);
        self.len -= 1;
        Some(first)
    }
}

impl Default for Morse {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    /// What the light shows, with one character for the length of a short sign.
    fn show(morse: &mut Morse) -> String {
        let mut shown = String::new();
        while let Some(letter) = morse.next_letter() {
            for (is_on, length) in letter.steps() {
                (0..length).for_each(|_| shown.push(if is_on { '#' } else { '.' }));
            }
        }
        shown
    }

    #[test]
    fn signs_and_pauses_have_the_right_lengths() {
        let mut morse = Morse::new();
        morse.add("Paris");
        // The usual word for measuring the speed. It has a length of 50.
        let expected = "#.###.###.#...#.###...#.###.#...#.#...#.#.#.......";
        assert_eq!(show(&mut morse), expected);
        assert_eq!(expected.len(), 50);
    }

    #[test]
    fn words_and_messages_are_apart() {
        let mut morse = Morse::new();
        morse.add("  e \u{1F954}  t ");
        morse.add("");
        morse.add("e");
        assert_eq!(show(&mut morse), "#.......###.......#.......");
    }

    #[test]
    fn long_messages_are_cut_off() {
        let mut morse = Morse::new();
        morse.add(&"e".repeat(256));
        morse.next_letter();
        morse.add("t"); // only the space at the end has left a place
        let letters: std::vec::Vec<_> = std::iter::from_fn(|| morse.next_letter()).collect();
        assert_eq!(letters.len(), LETTERS - 1);
        assert_eq!(letters.last(), Some(&Letter::SPACE));
        assert!(!letters.contains(&Letter::new('t').unwrap()));
    }
}

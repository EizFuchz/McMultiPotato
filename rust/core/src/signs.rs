//! What players write on signs.
//!
//! It is stored like the contents of chests: in a chunk of its own, far outside the world.

use crate::{
    blocks::{Block, Blocks, Direction, Pos, Property, Rule, is_sign},
    bytes::{Put, Writer, nbt},
    containers::contents,
    edits::{Edits, Failed, Flash, MAX_NUMBERS},
    game::{Game, MAX_PLAYERS, pack},
    generated::feats::HUSBANDRY_MAKE_A_SIGN_GLOW,
    generated::ids::{
        item::{BLACK_DYE, GLOW_INK_SAC, HONEYCOMB, INK_SAC, WHITE_DYE},
        packet::play::clientbound,
        registry::*,
    },
};

/// The names of the colours, in the order of the dyes.
const COLOURS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];
const BLACK: u8 = 15;
const LINES: usize = 4;

/// Each side takes half of the numbers. The first one says everything but the text.
const NUMBERS: usize = MAX_NUMBERS / 2;
/// How much of a number can be used.
const BITS: usize = 15;
/// The longest text of a side, with line breaks. The client only lets players write what fits.
const LONGEST: usize = (NUMBERS - 1) * BITS / 8;

#[derive(Clone, Copy)]
struct Side {
    colour: u8,
    glows: bool,
    /// Four lines with breaks between them. Zeros follow.
    text: [u8; LONGEST],
}

/// The front comes first.
pub struct Sign {
    sides: [Side; 2],
    waxed: bool,
}

impl Side {
    fn text(&self) -> &str {
        let end = self.text.iter().position(|&byte| byte == 0);
        str::from_utf8(&self.text[..end.unwrap_or(LONGEST)]).unwrap_or_default()
    }

    /// Leaves out what does not fit, and codes for colours.
    fn write<'t>(&mut self, lines: impl Iterator<Item = &'t str>) {
        const CODE: char = '§';
        self.text = [0; LONGEST];
        let mut len = 0;
        let mut add = |c: char| {
            let end = len + c.len_utf8();
            if end <= LONGEST {
                c.encode_utf8(&mut self.text[len..end]);
                len = end;
            }
        };
        for (i, line) in lines.enumerate() {
            if i > 0 {
                add('\n');
            }
            let mut chars = line.chars();
            while let Some(c) = chars.next() {
                match c {
                    CODE => drop(chars.next()),
                    c if c.is_control() => {}
                    c => add(c),
                }
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.text().bytes().all(|byte| byte == b'\n')
    }
}

impl Sign {
    pub fn load<F: Flash>(edits: &mut Edits<F>, at: Pos) -> Result<Self, Failed> {
        let mut numbers = [0; MAX_NUMBERS];
        edits.load_numbers(contents(at), &mut numbers)?;
        let mut waxed = false;
        let sides = [0, NUMBERS].map(|first| {
            let (head, packed) = (numbers[first], &numbers[first + 1..first + NUMBERS]);
            let mut text = [0; LONGEST];
            for (i, byte) in text.iter_mut().enumerate() {
                *byte = (0..8).fold(0, |byte, bit| {
                    let place = i * 8 + bit;
                    byte | ((packed[place / BITS] >> (place % BITS) & 1) as u8) << bit
                });
            }
            waxed |= head >> 5 & 1 != 0;
            // Stored that way, a new sign has no numbers at all.
            let colour = BLACK - (head & 15) as u8;
            let glows = head >> 4 & 1 != 0;
            Side {
                colour,
                glows,
                text,
            }
        });
        Ok(Self { sides, waxed })
    }

    fn store<F: Flash>(&self, edits: &mut Edits<F>, at: Pos) -> Result<(), Failed> {
        let mut numbers = [0; MAX_NUMBERS];
        for (side, numbers) in self.sides.iter().zip(numbers.as_chunks_mut::<NUMBERS>().0) {
            let (glows, waxed) = (u16::from(side.glows), u16::from(self.waxed));
            numbers[0] = u16::from(BLACK - side.colour) | glows << 4 | waxed << 5;
            for (i, byte) in side.text.iter().enumerate() {
                for bit in 0..8 {
                    let place = i * 8 + bit;
                    numbers[1 + place / BITS] |= u16::from(byte >> bit & 1) << (place % BITS);
                }
            }
        }
        edits.store_numbers(contents(at), 0, &numbers)
    }

    /// Writes the packet that shows a client what is on the sign.
    pub fn show(&self, at: Pos, state: u16, p: &mut Writer) {
        p.varint(clientbound::BLOCK_ENTITY_DATA);
        p.i64(pack(at));
        p.varint(match Block::of(state).rule {
            Rule::HangingSign => DATA_HANGING_SIGN,
            _ => DATA_SIGN,
        });
        p.u8(nbt::COMPOUND);
        for (name, side) in ["front_text", "back_text"].into_iter().zip(&self.sides) {
            p.u8(nbt::COMPOUND);
            p.nbt_string(&[name]);
            p.u8(nbt::LIST);
            p.nbt_string(&["messages"]);
            p.u8(nbt::STRING);
            p.i32(LINES as i32);
            let mut lines = side.text().split('\n');
            for _ in 0..LINES {
                p.java_string(&[lines.next().unwrap_or_default()]);
            }
            p.u8(nbt::STRING);
            p.nbt_string(&["color"]);
            p.nbt_string(&[COLOURS[usize::from(side.colour)]]);
            p.u8(nbt::BYTE);
            p.nbt_string(&["has_glowing_text"]);
            p.bool(side.glows);
            p.u8(nbt::END);
        }
        p.u8(nbt::BYTE);
        p.nbt_string(&["is_waxed"]);
        p.bool(self.waxed);
        p.u8(nbt::END);
    }
}

/// The side of a sign that someone sees: 0 for the front, 1 for the back.
fn side_towards(state: u16, at: Pos, player: &[f64; 3]) -> usize {
    let block = Block::of(state);
    let mut middle = [0.5; 2];
    let (x, z) = match (
        block.get(state, Property::Rotation),
        block.facing(state).map(Direction::step),
    ) {
        (Some(rotation), _) => {
            let yaw = f32::from(rotation) * 22.5;
            (-crate::math::sin(yaw), crate::math::cos(yaw))
        }
        (None, Some((x, _, z))) => {
            if block.rule == Rule::Side {
                middle = [0.5 - 0.44 * f64::from(x), 0.5 - 0.44 * f64::from(z)];
            }
            (x as f32, z as f32)
        }
        _ => (0.0, 1.0),
    };
    let dx = player[0] - f64::from(at.x) - middle[0];
    let dz = player[2] - f64::from(at.z) - middle[1];
    usize::from(dx * f64::from(x) + dz * f64::from(z) < 0.0)
}

impl<F: Flash> Game<'_, F> {
    /// Uses an item on a sign, or lets a player write on it. Returns whether the click had a purpose.
    pub(crate) fn use_sign(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        at: Pos,
    ) -> Result<bool, Failed> {
        let state = self.world.block(at);
        let mut sign = Sign::load(&mut self.world.edits, at)?;
        let is_taken = (0..MAX_PLAYERS).any(|other| {
            let player = self.players[other].as_ref().filter(|_| other != slot);
            player.is_some_and(|p| p.writing.is_some_and(|w| w.0 == at) && p.reaches(at))
        });
        let Some(player) = self.players[slot].as_ref() else {
            return Ok(false);
        };
        let number = side_towards(state, at, &player.at);
        if sign.waxed {
            let sound = match Block::of(state).rule {
                Rule::HangingSign => SOUND_HANGING_SIGN_WAXED_INTERACT_FAIL,
                _ => SOUND_SIGN_WAXED_INTERACT_FAIL,
            };
            self.sound(None, sound, at, 1.0, 1.0);
            return Ok(true);
        }
        if is_taken {
            return Ok(false);
        }
        let side = &mut sign.sides[number];
        let old = (side.colour, side.glows);
        let mut sound = 0;
        match item {
            HONEYCOMB => sign.waxed = true,
            _ if side.is_empty() => {}
            WHITE_DYE..=BLACK_DYE => {
                (side.colour, sound) = ((item - WHITE_DYE) as u8, SOUND_DYE_USE)
            }
            INK_SAC => (side.glows, sound) = (false, SOUND_INK_SAC_USE),
            GLOW_INK_SAC => (side.glows, sound) = (true, SOUND_GLOW_INK_SAC_USE),
            _ => {}
        }
        let is_new = old != (side.colour, side.glows);
        if !is_new && !sign.waxed {
            self.write_on(slot, at, number == 0);
            return Ok(true);
        }
        if sign.waxed {
            const WAX_ON: i32 = 3003;
            self.event(None, WAX_ON, at, 0);
        } else {
            self.sound(None, sound, at, 1.0, 1.0);
        }
        if item == GLOW_INK_SAC {
            self.achieve(slot, HUSBANDRY_MAKE_A_SIGN_GLOW);
        }
        sign.store(&mut self.world.edits, at)?;
        self.news.publish(None, |p| sign.show(at, state, p));
        self.consume(slot, hand, 0);
        Ok(true)
    }

    /// Opens the client's window for writing on a sign.
    pub(crate) fn write_on(&mut self, slot: usize, at: Pos, front: bool) {
        if let Some(player) = &mut self.players[slot] {
            player.writing = Some((at, front));
            player.has_new_sign = true;
        }
    }

    /// Takes over what a player has written.
    pub fn finish_sign<'t>(
        &mut self,
        slot: usize,
        (at, front): (Pos, bool),
        lines: impl Iterator<Item = &'t str>,
    ) -> Result<(), Failed> {
        let player = self.players[slot].as_mut();
        let expected = player.and_then(|player| player.writing.take());
        let state = self.world.block(at);
        if expected != Some((at, front)) || !is_sign(state) {
            return Ok(());
        }
        let mut sign = Sign::load(&mut self.world.edits, at)?;
        if sign.waxed {
            return Ok(());
        }
        sign.sides[usize::from(!front)].write(lines);
        sign.store(&mut self.world.edits, at)?;
        self.news.publish(None, |p| sign.show(at, state, p));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn texts_lose_what_does_not_fit() {
        let mut side = Side {
            colour: BLACK,
            glows: false,
            text: [0; LONGEST],
        };
        side.write(["Hello", "", "§cred\u{7}", "ü€😀"].into_iter());
        assert_eq!(side.text(), "Hello\n\nred\nü€😀");
        let long = "€".repeat(LONGEST);
        side.write([long.as_str(), "b"].into_iter());
        assert_eq!(
            side.text().chars().filter(|&c| c == '€').count(),
            LONGEST / 3
        );
        assert!(side.text().len() <= LONGEST);
        side.write(["", "", "", ""].into_iter());
        assert!(side.is_empty());
    }

    #[test]
    fn the_longest_sign_fits_into_the_news() {
        let mut side = Side {
            colour: 3, // the longest name
            glows: true,
            text: [0; LONGEST],
        };
        // These get longer in Java's format.
        side.write([std::string::String::from("😀").repeat(LONGEST / 4).as_str()].into_iter());
        let sign = Sign {
            sides: [side; 2],
            waxed: true,
        };
        let mut bytes = [0; crate::game::LONGEST_NEWS];
        let mut p = Writer::new(&mut bytes);
        let state = crate::generated::ids::block::OAK_HANGING_SIGN;
        sign.show(Pos { x: 1, y: 2, z: 3 }, state, &mut p);
        assert!(!p.overflowed() && p.len() > 600, "{}", p.len());
    }

    #[test]
    fn signs_have_two_sides() {
        use crate::generated::ids::block::{OAK_SIGN, OAK_WALL_SIGN};
        let at = Pos { x: 0, y: 0, z: 0 };
        let (north, south) = ([0.5, 0.0, -2.0], [0.5, 0.0, 3.0]);
        let sign = Block::of(OAK_SIGN);
        for (rotation, front) in [(0, south), (8, north)] {
            let state = sign.with(OAK_SIGN, Property::Rotation, rotation);
            let back = if front == south { north } else { south };
            assert_eq!(side_towards(state, at, &front), 0);
            assert_eq!(side_towards(state, at, &back), 1);
        }
        let state = Block::of(OAK_WALL_SIGN).with_facing(OAK_WALL_SIGN, Direction::North);
        assert_eq!(side_towards(state, at, &north), 0);
        assert_eq!(
            side_towards(state, at, &[0.5, 0.0, 0.7]),
            0,
            "right in front"
        );
    }
}

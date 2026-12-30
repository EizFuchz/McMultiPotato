//! Remembers where players were when they left, along with the changes to the world.
//!
//! Each player gets a chunk of their own far outside the world, where the numbers below are stored
//! as if they were blocks. That way they are as safe from power cuts as everything that was built.

use crate::{
    edits::{Edits, Failed, Flash},
    game::Name,
    terrain::MIN_Y,
};

/// The X coordinate of these chunks. The furthest one in the world is about 1.9 million.
const CHUNK_X: i32 = i32::MAX;

/// Coordinates take 5 numbers of 13 bits each, so that they are exact. Rounding could put someone
/// inside a wall or floor.
const PARTS: usize = 5;
const PART_BITS: usize = 13;

/// Three coordinates, the direction, and a checksum.
const NUMBERS: usize = 3 * PARTS + 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The middle of the player's feet.
    pub at: [f64; 3],
    /// In degrees. These are rounded when they are stored.
    pub yaw: f32,
    pub pitch: f32,
    pub flying: bool,
}

/// A different number for every name, as far as possible.
fn hash(name: &Name) -> u32 {
    let mix = |hash: u32, byte: &u8| (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193);
    name.as_str().as_bytes().iter().fold(0x811C_9DC5, mix)
}

/// Not the same as for other names, nor when some of the numbers are from another time.
fn checksum(name: &Name, numbers: &[u16]) -> u16 {
    let mix = |hash: u32, number: &u16| {
        let hash = (hash ^ u32::from(*number)).wrapping_mul(0x85EB_CA77);
        hash ^ hash >> 15
    };
    numbers.iter().fold(hash(name).rotate_left(16), mix) as u16 & 0x7FFF
}

impl Place {
    /// All of them are below 2^15, because that is what a stored change has space for.
    fn numbers(&self, name: &Name) -> [u16; NUMBERS] {
        let mut numbers = [0; NUMBERS];
        for (parts, c) in numbers.as_chunks_mut::<PARTS>().0.iter_mut().zip(self.at) {
            for (i, part) in parts.iter_mut().enumerate() {
                *part = (c.to_bits() >> (i * PART_BITS)) as u16 & ((1 << PART_BITS) - 1);
            }
        }
        // 256 steps for a full turn, and 64 for half a turn.
        let yaw = u16::from((self.yaw.clamp(-1e6, 1e6) * (256.0 / 360.0)) as i32 as u8);
        let pitch = ((self.pitch.clamp(-90.0, 90.0) + 90.0) * (63.0 / 180.0) + 0.5) as u16;
        numbers[3 * PARTS] = yaw << 7 | pitch << 1 | u16::from(self.flying);
        numbers[NUMBERS - 1] = checksum(name, &numbers[..NUMBERS - 1]);
        numbers
    }

    fn from_numbers(numbers: &[u16; NUMBERS], name: &Name) -> Option<Self> {
        if numbers[NUMBERS - 1] != checksum(name, &numbers[..NUMBERS - 1]) {
            return None;
        }
        let mut at = [0.0; 3];
        for (parts, c) in numbers.as_chunks::<PARTS>().0.iter().zip(&mut at) {
            let join = |bits, part: &u16| bits << PART_BITS | u64::from(*part);
            *c = f64::from_bits(parts.iter().rev().fold(0, join));
        }
        let look = numbers[3 * PARTS];
        Some(Self {
            at,
            yaw: f32::from(look >> 7) * (360.0 / 256.0),
            pitch: f32::from(look >> 1 & 63) * (180.0 / 63.0) - 90.0,
            flying: look & 1 != 0,
        })
    }
}

/// Where a player was. `None` if they are new, or fell out of the world.
pub fn load<F: Flash>(edits: &mut Edits<F>, name: &Name) -> Option<Place> {
    let numbers = stored(edits, name).ok()?.map(|n| n.unwrap_or_default());
    let place = Place::from_numbers(&numbers, name)?;
    let is_fine = place.at.iter().all(|c| c.is_finite()) && place.at[1] >= MIN_Y.into();
    is_fine.then_some(place)
}

/// Stores where a player is. Costs nothing if that is known already.
pub fn save<F: Flash>(edits: &mut Edits<F>, name: &Name, place: &Place) -> Result<(), Failed> {
    let old = stored(edits, name)?;
    for (i, (number, old)) in place.numbers(name).into_iter().zip(old).enumerate() {
        if old != Some(number) {
            edits.set_at((CHUNK_X, hash(name) as i32), i as u32, number)?;
        }
    }
    Ok(())
}

fn stored<F: Flash>(edits: &mut Edits<F>, name: &Name) -> Result<[Option<u16>; NUMBERS], Failed> {
    let mut numbers = [None; NUMBERS];
    // The newest come first.
    edits.for_each((CHUNK_X, hash(name) as i32), |i, number| {
        if let Some(slot) = numbers.get_mut(i as usize) {
            slot.get_or_insert(number);
        }
    })?;
    Ok(numbers)
}

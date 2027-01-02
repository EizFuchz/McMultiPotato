//! What makes an item special: enchantments, a name, and what anvils remember.
//!
//! A [`Stack`] only holds a number, and this is a table in the storage where the number leads. So
//! a stack stays small, no matter how much there is to say about it. Equal things have the same
//! number, and then they can be in one stack. Nothing is ever removed from the table.

use crate::{
    bytes::{Put, Reader, Writer, nbt},
    edits::{Edits, Failed, Flash, MAX_NUMBERS, kept},
    enchantments::{Enchantments, MOST},
    generated::ids::{
        item::ENCHANTED_BOOK,
        registry::{
            COMPONENT_CUSTOM_NAME, COMPONENT_DAMAGE, COMPONENT_ENCHANTMENTS, COMPONENT_GLINT,
            COMPONENT_REPAIR_COST, COMPONENT_STORED_ENCHANTMENTS,
        },
    },
    inventory::Stack,
    potions::{holds_potion, write_potion},
};

/// One more than the highest number. It has to fit beside an item and its count.
const ENTRIES: u32 = 1 << EXTRA_BITS;
pub(crate) const EXTRA_BITS: u32 = 12;
/// How many places are looked through for one that is equal or free.
const TRIES: u32 = 32;

/// The numbers of an entry: whether it is there, the enchantments, the cost, and the name.
const NUMBERS: usize = MAX_NUMBERS / PER_CHUNK as usize;
const PER_CHUNK: u32 = 4;
const COST: usize = 1 + MOST;
const NAME: usize = COST + 1;
/// What the storage has space for in each number.
const BITS: usize = 15;
const NAME_BYTES: usize = (NUMBERS - NAME) * BITS / 8;
const LEVEL_SHIFT: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extra {
    pub enchantments: Enchantments,
    /// How many levels an anvil wants because of what was done to it before.
    pub repair_cost: u16,
    /// Ends with zeros.
    name: [u8; NAME_BYTES],
}

impl Default for Extra {
    fn default() -> Self {
        Self {
            enchantments: Enchantments::default(),
            repair_cost: 0,
            name: [0; _],
        }
    }
}

impl Extra {
    pub fn name(&self) -> &str {
        let len = self.name.iter().position(|byte| *byte == 0);
        str::from_utf8(&self.name[..len.unwrap_or(NAME_BYTES)]).unwrap_or_default()
    }

    /// Gives it a name, or takes it away. What is too long is cut off.
    pub fn set_name(&mut self, name: &str) {
        self.name = [0; _];
        let mut len = 0;
        for c in name.chars().filter(|c| !c.is_control()) {
            let Some(space) = self.name.get_mut(len..len + c.len_utf8()) else {
                break;
            };
            c.encode_utf8(space);
            len += c.len_utf8();
        }
    }

    fn numbers(&self) -> [u16; NUMBERS] {
        let mut numbers = [0; NUMBERS];
        if *self == Self::default() {
            return numbers;
        }
        numbers[0] = 1;
        for (number, (kind, level)) in numbers[1..].iter_mut().zip(self.enchantments.iter()) {
            *number = u16::from(level) << LEVEL_SHIFT | u16::from(kind);
        }
        numbers[COST] = self.repair_cost.min((1 << BITS) - 1);
        for (i, byte) in self.name.iter().enumerate() {
            for bit in 0..8 {
                let place = i * 8 + bit;
                numbers[NAME + place / BITS] |= u16::from(byte >> bit & 1) << (place % BITS);
            }
        }
        numbers
    }

    fn from_numbers(numbers: &[u16; NUMBERS]) -> Self {
        let mut extra = Self::default();
        for number in numbers[1..COST].iter().filter(|number| **number != 0) {
            let level = (number >> LEVEL_SHIFT) as u8;
            extra.enchantments.set((number & 63) as u8, level);
        }
        extra.repair_cost = numbers[COST];
        for (i, byte) in extra.name.iter_mut().enumerate() {
            for bit in 0..8 {
                let place = i * 8 + bit;
                *byte |= ((numbers[NAME + place / BITS] >> (place % BITS) & 1) as u8) << bit;
            }
        }
        extra
    }
}

/// The chunk that stores an entry, and its first number there.
fn place_of(number: u32) -> ((i32, i32), usize) {
    let chunk = (kept::EXTRAS_X, (number / PER_CHUNK) as i32);
    (chunk, (number % PER_CHUNK) as usize * NUMBERS)
}

impl<F: Flash> Edits<'_, F> {
    /// What is special about an item. Nothing if it can't be read.
    #[inline(never)]
    pub fn extra(&mut self, stack: Stack) -> Extra {
        if stack.extra == 0 {
            return Extra::default();
        }
        let entry = self.load_extra(stack.extra.into());
        entry.map_or(Extra::default(), |numbers| Extra::from_numbers(&numbers))
    }

    fn load_extra(&mut self, number: u32) -> Result<[u16; NUMBERS], Failed> {
        let (chunk, first) = place_of(number);
        let mut all = [0; MAX_NUMBERS];
        self.load_numbers(chunk, &mut all)?;
        let mut numbers = [0; NUMBERS];
        numbers.copy_from_slice(&all[first..first + NUMBERS]);
        Ok(numbers)
    }

    /// The same item, but with something else that is special about it. `None` if there is no space
    /// for more of that.
    #[inline(never)]
    pub fn with_extra(&mut self, stack: Stack, extra: &Extra) -> Result<Option<Stack>, Failed> {
        let new = extra.numbers();
        if new[0] == 0 || stack.is_empty() {
            return Ok(Some(Stack { extra: 0, ..stack }));
        }
        let mix = |hash: u32, number: &u16| {
            let hash = (hash ^ u32::from(*number)).wrapping_mul(0x85EB_CA77);
            hash ^ hash >> 15
        };
        let hash = new.iter().fold(0x811C_9DC5, mix);
        for i in 0..TRIES {
            // Odd ones are enchanted.
            let is_enchanted = u32::from(!extra.enchantments.is_empty());
            let number = (hash.wrapping_add(i) % (ENTRIES / 2)) << 1 | is_enchanted;
            if number == 0 {
                continue;
            }
            let old = self.load_extra(number)?;
            if old[0] == 0 {
                let (chunk, first) = place_of(number);
                self.store_numbers(chunk, first, &new)?;
            }
            if old[0] == 0 || old == new {
                let extra = number as u16;
                return Ok(Some(Stack { extra, ..stack }));
            }
        }
        Ok(None)
    }

    /// The level of an enchantment that an item has, or 0.
    pub fn level_of(&mut self, stack: Stack, kind: u8) -> u8 {
        if !stack.is_enchanted() || stack.item == ENCHANTED_BOOK {
            return 0;
        }
        self.extra(stack).enchantments.level(kind)
    }
}

impl Stack {
    pub fn is_enchanted(self) -> bool {
        self.extra & 1 != 0
    }

    /// Writes it with everything that is special about it.
    pub fn write_with(self, extra: &Extra, p: &mut Writer) {
        p.varint(self.count.into());
        if self.is_empty() {
            return;
        }
        p.varint(self.item.into());
        let enchantments = &extra.enchantments;
        let parts = [
            self.damage > 0,
            !enchantments.is_empty(),
            extra.repair_cost > 0,
            !extra.name().is_empty(),
        ];
        // How many things are added, and how many are removed.
        p.put(&[parts.iter().filter(|part| **part).count() as u8, 0]);
        self.write_damage(p);
        if !enchantments.is_empty() {
            p.varint(match self.item {
                ENCHANTED_BOOK => COMPONENT_STORED_ENCHANTMENTS,
                _ => COMPONENT_ENCHANTMENTS,
            });
            p.varint(enchantments.len() as i32);
            for (kind, level) in enchantments.iter() {
                p.varint(kind.into());
                p.varint(level.into());
            }
        }
        if extra.repair_cost > 0 {
            p.varint(COMPONENT_REPAIR_COST);
            p.varint(extra.repair_cost.into());
        }
        if !extra.name().is_empty() {
            p.varint(COMPONENT_CUSTOM_NAME);
            p.text(&[extra.name()]);
        }
    }

    /// Writes it for others, who can only see whether it is enchanted.
    pub fn write(self, p: &mut Writer) {
        p.varint(self.count.into());
        if self.is_empty() {
            return;
        }
        p.varint(self.item.into());
        let parts = u8::from(self.damage > 0) + u8::from(self.is_enchanted());
        p.put(&[parts, 0]);
        self.write_damage(p);
        if self.is_enchanted() {
            p.varint(COMPONENT_GLINT);
            p.u8(1);
        }
    }

    fn write_damage(self, p: &mut Writer) {
        if self.damage == 0 {
        } else if holds_potion(self.item) {
            write_potion(self.damage, p);
        } else {
            p.varint(COMPONENT_DAMAGE);
            p.varint(self.damage.into());
        }
    }
}

/// Reads what a client says about one of the things here, and ignores all others.
pub fn read(kind: i32, value: &mut Reader, extra: &mut Extra) -> Option<()> {
    match kind {
        COMPONENT_ENCHANTMENTS | COMPONENT_STORED_ENCHANTMENTS => {
            for _ in 0..value.varint()? {
                let (kind, level) = (value.varint()?, value.varint()?);
                if let (Ok(kind), Ok(level)) = (u8::try_from(kind), u8::try_from(level)) {
                    extra.enchantments.set(kind, level);
                }
            }
        }
        COMPONENT_REPAIR_COST => {
            extra.repair_cost = value.varint()?.clamp(0, (1 << BITS) - 1) as u16;
        }
        // Names with colours or other extras are left out.
        COMPONENT_CUSTOM_NAME if value.u8()? == nbt::STRING => {
            let len = value.u16()?;
            extra.set_name(str::from_utf8(value.take(len.into())?).ok()?);
        }
        _ => {}
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enchantments::kind::{MENDING, SHARPNESS, UNBREAKING};

    #[test]
    fn everything_fits_into_numbers() {
        let mut extra = Extra::default();
        assert_eq!(Extra::from_numbers(&extra.numbers()), extra);
        extra.enchantments.set(UNBREAKING, 3);
        extra.enchantments.set(SHARPNESS, 255);
        extra.enchantments.set(MENDING, 1);
        extra.repair_cost = 31;
        extra.set_name("Größtes Schwert \u{1F5E1}");
        assert_eq!(extra.name(), "Größtes Schwert \u{1F5E1}");
        let numbers = extra.numbers();
        assert!(numbers.iter().all(|number| *number < 1 << BITS));
        assert_eq!(Extra::from_numbers(&numbers), extra);
        // Long names end between two letters.
        extra.set_name(&"é".repeat(50).as_str()[..100]);
        assert_eq!(extra.name(), "é".repeat(NAME_BYTES / 2));
        assert_eq!(Extra::from_numbers(&extra.numbers()), extra);
    }
}

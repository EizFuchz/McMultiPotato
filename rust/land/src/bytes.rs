//! Reading and writing the protocol's basic data types.

use core::fmt;

use crate::varint;

/// Something that accepts bytes in protocol order.
pub trait Put {
    fn put(&mut self, bytes: &[u8]);

    /// Writes `pattern` `times` times in a row.
    fn repeat(&mut self, pattern: &[u8], times: usize) {
        for _ in 0..times {
            self.put(pattern);
        }
    }

    fn u8(&mut self, value: u8) {
        self.put(&[value]);
    }
    fn bool(&mut self, value: bool) {
        self.put(&[value.into()]);
    }
    fn u16(&mut self, value: u16) {
        self.put(&value.to_be_bytes());
    }
    fn i16(&mut self, value: i16) {
        self.put(&value.to_be_bytes());
    }
    fn i32(&mut self, value: i32) {
        self.put(&value.to_be_bytes());
    }
    fn i64(&mut self, value: i64) {
        self.put(&value.to_be_bytes());
    }
    fn f32(&mut self, value: f32) {
        self.put(&value.to_be_bytes());
    }
    fn f64(&mut self, value: f64) {
        self.put(&value.to_be_bytes());
    }
    fn varint(&mut self, value: i32) {
        let mut bytes = [0; varint::MAX_LEN];
        let n = varint::write(value, &mut bytes);
        self.put(&bytes[..n]);
    }
    /// Writes a set of bit numbers, as few bytes as possible with the lowest first.
    fn bit_set(&mut self, bits: u32) {
        let len = (32 - bits.leading_zeros()).div_ceil(8);
        self.varint(len as i32);
        self.put(&bits.to_le_bytes()[..len as usize]);
    }
    fn string(&mut self, text: &str) {
        self.varint(text.len() as i32);
        self.put(text.as_bytes());
    }
    /// Writes a text component without any formatting, made of several parts.
    fn text(&mut self, parts: &[&str]) {
        self.u8(nbt::STRING);
        self.java_string(parts);
    }
    /// Writes a text the way Java stores it.
    fn java_string(&mut self, parts: &[&str]) {
        let chars = || parts.iter().flat_map(|part| part.chars());
        let mut len = Counter::default();
        chars().for_each(|c| java_char(&mut len, c));
        self.u16(len.0 as u16);
        chars().for_each(|c| java_char(self, c));
    }
    /// Writes a text component that the client translates. The parts of `key` make up the name that
    /// its language files use, and `words` fill the gaps in the text.
    fn translated(&mut self, key: &[&str], words: &[Word]) {
        self.put(&[nbt::COMPOUND, nbt::STRING]);
        self.nbt_string(&["translate"]);
        self.nbt_string(key);
        if !words.is_empty() {
            self.u8(nbt::LIST);
            self.nbt_string(&["with"]);
            self.u8(nbt::COMPOUND);
            self.i32(words.len() as i32);
            for word in words {
                self.u8(nbt::STRING);
                match word {
                    Word::Name(name) => {
                        self.nbt_string(&["text"]);
                        self.java_string(&[name]);
                    }
                    Word::Entity(name) => {
                        self.nbt_string(&["translate"]);
                        self.nbt_string(&["entity.minecraft.", name]);
                    }
                    Word::Thing(name, is_charmed) => {
                        self.nbt_string(&["text"]);
                        self.nbt_string(&["["]);
                        self.u8(nbt::STRING);
                        self.nbt_string(&["color"]);
                        self.nbt_string(&[if *is_charmed { "aqua" } else { "white" }]);
                        self.u8(nbt::LIST);
                        self.nbt_string(&["extra"]);
                        self.u8(nbt::COMPOUND);
                        self.i32(2);
                        self.u8(nbt::BYTE);
                        self.nbt_string(&["italic"]);
                        self.u8(1);
                        self.u8(nbt::STRING);
                        self.nbt_string(&["text"]);
                        self.java_string(&[name]);
                        self.put(&[nbt::END, nbt::STRING]);
                        self.nbt_string(&["text"]);
                        self.nbt_string(&["]"]);
                        self.u8(nbt::END);
                    }
                }
                self.u8(nbt::END);
            }
        }
        self.u8(nbt::END);
    }
    /// Writes a text in several parts that has no special characters.
    fn nbt_string(&mut self, parts: &[&str]) {
        self.u16(parts.iter().map(|part| part.len()).sum::<usize>() as u16);
        parts.iter().for_each(|part| self.put(part.as_bytes()));
    }
}

/// The kinds of values in the format NBT.
pub mod nbt {
    pub const END: u8 = 0;
    pub const BYTE: u8 = 1;
    pub const INT: u8 = 3;
    pub const STRING: u8 = 8;
    pub const LIST: u8 = 9;
    pub const COMPOUND: u8 = 10;
}

/// A word in a text that the client translates.
pub enum Word<'a> {
    /// The name of a player, or one from a name tag.
    Name(&'a str),
    /// The name of a thing, and whether it is enchanted.
    Thing(&'a str, bool),
    /// The kind of an entity, which the client translates too.
    Entity(&'a str),
}

/// Writes a character in Java's own variant of UTF-8, which has no codes of 4 bytes.
fn java_char<P: Put + ?Sized>(out: &mut P, c: char) {
    if c == '\0' {
        out.put(&[0xC0, 0x80]);
    } else if c.len_utf8() < 4 {
        out.put(c.encode_utf8(&mut [0; 4]).as_bytes());
    } else {
        for half in c.encode_utf16(&mut [0; 2]) {
            let bits = |shift: u16| 0x80 | (*half >> shift & 0x3F) as u8;
            out.put(&[0xE0 | (*half >> 12) as u8, bits(6), bits(0)]);
        }
    }
}

/// A short formatted text. Parts that do not fit are left out.
pub struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Text<N> {
    pub fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    pub fn text(&self) -> &str {
        str::from_utf8(self.bytes()).unwrap_or_default()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let space = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        space.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// Counts bytes instead of storing them.
#[derive(Default)]
pub struct Counter(pub usize);

impl Put for Counter {
    fn put(&mut self, bytes: &[u8]) {
        self.0 += bytes.len();
    }
    fn repeat(&mut self, pattern: &[u8], times: usize) {
        self.0 += pattern.len() * times;
    }
}

/// Writes into a fixed buffer.
pub struct Writer<'a> {
    buffer: &'a mut [u8],
    len: usize,
    overflowed: bool,
}

impl<'a> Writer<'a> {
    pub fn new(buffer: &'a mut [u8]) -> Self {
        Self {
            buffer,
            len: 0,
            overflowed: false,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many more bytes fit.
    pub fn space(&self) -> usize {
        self.buffer.len() - self.len
    }

    /// Writes one uncompressed packet. `compression` says whether that has to be marked.
    pub fn packet(&mut self, compression: bool, contents: impl FnOnce(&mut Self)) {
        let start = self.len;
        if compression {
            self.u8(0); // this packet is not compressed
        }
        contents(self);
        let mut len = [0; varint::MAX_LEN];
        let n = varint::write((self.len - start) as i32, &mut len);
        self.insert(start, &len[..n]);
    }

    /// Whether something did not fit. The contents are useless then.
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// Everything written so far.
    pub fn written(&mut self) -> &mut [u8] {
        &mut self.buffer[..self.len]
    }

    /// Inserts `bytes` at `position`, moving what follows.
    pub fn insert(&mut self, position: usize, bytes: &[u8]) {
        let old_len = self.len;
        self.put(bytes);
        if !self.overflowed {
            let end = position + bytes.len();
            self.buffer.copy_within(position..old_len, end);
            self.buffer[position..end].copy_from_slice(bytes);
        }
    }
}

impl Put for Writer<'_> {
    fn put(&mut self, bytes: &[u8]) {
        match self.buffer.get_mut(self.len..self.len + bytes.len()) {
            Some(space) => {
                space.copy_from_slice(bytes);
                self.len += bytes.len();
            }
            None => self.overflowed = true,
        }
    }

    fn u8(&mut self, value: u8) {
        match self.buffer.get_mut(self.len) {
            Some(space) => {
                *space = value;
                self.len += 1;
            }
            None => self.overflowed = true,
        }
    }
}

/// Reads from a complete packet. Returns `None` if the packet ends too early or is invalid.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    pub fn u8(&mut self) -> Option<u8> {
        self.array().map(u8::from_be_bytes)
    }
    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }
    pub fn i16(&mut self) -> Option<i16> {
        self.array().map(i16::from_be_bytes)
    }
    pub fn f32(&mut self) -> Option<f32> {
        self.array().map(f32::from_be_bytes)
    }
    pub fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_be_bytes)
    }
    pub fn i64(&mut self) -> Option<i64> {
        self.array().map(i64::from_be_bytes)
    }
    pub fn f64(&mut self) -> Option<f64> {
        self.array().map(f64::from_be_bytes)
    }
    pub fn uuid(&mut self) -> Option<[u8; 16]> {
        self.array()
    }
    pub fn varint(&mut self) -> Option<i32> {
        let (value, n) = varint::read(self.0).ok()?;
        self.take(n)?;
        Some(value)
    }
    pub fn string(&mut self) -> Option<&'a str> {
        let len = self.varint()?.try_into().ok()?;
        str::from_utf8(self.take(len)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_moves_what_follows() {
        let mut buffer = [0; 8];
        let mut writer = Writer::new(&mut buffer);
        writer.put(b"abef");
        writer.insert(2, b"cd");
        assert_eq!(writer.written(), b"abcdef");
        writer.insert(0, b"xyz");
        assert!(writer.overflowed());
    }

    #[test]
    fn text_uses_javas_encoding() {
        let mut buffer = [0; 20];
        let mut writer = Writer::new(&mut buffer);
        writer.text(&["aé", "\u{1F600}"]);
        let grin = [0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80];
        assert_eq!(writer.written()[..6], [8, 0, 9, b'a', 0xC3, 0xA9]);
        assert_eq!(writer.written()[6..], grin);
    }

    #[test]
    fn reading_past_the_end_is_not_possible() {
        assert_eq!(Reader(&[1]).u16(), None);
        assert_eq!(Reader(&[5, b'a']).string(), None);
        assert_eq!(Reader(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]).string(), None);
    }
}

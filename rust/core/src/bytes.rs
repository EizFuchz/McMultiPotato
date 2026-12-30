//! Reading and writing the protocol's basic data types.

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
    fn reading_past_the_end_is_not_possible() {
        assert_eq!(Reader(&[1]).u16(), None);
        assert_eq!(Reader(&[5, b'a']).string(), None);
        assert_eq!(Reader(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]).string(), None);
    }
}

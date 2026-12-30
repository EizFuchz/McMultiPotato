//! A zlib compressor that needs no memory for the data it compresses.
//!
//! General compressors search earlier output for repetitions. Here the caller already knows them
//! and says so with [`Put::repeat`], so a long run costs a few bits and almost no time, however
//! long it is. The price is that repetitions the caller doesn't know about are not found.

use crate::bytes::Put;

const ADLER_MODULUS: u32 = 65521;
/// The longest repetition one code can describe.
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;

/// Compresses everything put into it to `out`. Call [`Self::finish`] at the end.
pub struct Deflate<'a, P: Put> {
    out: &'a mut P,
    /// Bits not yet written, lowest first.
    bits: u32,
    bit_count: u32,
    checksum: Adler32,
}

impl<'a, P: Put> Deflate<'a, P> {
    pub fn new(out: &'a mut P) -> Self {
        // zlib header: 32 KB window, no dictionary, fastest level
        out.put(&[0x78, 0x01]);
        let mut deflate = Self {
            out,
            bits: 0,
            bit_count: 0,
            checksum: Adler32 { a: 1, b: 0 },
        };
        // the last (and only) block, with the predefined Huffman codes
        deflate.write_bits(0b011, 3);
        deflate
    }

    pub fn finish(mut self) {
        self.write_code(0, 7); // end of block
        if self.bit_count > 0 {
            self.write_bits(0, 8 - self.bit_count);
        }
        let checksum = self.checksum.b << 16 | self.checksum.a;
        self.out.put(&checksum.to_be_bytes());
    }

    fn write_bits(&mut self, value: u32, count: u32) {
        self.bits |= value << self.bit_count;
        self.bit_count += count;
        while self.bit_count >= 8 {
            self.out.u8(self.bits as u8);
            self.bits >>= 8;
            self.bit_count -= 8;
        }
    }

    /// Huffman codes are written highest bit first, unlike everything else.
    fn write_code(&mut self, code: u32, len: u32) {
        self.write_bits(code.reverse_bits() >> (32 - len), len);
    }

    fn literal(&mut self, byte: u8) {
        let byte = u32::from(byte);
        if byte < 144 {
            self.write_code(0x30 + byte, 8);
        } else {
            self.write_code(0x190 + byte - 144, 9);
        }
    }

    /// Repeats `len` bytes that started `distance` bytes ago.
    fn copy(&mut self, distance: usize, len: usize) {
        debug_assert!((MIN_MATCH..=MAX_MATCH).contains(&len));
        debug_assert!((1..=32768).contains(&distance));
        let (symbol, extra, extra_bits) = if len == MAX_MATCH {
            (285, 0, 0)
        } else {
            let (symbol, extra, extra_bits) = split((len - MIN_MATCH) as u32, 2);
            (257 + symbol, extra, extra_bits)
        };
        if symbol < 280 {
            self.write_code(symbol - 256, 7);
        } else {
            self.write_code(0xC0 + symbol - 280, 8);
        }
        self.write_bits(extra, extra_bits);

        let (symbol, extra, extra_bits) = split(distance as u32 - 1, 1);
        self.write_code(symbol, 5);
        self.write_bits(extra, extra_bits);
    }
}

/// Splits a length or distance into its symbol and extra bits.
///
/// Symbols come in groups of `2^precision` that share a number of extra bits. That number is 0 in
/// the first two groups and then grows by one per group.
fn split(value: u32, precision: u32) -> (u32, u32, u32) {
    let magnitude = 32 - value.leading_zeros();
    let extra_bits = magnitude.saturating_sub(precision + 1);
    let symbol = (extra_bits << precision) + (value >> extra_bits);
    (symbol, value & ((1 << extra_bits) - 1), extra_bits)
}

impl<P: Put> Put for Deflate<'_, P> {
    fn put(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.literal(byte);
        }
        self.checksum.add(bytes);
    }

    fn repeat(&mut self, pattern: &[u8], times: usize) {
        if pattern.is_empty() || times == 0 {
            return;
        }
        for &byte in pattern {
            self.literal(byte);
        }
        let mut left = pattern.len() * (times - 1);
        while left >= MIN_MATCH {
            let len = left.min(MAX_MATCH);
            self.copy(pattern.len(), len);
            left -= len;
        }
        for from_end in (0..left).rev() {
            self.literal(pattern[pattern.len() - 1 - from_end % pattern.len()]);
        }
        self.checksum.add_repeated(pattern, times);
    }
}

/// The checksum at the end of zlib data. Both sums stay below [`ADLER_MODULUS`].
struct Adler32 {
    a: u32,
    b: u32,
}

impl Adler32 {
    fn add(&mut self, bytes: &[u8]) {
        // The sums cannot overflow within this many bytes.
        for part in bytes.chunks(5552) {
            for &byte in part {
                self.a += u32::from(byte);
                self.b += self.a;
            }
            self.a %= ADLER_MODULUS;
            self.b %= ADLER_MODULUS;
        }
    }

    /// The same as calling [`Self::add`] `times` times, but in one step.
    fn add_repeated(&mut self, pattern: &[u8], times: usize) {
        let mut once = Adler32 { a: 0, b: 0 };
        once.add(pattern);
        let modulus = u64::from(ADLER_MODULUS);
        let (sum, weighted) = (u64::from(once.a), u64::from(once.b));
        let (a, len, times) = (u64::from(self.a), pattern.len() as u64, times as u64);
        // Each round adds `len` times the `a` from before it, which itself grows by `sum`.
        let rounds = times * (times - 1) / 2 % modulus;
        let grown = (times % modulus * a + rounds * sum) % modulus;
        let b = u64::from(self.b) + len % modulus * grown + times % modulus * weighted;
        self.a = ((a + times % modulus * sum) % modulus) as u32;
        self.b = (b % modulus) as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::Writer;
    use std::{vec, vec::Vec};

    /// Compresses with `fill`, and checks the result against the same calls on a plain buffer.
    fn check(fill: impl Fn(&mut dyn FnMut(&[u8], usize))) -> usize {
        let mut plain = Vec::new();
        fill(&mut |pattern, times| plain.extend(pattern.repeat(times)));

        let mut buffer = vec![0; plain.len() * 2 + 64];
        let mut writer = Writer::new(&mut buffer);
        let mut deflate = Deflate::new(&mut writer);
        fill(&mut |pattern, times| match times {
            1 => deflate.put(pattern),
            _ => deflate.repeat(pattern, times),
        });
        deflate.finish();
        assert!(!writer.overflowed());
        // This also verifies the checksum.
        let restored = miniz_oxide::inflate::decompress_to_vec_zlib(writer.written());
        assert_eq!(restored.expect("invalid zlib data"), plain);
        writer.len()
    }

    #[test]
    fn every_byte_value() {
        let all: Vec<u8> = (0..=255).collect();
        check(|put| put(&all, 1));
        check(|_| {});
    }

    #[test]
    fn every_run_length() {
        for times in 0..1100 {
            check(|put| {
                put(b"start", 1);
                put(&[0xFF], times);
                put(b"end", 1);
            });
        }
    }

    #[test]
    fn every_pattern_length() {
        let bytes: Vec<u8> = (0..700u32).map(|i| (i * i / 7) as u8).collect();
        for len in 1..bytes.len() {
            check(|put| {
                put(&bytes[..len], 2);
                put(&bytes[..len], 3);
            });
        }
    }

    #[test]
    fn long_distances() {
        let bytes: Vec<u8> = (0..32768u32).map(|i| (i * i / 7) as u8).collect();
        for len in [1000, 5000, 16384, 24577, 32768] {
            check(|put| put(&bytes[..len], 2));
        }
    }

    #[test]
    fn long_runs_are_tiny() {
        let size = check(|put| put(&[0xFF; 8], 200_000));
        assert!(size < 11_000, "{size} bytes");
    }
}

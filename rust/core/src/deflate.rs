//! A zlib compressor that needs almost no memory for the data it compresses.
//!
//! General compressors search earlier output for repetitions, which takes a lot of memory. Here the
//! caller knows where repetitions are likely:
//!
//! - [`Put::repeat`] writes a known repetition. However long it is, it costs a few bits and almost
//!   no time.
//! - [`Deflate::put_rows`] looks for repetitions only at the distances where block data has them.

use crate::bytes::{Put, Writer};

const ADLER_MODULUS: u32 = 65521;
/// The longest repetition one code can describe.
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;

/// Compresses everything put into it to `out`. Call [`Self::finish`] at the end.
///
/// The first `N` bytes are only given at the end, because they may depend on what follows.
pub struct Deflate<'a, 'b, const N: usize> {
    out: &'a mut Writer<'b>,
    /// Where in `out` the first `N` bytes belong.
    start: usize,
    /// Bits not yet written, lowest first.
    bits: u32,
    bit_count: u32,
    /// A repetition that may still get longer: distance and length.
    pending: (usize, usize),
    /// Bytes put in so far.
    len: usize,
    checksum: Adler32,
}

impl<'a, 'b, const N: usize> Deflate<'a, 'b, N> {
    pub fn new(out: &'a mut Writer<'b>) -> Self {
        // zlib header: 32 KB window, no dictionary, fastest level
        out.put(&[0x78, 0x01]);
        // an uncompressed block, which can be filled in later
        let len = (N as u16).to_le_bytes();
        out.put(&[0, len[0], len[1], !len[0], !len[1]]);
        let start = out.len();
        out.put(&[0; N]);
        let mut deflate = Self {
            out,
            start,
            bits: 0,
            bit_count: 0,
            pending: (0, 0),
            len: 0,
            checksum: Adler32 { a: 0, b: 0 },
        };
        // the last block, with the predefined Huffman codes
        deflate.write_bits(0b011, 3);
        deflate
    }

    /// Number of bytes put in so far, without the first `N`.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Fills in the first `N` bytes and ends the data.
    pub fn finish(mut self, first: &[u8; N]) {
        self.flush_match();
        self.write_code(0, 7); // end of block
        if self.bit_count > 0 {
            self.write_bits(0, 8 - self.bit_count);
        }
        if let Some(space) = self.out.written().get_mut(self.start..self.start + N) {
            space.copy_from_slice(first);
        }
        // The checksum so far lacks the first bytes, which add the same to every later step.
        let mut checksum = Adler32 { a: 1, b: 0 };
        checksum.add(first);
        let modulus = u64::from(ADLER_MODULUS);
        let shift = self.len as u64 % modulus * u64::from(checksum.a);
        let b = u64::from(checksum.b) + shift + u64::from(self.checksum.b);
        let a = (checksum.a + self.checksum.a) % ADLER_MODULUS;
        let checksum = ((b % modulus) as u32) << 16 | a;
        self.out.put(&checksum.to_be_bytes());
    }

    /// Writes `window[start..]`, looking for repetitions `distances` bytes back.
    ///
    /// The part before `start` must be what was put in last. Shorter distances should come first.
    pub fn put_rows(&mut self, window: &[u8], start: usize, distances: &[usize]) {
        let mut at = start;
        while at < window.len() {
            let mut best = (0, 0);
            for &distance in distances {
                if distance > at {
                    continue;
                }
                let earlier = &window[at - distance..];
                let same = window[at..].iter().zip(earlier).take_while(|(a, b)| a == b);
                let len = same.count();
                if len > best.1 {
                    best = (distance, len);
                }
            }
            let (distance, len) = best;
            // A longer pending repetition can take short ones, because it has no minimum any more.
            if len >= MIN_MATCH || (len > 0 && self.pending.0 == distance) {
                self.repeat_from(distance, len);
                at += len;
            } else {
                self.flush_match();
                self.literal(window[at]);
                at += 1;
            }
        }
        self.checksum.add(&window[start..]);
        self.len += window.len() - start;
    }

    /// Repeats `len` bytes from `distance` bytes ago, joining it with the repetition before.
    fn repeat_from(&mut self, distance: usize, len: usize) {
        if self.pending.0 != distance {
            self.flush_match();
        }
        self.pending = (distance, self.pending.1 + len);
        // Leaves enough for the rest to stay long enough.
        while self.pending.1 >= MAX_MATCH + MIN_MATCH {
            self.copy(distance, MAX_MATCH);
            self.pending.1 -= MAX_MATCH;
        }
    }

    fn flush_match(&mut self) {
        let (distance, len) = core::mem::take(&mut self.pending);
        if len > MAX_MATCH {
            self.copy(distance, len - MIN_MATCH);
            self.copy(distance, MIN_MATCH);
        } else if len > 0 {
            self.copy(distance, len);
        }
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

impl<const N: usize> Put for Deflate<'_, '_, N> {
    fn put(&mut self, bytes: &[u8]) {
        self.flush_match();
        for &byte in bytes {
            self.literal(byte);
        }
        self.checksum.add(bytes);
        self.len += bytes.len();
    }

    fn repeat(&mut self, pattern: &[u8], times: usize) {
        if pattern.is_empty() || times == 0 {
            return;
        }
        self.flush_match();
        for &byte in pattern {
            self.literal(byte);
        }
        let left = pattern.len() * (times - 1);
        if left >= MIN_MATCH {
            self.repeat_from(pattern.len(), left);
        } else {
            for from_end in (0..left).rev() {
                self.literal(pattern[pattern.len() - 1 - from_end % pattern.len()]);
            }
        }
        self.checksum.add_repeated(pattern, times);
        self.len += pattern.len() * times;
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
    use super::{Deflate, Writer};
    use crate::bytes::Put as _;
    use std::{vec, vec::Vec};

    /// One call to the compressor.
    enum Call<'a> {
        Put(&'a [u8]),
        Repeat(&'a [u8], usize),
        /// Rows of 8 bytes in layers of the given size.
        Layers(&'a [u8], usize),
    }
    use Call::*;

    /// Makes `calls`, checks that the result decompresses to the same data, and returns its size.
    fn check(calls: &[Call]) -> usize {
        const FIRST: [u8; 4] = [0, 255, 3, 200];
        let mut plain = FIRST.to_vec();
        for call in calls {
            match *call {
                Put(bytes) | Layers(bytes, _) => plain.extend(bytes),
                Repeat(pattern, times) => plain.extend(pattern.repeat(times)),
            }
        }
        let mut buffer = vec![0; plain.len() * 2 + 64];
        let mut writer = Writer::new(&mut buffer);
        let mut deflate = Deflate::new(&mut writer);
        for call in calls {
            match *call {
                Put(bytes) => deflate.put(bytes),
                Repeat(pattern, times) => deflate.repeat(pattern, times),
                Layers(bytes, layer) => {
                    for start in (0..bytes.len()).step_by(layer) {
                        let end = bytes.len().min(start + layer);
                        let from = start.saturating_sub(layer);
                        deflate.put_rows(&bytes[from..end], start - from, &[1, 8, layer]);
                    }
                }
            }
        }
        assert_eq!(deflate.len() + 4, plain.len());
        deflate.finish(&FIRST);
        assert!(!writer.overflowed());
        // This also verifies the checksum.
        let restored = miniz_oxide::inflate::decompress_to_vec_zlib(writer.written());
        assert_eq!(restored.expect("invalid zlib data"), plain);
        writer.len()
    }
    #[test]
    fn every_byte_value() {
        let all: Vec<u8> = (0..=255).collect();
        check(&[Put(&all)]);
        check(&[]);
    }

    #[test]
    fn every_run_length() {
        for times in 0..1100 {
            check(&[Put(b"start"), Repeat(&[0xFF], times), Put(b"end")]);
            check(&[Repeat(&[0xFF], times), Repeat(&[0xFF], 5)]);
        }
    }

    #[test]
    fn every_pattern_length() {
        let bytes: Vec<u8> = (0..700u32).map(|i| (i * i / 7) as u8).collect();
        for len in 1..bytes.len() {
            check(&[Repeat(&bytes[..len], 2), Repeat(&bytes[..len], 3)]);
        }
    }

    #[test]
    fn long_distances() {
        let bytes: Vec<u8> = (0..32768u32).map(|i| (i * i / 7) as u8).collect();
        for len in [1000, 5000, 16384, 24577, 32768] {
            check(&[Repeat(&bytes[..len], 2)]);
        }
    }

    #[test]
    fn long_runs_are_tiny() {
        let size = check(&[Repeat(&[0xFF; 8], 200_000)]);
        assert!(size < 11_000, "{size} bytes");
    }

    #[test]
    fn layers_with_few_differences() {
        for (layer, changes) in [(128, 7), (128, 100), (128, 1000), (128, 5000), (24, 300)] {
            // Values from 0 to 3, mostly the same as one layer before.
            let mut bytes: Vec<u8> = vec![0; 5000];
            for i in layer..bytes.len() {
                bytes[i] = bytes[i - layer];
                if i * 7919 % changes < 3 {
                    bytes[i] = (i * 31 % 4) as u8;
                }
            }
            let size = check(&[Put(b"head"), Layers(&bytes, layer), Put(b"tail")]);
            if changes >= 1000 {
                assert!(size < 400, "{size} bytes with {changes}");
            }
            check(&[Layers(&bytes, layer), Repeat(&bytes[4990..], 3)]);
        }
    }
}

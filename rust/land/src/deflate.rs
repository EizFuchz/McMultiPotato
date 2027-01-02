//! A zlib compressor that needs almost no memory for the data it compresses.
//!
//! General compressors search earlier output for repetitions, which takes a lot of memory. Here the
//! caller knows where repetitions are likely:
//!
//! - [`Put::repeat`] writes a known repetition. However long it is, it costs a few bits and almost
//!   no time.
//! - [`Deflate::put_layers`] looks for repetitions only at the distances where block data has them,
//!   and [`Deflate::put_longs`] at those of other data.

use crate::bytes::{Put, Writer};

const ADLER_MODULUS: u32 = 65521;
/// The longest repetition one code can describe.
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;

/// Compresses everything put into it to `out`. Call [`Self::finish`] at the end.
///
/// Some `N` bytes are only given at the end, because they may depend on what follows them. Call
/// [`Self::leave_gap`] once where they belong.
pub struct Deflate<'a, 'b, const N: usize> {
    out: &'a mut Writer<'b>,
    gap: Gap,
    /// Bits not yet written, lowest first.
    bits: u32,
    bit_count: u32,
    /// Bytes put in so far, or since the gap.
    len: usize,
    /// About these bytes.
    checksum: Adler32,
}

/// Where in the output some bytes are missing, and what there is to know about the data before.
#[derive(Default)]
struct Gap {
    at: usize,
    len: usize,
    checksum: Adler32,
}

impl<'a, 'b, const N: usize> Deflate<'a, 'b, N> {
    pub fn new(out: &'a mut Writer<'b>) -> Self {
        // zlib header: 32 KB window, no dictionary, fastest level
        out.put(&[0x78, 0x01]);
        let mut deflate = Self {
            out,
            gap: Gap::default(),
            bits: 0,
            bit_count: 0,
            len: 0,
            checksum: Adler32::default(),
        };
        // a block with the predefined Huffman codes
        deflate.write_bits(0b010, 3);
        deflate
    }

    /// Leaves space for `N` bytes that are given at the end.
    pub fn leave_gap(&mut self) {
        self.write_bits(0, 7); // end of block
        // an uncompressed block, which can be filled in later
        self.write_bits(0b000, 3);
        self.fill_byte();
        let len = (N as u16).to_le_bytes();
        self.out.put(&[len[0], len[1], !len[0], !len[1]]);
        self.gap = Gap {
            at: self.out.len(),
            len: core::mem::take(&mut self.len),
            checksum: core::mem::take(&mut self.checksum),
        };
        self.out.put(&[0; N]);
        // the last block, again with the predefined codes
        self.write_bits(0b011, 3);
    }

    /// Number of bytes put in since the gap.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Fills in the gap and ends the data. Returns how many bytes there were in total.
    pub fn finish(mut self, missing: &[u8; N]) -> usize {
        debug_assert!(self.gap.at > 0, "no gap");
        self.write_bits(0, 7); // end of block
        self.fill_byte();
        let Gap { at, len, checksum } = &self.gap;
        if let Some(space) = self.out.written().get_mut(*at..*at + N) {
            space.copy_from_slice(missing);
        }
        let mut all = Adler32 { a: 1, b: 0 };
        all.append(checksum, *len);
        all.add(missing);
        all.append(&self.checksum, self.len);
        let checksum = all.b << 16 | all.a;
        self.out.put(&checksum.to_be_bytes());
        self.gap.len + N + self.len
    }

    /// Starts a new byte, unless one has just begun.
    fn fill_byte(&mut self) {
        if self.bit_count > 0 {
            self.write_bits(0, 8 - self.bit_count);
        }
    }

    /// Writes layers of block data, as 32-bit words of which the lowest byte comes first.
    ///
    /// Blocks repeat within a row, one row back, or one layer back, so repetitions are looked for
    /// only at these distances. A layer has 16 rows.
    pub fn put_layers<const W: usize>(&mut self, layers: &[[u32; W]]) {
        self.put_words(layers.as_flattened(), [1, W / 4, W * 4]);

        let mut before: Option<&[u32; W]> = None;
        let mut checksum = Adler32::default();
        for layer in layers {
            // Most layers are the same as the one before, and so is their checksum.
            if !before.is_some_and(|before| before.iter().zip(layer).all(|(a, b)| a == b)) {
                checksum = Adler32::default();
                let (parts, rest) = layer.as_chunks::<MOST_WORDS>();
                parts.iter().for_each(|words| checksum.add_words(words));
                checksum.add_words(rest);
            }
            self.checksum.append(&checksum, W * 4);
            before = Some(layer);
        }
        self.len += W * 4 * layers.len();
    }

    /// Writes numbers of two words each, which are often the same as one of the last two.
    pub fn put_longs(&mut self, words: &[u32]) {
        self.put_words(words, [8, 16]);
        for words in words.chunks(MOST_WORDS) {
            self.checksum.add_words(words);
        }
        self.len += words.len() * 4;
    }

    #[inline(never)]
    fn put_words<const D: usize>(&mut self, words: &[u32], distances: [usize; D]) {
        let distances = distances.map(Distance::new);
        let mut at = 0;
        while at < words.len() * 4 {
            let mut best = (&distances[0], 0);
            for distance in &distances {
                if distance.bytes <= at {
                    let len = repetition(words, at, distance.bytes);
                    if len > best.1 {
                        best = (distance, len);
                    }
                }
            }
            if best.1 >= MIN_MATCH {
                self.copy(best.0, best.1);
                at += best.1;
            } else {
                self.literal((words[at / 4] >> (at % 4 * 8)) as u8);
                at += 1;
            }
        }
    }

    #[inline(never)]
    fn write_bits(&mut self, value: u32, count: u32) {
        self.bits |= value << self.bit_count;
        self.bit_count += count;
        while self.bit_count >= 8 {
            self.out.u8(self.bits as u8);
            self.bits >>= 8;
            self.bit_count -= 8;
        }
    }

    fn literal(&mut self, byte: u8) {
        if byte < 144 {
            self.write_bits(huffman(0x30 + byte, 8), 8);
        } else {
            self.write_bits(huffman(byte, 8) << 1 | 1, 9);
        }
    }

    /// Repeats `len` bytes, which must be at least [`MIN_MATCH`].
    fn copy(&mut self, distance: &Distance, len: usize) {
        let mut left = len;
        while left > 0 {
            // Leaves enough for the rest to be long enough.
            let len = match left {
                0..=MAX_MATCH => left,
                _ => MAX_MATCH.min(left - MIN_MATCH),
            };
            left -= len;
            let (symbol, extra, extra_bits) = if len == MAX_MATCH {
                (28, 0, 0) // has its own symbol
            } else {
                split((len - MIN_MATCH) as u32, 2)
            };
            // The symbols for lengths start at 257.
            if symbol < 280 - 257 {
                self.write_bits(huffman(symbol as u8 + 1, 7), 7);
            } else {
                self.write_bits(huffman(0xC0 + (symbol - (280 - 257)) as u8, 8), 8);
            }
            self.write_bits(extra, extra_bits);
            self.write_bits(distance.code, distance.code_bits);
        }
    }
}

/// How far back a repetition started.
struct Distance {
    bytes: usize,
    /// This distance as it is written.
    code: u32,
    code_bits: u32,
}

impl Distance {
    fn new(bytes: usize) -> Self {
        debug_assert!((1..=32768).contains(&bytes));
        let (symbol, extra, extra_bits) = split(bytes as u32 - 1, 1);
        Self {
            bytes,
            code: huffman(symbol as u8, 5) | extra << 5,
            code_bits: 5 + extra_bits,
        }
    }
}

/// Huffman codes are written highest bit first, unlike everything else.
fn huffman(code: u8, len: u32) -> u32 {
    u32::from(code.reverse_bits()) >> (8 - len)
}

/// How many bytes from `at` on are the same as the ones `distance` earlier.
fn repetition(words: &[u32], at: usize, distance: usize) -> usize {
    let (first, skipped) = (at / 4, at % 4);
    if distance == 1 {
        let before = words[(at - 1) / 4] >> ((at - 1) % 4 * 8);
        let earlier = core::iter::repeat((before & 0xFF) * 0x0101_0101);
        equal_bytes(words[first..].iter().zip(earlier), skipped)
    } else {
        let earlier = words[first - distance / 4..].iter().copied();
        equal_bytes(words[first..].iter().zip(earlier), skipped)
    }
}

/// How many bytes in a row are the same in pairs of words, after skipping up to 3.
fn equal_bytes<'a>(pairs: impl Iterator<Item = (&'a u32, u32)>, skipped: usize) -> usize {
    let mut mask = !0 << (skipped * 8);
    let mut bytes = 0;
    for (a, b) in pairs {
        let different = (a ^ b) & mask;
        if different != 0 {
            bytes += different.trailing_zeros() as usize / 8;
            break;
        }
        bytes += 4;
        mask = !0;
    }
    bytes - skipped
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
        for &byte in pattern {
            self.literal(byte);
        }
        let left = pattern.len() * (times - 1);
        if left >= MIN_MATCH {
            self.copy(&Distance::new(pattern.len()), left);
        } else {
            for from_end in (0..left).rev() {
                self.literal(pattern[pattern.len() - 1 - from_end % pattern.len()]);
            }
        }
        self.checksum.add_repeated(pattern, times);
        self.len += pattern.len() * times;
    }
}

/// The checksum at the end of zlib data. Both sums stay below [`ADLER_MODULUS`], so the product of
/// two such numbers fits into 32 bits.
#[derive(Default)]
struct Adler32 {
    a: u32,
    b: u32,
}

fn multiply(a: u32, b: u32) -> u32 {
    a * b % ADLER_MODULUS
}

fn reduce(count: usize) -> u32 {
    (count % ADLER_MODULUS as usize) as u32
}

/// More of them at once might not fit into the sums.
const MOST_WORDS: usize = 32;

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

    /// Adds up to [`MOST_WORDS`], lowest bytes first.
    fn add_words(&mut self, words: &[u32]) {
        debug_assert!(words.len() <= MOST_WORDS);
        for word in words {
            for shift in [0, 8, 16, 24] {
                self.a += word >> shift & 0xFF;
                self.b += self.a;
            }
        }
        self.a %= ADLER_MODULUS;
        self.b %= ADLER_MODULUS;
    }

    /// Adds `len` bytes with this checksum, which must have started at 0.
    fn append(&mut self, other: &Self, len: usize) {
        self.b = (self.b + other.b + multiply(reduce(len), self.a)) % ADLER_MODULUS;
        self.a = (self.a + other.a) % ADLER_MODULUS;
    }

    /// The same as calling [`Self::add`] `times` times, but in one step.
    fn add_repeated(&mut self, pattern: &[u8], times: usize) {
        let mut once = Adler32::default();
        once.add(pattern);
        // Repeating it adds the sum of one round to `a` before each later round.
        let (even, odd) = match times % 2 {
            0 => (times, times.saturating_sub(1)),
            _ => (times - 1, times),
        };
        let earlier_rounds = multiply(reduce(even / 2), reduce(odd));
        let rounds = reduce(times);
        let growth = multiply(multiply(earlier_rounds, once.a), reduce(pattern.len()));
        let all = Self {
            a: multiply(rounds, once.a),
            b: (multiply(rounds, once.b) + growth) % ADLER_MODULUS,
        };
        self.append(&all, reduce(pattern.len()) as usize * rounds as usize);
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
        /// Layers of 128 bytes.
        Layers(&'a [u32]),
        /// Layers of 24 bytes.
        SmallLayers(&'a [u32]),
        Longs(&'a [u32]),
    }
    use Call::*;

    /// Makes `calls`, checks that the result decompresses to the same data, and returns its size.
    fn check(calls: &[Call]) -> usize {
        const HEAD: [u8; 3] = [9, 200, 9];
        const MISSING: [u8; 4] = [0, 255, 3, 200];
        let mut plain = [&HEAD[..], &MISSING].concat();
        for call in calls {
            match *call {
                Put(bytes) => plain.extend(bytes),
                Layers(words) | SmallLayers(words) | Longs(words) => {
                    plain.extend(words.iter().flat_map(|word| word.to_le_bytes()));
                }
                Repeat(pattern, times) => plain.extend(pattern.repeat(times)),
            }
        }
        let mut buffer = vec![0; plain.len() * 2 + 64];
        let mut writer = Writer::new(&mut buffer);
        let mut deflate = Deflate::new(&mut writer);
        deflate.put(&HEAD);
        deflate.leave_gap();
        for call in calls {
            match *call {
                Put(bytes) => deflate.put(bytes),
                Repeat(pattern, times) => deflate.repeat(pattern, times),
                Layers(words) => deflate.put_layers(words.as_chunks::<32>().0),
                SmallLayers(words) => deflate.put_layers(words.as_chunks::<6>().0),
                Longs(words) => deflate.put_longs(words),
            }
        }
        assert_eq!(deflate.len() + 7, plain.len());
        assert_eq!(deflate.finish(&MISSING), plain.len());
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

    /// Bytes from 0 to 3, mostly the same as one layer before.
    fn layers(layer: usize, changes: usize) -> Vec<u32> {
        let mut bytes: Vec<u8> = vec![0; layer * 48];
        for i in layer..bytes.len() {
            bytes[i] = bytes[i - layer];
            if i * 7919 % changes < 3 {
                bytes[i] = (i * 31 % 4) as u8;
            }
        }
        let words = bytes.as_chunks().0.iter();
        words.map(|&word| u32::from_le_bytes(word)).collect()
    }

    #[test]
    fn layers_with_few_differences() {
        for changes in [7, 100, 300, 1000, 5000] {
            let (large, small) = (layers(128, changes), layers(24, changes));
            let size = check(&[Put(b"head"), Layers(&large), Put(b"tail")]);
            if changes >= 1000 {
                assert!(size < 400, "{size} bytes with {changes}");
            }
            check(&[Layers(&large), Repeat(b"abc", 3), SmallLayers(&small)]);
            check(&[SmallLayers(&small), Layers(&large)]);
            check(&[Longs(&small), Put(b"tail"), Longs(&large)]);
        }
    }

    #[test]
    fn equal_layers() {
        let rows: Vec<u32> = (0..32).map(|i| 0x0302_0100 + i % 2 * 77).collect();
        let mixed: Vec<u32> = (0..32u32)
            .map(|i| (i * i).wrapping_mul(0x0123_4567))
            .collect();
        let almost: Vec<u32> = (0..32).map(|i| u32::from(i == 0)).collect();
        let first_row: Vec<u32> = (0..32).map(|i| u32::from(i > 1) * 0x0506_0708).collect();
        let kinds = [&[0; 32], &rows[..], &mixed, &almost, &first_row];
        for a in kinds {
            for b in kinds {
                for times in [1, 2, 3, 16, 40] {
                    let data = [a.repeat(times), b.repeat(times), a.repeat(2)].concat();
                    let size = check(&[Put(&[9, 0]), Layers(&data), Put(&[0, 8, 0])]);
                    let limit = 3 * 150 + 2 * times + 30;
                    assert!(size < limit, "{size} bytes, {times} times");
                    check(&[Layers(&data), Layers(&data)]);
                }
            }
        }
    }
}

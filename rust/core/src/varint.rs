//! VarInt: the variable-length integer used throughout the Minecraft protocol.
//!
//! Each byte carries 7 bits, lowest first. The top bit says another byte follows.

/// The longest encoding of a 32-bit VarInt, in bytes.
pub const MAX_LEN: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// The data ends before the VarInt does. Try again once more has arrived.
    Incomplete,
    /// More than [`MAX_LEN`] bytes: the data is invalid.
    TooLong,
}

/// Number of bytes needed to encode `value`.
pub const fn len(value: i32) -> usize {
    let bits = 32 - (value as u32 | 1).leading_zeros() as usize;
    bits.div_ceil(7)
}

/// Encodes `value` at the start of `out` and returns the number of bytes used.
///
/// # Panics
///
/// Panics if `out` is shorter than [`len`]`(value)`.
pub fn write(value: i32, out: &mut [u8]) -> usize {
    let mut rest = value as u32;
    let mut i = 0;
    while rest >= 0x80 {
        out[i] = rest as u8 | 0x80;
        rest >>= 7;
        i += 1;
    }
    out[i] = rest as u8;
    i + 1
}

/// Decodes a VarInt at the start of `data` and returns it with the bytes used.
pub fn read(data: &[u8]) -> Result<(i32, usize), ReadError> {
    let mut value = 0u32;
    for (i, &byte) in data.iter().take(MAX_LEN).enumerate() {
        value |= u32::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok((value as i32, i + 1));
        }
    }
    Err(if data.len() < MAX_LEN {
        ReadError::Incomplete
    } else {
        ReadError::TooLong
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values and encodings from the protocol documentation.
    const KNOWN: &[(i32, &[u8])] = &[
        (0, &[0x00]),
        (1, &[0x01]),
        (127, &[0x7F]),
        (128, &[0x80, 0x01]),
        (255, &[0xFF, 0x01]),
        (25565, &[0xDD, 0xC7, 0x01]),
        (2097151, &[0xFF, 0xFF, 0x7F]),
        (i32::MAX, &[0xFF, 0xFF, 0xFF, 0xFF, 0x07]),
        (-1, &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
        (i32::MIN, &[0x80, 0x80, 0x80, 0x80, 0x08]),
    ];

    #[test]
    fn known_values() {
        for &(value, bytes) in KNOWN {
            let mut out = [0; MAX_LEN];
            let n = write(value, &mut out);
            assert_eq!(&out[..n], bytes, "encoding {value}");
            assert_eq!(len(value), n, "length of {value}");
            assert_eq!(read(bytes), Ok((value, n)), "decoding {value}");
        }
    }

    #[test]
    fn round_trip_around_every_power_of_two() {
        for shift in 0..32 {
            for offset in [-1, 0, 1] {
                let value = (1u32 << shift).wrapping_add_signed(offset) as i32;
                let mut out = [0; MAX_LEN];
                let n = write(value, &mut out);
                assert_eq!(n, len(value));
                assert_eq!(read(&out[..n]), Ok((value, n)));
            }
        }
    }

    #[test]
    fn ignores_bytes_after_the_value() {
        assert_eq!(read(&[0x80, 0x01, 0xFF]), Ok((128, 2)));
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(read(&[]), Err(ReadError::Incomplete));
        assert_eq!(read(&[0x80, 0x80]), Err(ReadError::Incomplete));
        assert_eq!(read(&[0x80; 5]), Err(ReadError::TooLong));
        assert_eq!(read(&[0xFF; 9]), Err(ReadError::TooLong));
    }
}

//! CRC-32, the checksum that protects updates of the firmware.

/// For half a byte at a time. The usual tables are faster, but take 16 KB.
const TABLE: [u32; 16] = {
    let mut table = [0; 16];
    let mut i = 0;
    while i < 16 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 4 {
            crc = crc >> 1 ^ if crc & 1 != 0 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// The checksum of data that may come in several parts. `before` is the one of all parts before
/// this one, and 0 for the first.
pub fn crc32(before: u32, data: &[u8]) -> u32 {
    let half = |crc: u32| crc >> 4 ^ TABLE[(crc & 15) as usize];
    !(data.iter()).fold(!before, |crc, &byte| half(half(crc ^ u32::from(byte))))
}

#[cfg(test)]
mod tests {
    use super::crc32;

    #[test]
    fn it_is_the_usual_checksum() {
        assert_eq!(crc32(0, b""), 0);
        assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(0, &[0; 32]), 0x190A_55AD);
        let text = b"The quick brown fox jumps over the lazy dog";
        assert_eq!(crc32(0, text), 0x414F_A339);
        for i in 0..text.len() {
            assert_eq!(crc32(crc32(0, &text[..i]), &text[i..]), 0x414F_A339);
        }
    }
}

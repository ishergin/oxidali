const CRC16_REFLECTED: u16 = 0xA001;
const CRC32_REFLECTED: u32 = 0xEDB8_8320;

pub const CRC16_SEED: u16 = 0xFFFF;

// IEC 62386-105 Annex B
#[must_use]
pub fn crc16_step(crc: u16, byte: u8) -> u16 {
    (0..8).fold(crc ^ u16::from(byte), |crc, _| {
        (crc >> 1) ^ if crc & 1 == 1 { CRC16_REFLECTED } else { 0 }
    })
}

#[must_use]
pub fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(CRC16_SEED, |crc, &byte| crc16_step(crc, byte))
}

#[must_use]
pub fn crc32(words: &[u32]) -> u32 {
    !words.iter().fold(u32::MAX, |crc, &word| {
        (0..32).fold(crc ^ word, |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { CRC32_REFLECTED } else { 0 }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_matches_both_vectors_of_the_standard() {
        assert_eq!(crc16(&[0x1A, 0x2B, 0x3C, 0x4D]), 0x01A6);
        assert_eq!(crc16(&[0x12, 0x34, 0x56, 0x78]), 0x107B);
    }

    #[test]
    fn crc32_is_the_common_one_over_little_endian_words() {
        let words = [u32::from_le_bytes(*b"1234"), u32::from_le_bytes(*b"5678")];
        assert_eq!(crc32(&words), 0x9AE0_DAAF);
    }
}

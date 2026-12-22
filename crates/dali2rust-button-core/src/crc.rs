const CRC32_REFLECTED: u32 = 0xEDB8_8320;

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
    fn crc32_is_the_common_one_over_little_endian_words() {
        let words = [u32::from_le_bytes(*b"1234"), u32::from_le_bytes(*b"5678")];
        assert_eq!(crc32(&words), 0x9AE0_DAAF);
    }
}

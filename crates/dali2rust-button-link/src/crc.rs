const CRC32_REFLECTED: u32 = 0xEDB8_8320;

#[must_use]
pub fn crc32_of(words: impl Iterator<Item = u32>) -> u32 {
    !words.fold(u32::MAX, |crc, word| {
        (0..32).fold(crc ^ word, |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { CRC32_REFLECTED } else { 0 }
        })
    })
}

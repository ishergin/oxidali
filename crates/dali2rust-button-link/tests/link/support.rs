#[must_use]
pub fn frame_high(offset: u32, word: u32, bits: u32, half: u32) -> bool {
    if offset >= (bits + 1) * 2 * half {
        return true;
    }
    slot_high(offset / half, word, bits)
}

#[must_use]
pub fn slot_high(slot: u32, word: u32, bits: u32) -> bool {
    if slot >= 2 * (bits + 1) {
        return true;
    }
    let one = slot < 2 || word >> (bits - slot / 2) & 1 == 1;
    one == (slot % 2 != 0)
}

use super::frame::ForwardFrame32;

const DATA_BYTES_PER_FRAME: usize = 3;

// IEC 62386-105 Table 4
pub const BLOCK_BYTES_MAX: usize = 145;
pub const BLOCK_NUMBER_MAX: u32 = 0x00FF_FFFF;

pub trait FirmwareBlockReadPort: Send + Sync {
    fn read_block(&self, registry_adapter_id: u8, block: u32, out: &mut [u8; BLOCK_BYTES_MAX]) -> Option<usize>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoFirmwareBlocks;

impl FirmwareBlockReadPort for NoFirmwareBlocks {
    fn read_block(&self, _registry_adapter_id: u8, _block: u32, _out: &mut [u8; BLOCK_BYTES_MAX]) -> Option<usize> {
        None
    }
}

#[must_use]
pub const fn block_data_frames(bytes: &[u8]) -> usize {
    bytes.len().div_ceil(DATA_BYTES_PER_FRAME)
}

#[must_use]
pub fn block_data_frame(bytes: &[u8], index: usize) -> Option<ForwardFrame32> {
    let chunk = bytes.chunks(DATA_BYTES_PER_FRAME).nth(index)?;
    let mut data = [0; DATA_BYTES_PER_FRAME];
    for (slot, byte) in data.iter_mut().zip(chunk) {
        *slot = *byte;
    }
    Some(ForwardFrame32::block_data(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_block_takes_forty_nine_frames_and_the_last_is_padded() {
        let bytes: Vec<u8> = (0..BLOCK_BYTES_MAX as u8).collect();
        assert_eq!(block_data_frames(&bytes), 49);
        assert_eq!(block_data_frame(&bytes, 0).map(ForwardFrame32::as_bytes), Some([0xBD, 0, 1, 2]));
        assert_eq!(block_data_frame(&bytes, 48).map(ForwardFrame32::as_bytes), Some([0xBD, 144, 0, 0]));
        assert_eq!(block_data_frame(&bytes, 49), None);
    }
}

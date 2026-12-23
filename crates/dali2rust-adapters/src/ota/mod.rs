pub mod host;

#[cfg(target_os = "espidf")]
pub mod esp_idf;

use std::sync::Arc;

use dali2rust_platform::firmware::{FirmwareError, FirmwareImageSource, FirmwareSink, FirmwareUpdatePort};

#[derive(Clone)]
pub struct FirmwareUpdatePorts {
    pub port: Arc<dyn FirmwareUpdatePort>,
    pub source: Arc<dyn FirmwareImageSource>,
}

impl FirmwareUpdatePorts {
    #[cfg(target_os = "espidf")]
    pub fn esp() -> Self {
        Self {
            port: Arc::new(esp_idf::EspFirmwarePort::default()),
            source: Arc::new(esp_idf::EspImageSource),
        }
    }

    pub fn host() -> Self {
        Self {
            port: Arc::new(host::SimFirmwarePort::default()),
            source: Arc::new(host::HostImageSource),
        }
    }
}

const READ_CHUNK_BYTES: usize = 8 * 1024;

fn content_length(raw: &str) -> Result<u32, FirmwareError> {
    let digits = raw.trim();
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(FirmwareError::Fetch);
    }
    digits.parse().map_err(|_| FirmwareError::Fetch)
}

fn stream_image<E>(
    sink: &mut dyn FirmwareSink,
    total: Option<u32>,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, E>,
) -> Result<(), FirmwareError> {
    sink.total(total)?;
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(READ_CHUNK_BYTES).map_err(|_| FirmwareError::NoMemory)?;
    buffer.resize(READ_CHUNK_BYTES, 0);
    loop {
        let count = read(&mut buffer).map_err(|_| FirmwareError::Fetch)?;
        if count == 0 {
            return Ok(());
        }
        sink.chunk(&buffer[..count])?;
    }
}

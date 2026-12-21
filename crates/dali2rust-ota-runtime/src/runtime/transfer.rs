use std::time::Instant;

use dali2rust_platform::firmware::{
    FirmwareError, FirmwareImageSource, FirmwareSink, FirmwareUpdatePort,
};

use super::state::{OtaPhase, OtaState};

pub(super) fn run(
    port: &dyn FirmwareUpdatePort,
    source: &dyn FirmwareImageSource,
    state: &OtaState,
    url: &str,
    deadline: Instant,
) -> Result<u32, FirmwareError> {
    let mut sink = SlotSink { port, state, deadline, total: None, written: 0, open: false };
    source.fetch(url, &mut sink)?;
    sink.finish()
}

struct SlotSink<'a> {
    port: &'a dyn FirmwareUpdatePort,
    state: &'a OtaState,
    deadline: Instant,
    total: Option<u32>,
    written: u32,
    open: bool,
}

impl SlotSink<'_> {
    fn check_deadline(&self) -> Result<(), FirmwareError> {
        if Instant::now() >= self.deadline {
            return Err(FirmwareError::Cancelled);
        }
        Ok(())
    }

    fn finish(mut self) -> Result<u32, FirmwareError> {
        self.check_deadline()?;
        if self.written == 0 || self.total.is_some_and(|bytes| self.written != bytes) {
            return Err(FirmwareError::Fetch);
        }
        self.state.set_phase(OtaPhase::Finishing);
        self.port.finish()?;
        self.open = false;
        Ok(self.written)
    }
}

impl Drop for SlotSink<'_> {
    fn drop(&mut self) {
        if self.open {
            self.port.abort();
        }
    }
}

impl FirmwareSink for SlotSink<'_> {
    fn total(&mut self, bytes: Option<u32>) -> Result<(), FirmwareError> {
        self.check_deadline()?;
        if self.open || bytes == Some(0) {
            return Err(FirmwareError::Fetch);
        }
        self.total = bytes;
        self.state.set_total(bytes.unwrap_or_default());
        Ok(())
    }

    fn chunk(&mut self, data: &[u8]) -> Result<(), FirmwareError> {
        self.check_deadline()?;
        if data.is_empty() {
            return Ok(());
        }
        let count = u32::try_from(data.len()).map_err(|_| FirmwareError::Fetch)?;
        let next = self.written.checked_add(count).ok_or(FirmwareError::Fetch)?;
        if self.total.is_some_and(|total| next > total) {
            return Err(FirmwareError::Fetch);
        }
        if !self.open {
            self.port.begin(self.total)?;
            self.open = true;
        }
        self.port.write(data)?;
        self.written = next;
        self.state.add_downloaded(count);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use dali2rust_platform::firmware::FirmwareSlot;

    use super::super::ota_worker::DOWNLOAD_BUDGET;

    use super::*;

    const CHUNK: [u8; 4] = [1, 2, 3, 4];
    const ENOUGH_CHUNKS: u32 = 1_000;

    #[derive(Default)]
    struct CountingPort {
        begins: AtomicU32,
        writes: AtomicU32,
        finishes: AtomicU32,
        aborts: AtomicU32,
    }

    impl FirmwareUpdatePort for CountingPort {
        fn slot(&self) -> FirmwareSlot {
            FirmwareSlot::new("test", false, true)
        }
        fn begin(&self, _total_bytes: Option<u32>) -> Result<(), FirmwareError> {
            self.begins.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn write(&self, _chunk: &[u8]) -> Result<(), FirmwareError> {
            self.writes.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn finish(&self) -> Result<(), FirmwareError> {
            self.finishes.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn abort(&self) {
            self.aborts.fetch_add(1, Ordering::Relaxed);
        }
        fn mark_valid(&self) -> Result<(), FirmwareError> {
            Ok(())
        }
        fn reboot(&self) {}
    }

    struct TricklingSource;

    impl FirmwareImageSource for TricklingSource {
        fn fetch(&self, _url: &str, sink: &mut dyn FirmwareSink) -> Result<(), FirmwareError> {
            sink.total(None)?;
            for _ in 0..ENOUGH_CHUNKS {
                sink.chunk(&CHUNK)?;
            }
            Ok(())
        }
    }

    #[test]
    fn a_download_past_its_budget_is_given_up() {
        let port = CountingPort::default();
        let state = OtaState::default();
        let outcome = run(&port, &TricklingSource, &state, "http://peer/fw.bin", Instant::now());
        assert_eq!(outcome, Err(FirmwareError::Cancelled));
        assert_eq!(port.writes.load(Ordering::Relaxed), 0, "nothing is written after the budget ran out");
    }

    #[test]
    fn a_download_within_its_budget_is_written_whole() {
        let port = CountingPort::default();
        let state = OtaState::default();
        let outcome = run(&port, &TricklingSource, &state, "http://peer/fw.bin", Instant::now() + DOWNLOAD_BUDGET);
        assert_eq!(outcome, Ok(ENOUGH_CHUNKS * CHUNK.len() as u32));
        assert_eq!(port.writes.load(Ordering::Relaxed), ENOUGH_CHUNKS);
    }

    struct Response(Option<u32>, &'static [u8]);

    impl FirmwareImageSource for Response {
        fn fetch(&self, _url: &str, sink: &mut dyn FirmwareSink) -> Result<(), FirmwareError> {
            sink.total(self.0)?;
            sink.chunk(self.1)
        }
    }

    #[test]
    fn only_complete_nonempty_transfers_select_a_slot() {
        for (total, body, starts, aborts, finishes) in [
            (Some(0), &[][..], 0, 0, 0),
            (None, &[][..], 0, 0, 0),
            (Some(3), &CHUNK, 0, 0, 0),
            (Some(5), &CHUNK, 1, 1, 0),
            (Some(4), &CHUNK, 1, 0, 1),
            (None, &CHUNK, 1, 0, 1),
        ] {
            let port = CountingPort::default();
            let state = OtaState::default();
            let source = Response(total, body);
            let result = run(&port, &source, &state, "http://peer/fw", Instant::now() + DOWNLOAD_BUDGET);
            assert_eq!(result, if finishes == 1 { Ok(4) } else { Err(FirmwareError::Fetch) });
            assert_eq!(port.begins.load(Ordering::Relaxed), starts);
            assert_eq!(port.aborts.load(Ordering::Relaxed), aborts);
            assert_eq!(port.finishes.load(Ordering::Relaxed), finishes);
        }
    }
}

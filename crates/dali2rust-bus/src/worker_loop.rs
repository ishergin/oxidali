use std::sync::mpsc::{RecvError, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::ConfirmationEnvelope;

use crate::{BusFrame, BusSubscriberRx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerTurn {
    Handled,
    Idle,
    Disconnected,
}

pub fn recv_then_drain(
    rx: &BusSubscriberRx,
    timeout: Duration,
    on_frame: impl FnMut(BusFrame),
) -> WorkerTurn {
    match rx.recv_timeout(timeout) {
        Ok(frame) => {
            drain_after(rx, frame, on_frame);
            WorkerTurn::Handled
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => WorkerTurn::Idle,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => WorkerTurn::Disconnected,
    }
}

pub fn wait_then_drain(
    rx: &BusSubscriberRx,
    on_frame: impl FnMut(BusFrame),
) -> Result<(), RecvError> {
    drain_after(rx, rx.recv()?, on_frame);
    Ok(())
}

fn drain_after(rx: &BusSubscriberRx, first: BusFrame, mut on_frame: impl FnMut(BusFrame)) {
    on_frame(first);
    while let Ok(frame) = rx.try_recv() {
        on_frame(frame);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Awaited<T> {
    Found(T),
    TimedOut,
    Disconnected,
}

pub fn await_frame<T>(
    deadline: Instant,
    slice: Duration,
    mut recv: impl FnMut(Duration) -> Result<BusFrame, RecvTimeoutError>,
    mut select: impl FnMut(&BusFrame) -> Option<T>,
) -> Awaited<T> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Awaited::TimedOut;
        }
        match recv(remaining.min(slice)) {
            Ok(frame) => {
                if let Some(found) = select(&frame) {
                    return Awaited::Found(found);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Awaited::Disconnected,
        }
    }
}

pub fn await_confirmation(
    correlation_id: u64,
    deadline: Instant,
    slice: Duration,
    recv: impl FnMut(Duration) -> Result<BusFrame, RecvTimeoutError>,
) -> Awaited<Arc<ConfirmationEnvelope>> {
    await_frame(deadline, slice, recv, |frame| confirmation_of(frame, correlation_id))
}

pub fn confirmation_of(frame: &BusFrame, correlation_id: u64) -> Option<Arc<ConfirmationEnvelope>> {
    match frame {
        BusFrame::Confirmation(confirmation) if confirmation.meta.correlation_id == correlation_id => {
            Some(Arc::clone(confirmation))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use dali2rust_contracts::bus::{build_confirmation_envelope, command_envelope};
    use dali2rust_contracts::msg::{BusCommandPayload, DaliCommandPayload, DeliveryStatus};

    use super::*;

    const MINE: u64 = 7;
    const OTHER: u64 = 8;
    const SLICE: Duration = Duration::from_millis(5);
    const SHORT_DEADLINE: Duration = Duration::from_millis(30);
    const LONG_DEADLINE: Duration = Duration::from_secs(5);

    fn confirmation(correlation_id: u64) -> BusFrame {
        BusFrame::confirmation(build_confirmation_envelope(correlation_id, DeliveryStatus::Ok, 0, 0))
    }

    fn frame(command: u8) -> BusFrame {
        BusFrame::command(command_envelope(0, 1, 0, None, DaliCommandPayload {
            wire_address: 1,
            command,
            repeat_count: 1,
            raw_mode: false,
            raw_expects_backward: false,
        }))
    }

    fn command_of(frame: &BusFrame) -> u8 {
        let BusFrame::Command(env) = frame else {
            panic!("a command frame");
        };
        let BusCommandPayload::DaliCommandPayload(body) = &env.payload else {
            panic!("a DALI command payload");
        };
        body.command
    }

    #[test]
    fn a_wait_hands_over_every_queued_frame_in_one_turn() {
        let (tx, rx) = mpsc::channel();
        tx.send(frame(1)).unwrap();
        tx.send(frame(2)).unwrap();
        let mut seen = Vec::new();
        wait_then_drain(&rx, |frame| seen.push(command_of(&frame))).expect("frames were queued");
        assert_eq!(seen, [1, 2]);
    }

    #[test]
    fn a_wait_returns_with_the_frame_another_thread_sends() {
        let (tx, rx) = mpsc::channel();
        let sender = thread::spawn(move || tx.send(frame(7)).unwrap());
        let mut seen = Vec::new();
        wait_then_drain(&rx, |frame| seen.push(command_of(&frame))).expect("a frame was sent");
        sender.join().unwrap();
        assert_eq!(seen, [7]);
    }

    #[test]
    fn a_wait_ends_when_the_bus_is_gone() {
        let (tx, rx) = mpsc::channel::<BusFrame>();
        drop(tx);
        assert_eq!(wait_then_drain(&rx, |_| panic!("no frame was sent")), Err(RecvError));
    }

    #[test]
    fn a_confirmation_wait_passes_over_frames_that_are_not_its_own() {
        let (tx, rx) = mpsc::channel();
        for frame in [frame(1), confirmation(OTHER), confirmation(MINE)] {
            tx.send(frame).unwrap();
        }
        let deadline = Instant::now() + LONG_DEADLINE;
        let awaited = await_confirmation(MINE, deadline, SLICE, |slice| rx.recv_timeout(slice));
        let Awaited::Found(found) = awaited else {
            panic!("its own confirmation was queued: {awaited:?}");
        };
        assert_eq!(found.meta.correlation_id, MINE);
        assert!(rx.try_recv().is_err(), "nothing after its own confirmation was taken");
    }

    #[test]
    fn a_confirmation_wait_ends_at_its_deadline_in_slices_no_longer_than_asked() {
        let (_tx, rx) = mpsc::channel::<BusFrame>();
        let mut slices = Vec::new();
        let started = Instant::now();
        let awaited = await_confirmation(MINE, started + SHORT_DEADLINE, SLICE, |slice| {
            slices.push(slice);
            rx.recv_timeout(slice)
        });
        assert_eq!(awaited, Awaited::TimedOut);
        assert!(started.elapsed() >= SHORT_DEADLINE);
        assert!(slices.len() > 1, "the wait came back between slices: {slices:?}");
        assert!(slices.iter().all(|slice| *slice <= SLICE), "{slices:?}");
    }

    #[test]
    fn a_confirmation_wait_past_its_deadline_receives_nothing() {
        let (tx, rx) = mpsc::channel();
        tx.send(confirmation(MINE)).unwrap();
        let awaited = await_confirmation(MINE, Instant::now(), SLICE, |slice| rx.recv_timeout(slice));
        assert_eq!(awaited, Awaited::TimedOut);
        assert!(rx.try_recv().is_ok(), "an expired wait leaves the inbox alone");
    }

    #[test]
    fn a_confirmation_wait_ends_when_the_bus_is_gone() {
        let (tx, rx) = mpsc::channel::<BusFrame>();
        drop(tx);
        let deadline = Instant::now() + LONG_DEADLINE;
        let awaited = await_confirmation(MINE, deadline, SLICE, |slice| rx.recv_timeout(slice));
        assert_eq!(awaited, Awaited::Disconnected);
    }

    #[test]
    fn a_frame_wait_hands_back_what_its_selector_picked() {
        let (tx, rx) = mpsc::channel();
        for command in [1, 2, 3] {
            tx.send(frame(command)).unwrap();
        }
        let deadline = Instant::now() + LONG_DEADLINE;
        let picked = await_frame(deadline, SLICE, |slice| rx.recv_timeout(slice), |frame| {
            Some(command_of(frame)).filter(|command| *command > 1)
        });
        assert_eq!(picked, Awaited::Found(2));
    }
}

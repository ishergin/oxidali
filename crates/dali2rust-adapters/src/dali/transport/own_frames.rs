use std::collections::VecDeque;

use dali2rust_platform::dali::ObservedItem;

pub const OWN_FRAME_QUEUE_CAPACITY: usize = 8;
const HALF_SEQUENCE_SPACE: u32 = 1 << 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnNotice {
    Frame(u16),
    Garbled,
}

impl OwnNotice {
    const fn item(self) -> ObservedItem {
        match self {
            Self::Frame(frame) => ObservedItem::OwnForward16(frame.to_be_bytes()),
            Self::Garbled => ObservedItem::FrameUnseen,
        }
    }
}

#[derive(Debug)]
pub struct OwnFrameQueue {
    pending: VecDeque<(u32, OwnNotice)>,
    overflowed: bool,
    through: u32,
}

impl Default for OwnFrameQueue {
    fn default() -> Self {
        Self { pending: VecDeque::with_capacity(OWN_FRAME_QUEUE_CAPACITY), overflowed: false, through: 0 }
    }
}

const fn not_after(seq: u32, bound: u32) -> bool {
    bound.wrapping_sub(seq) < HALF_SEQUENCE_SPACE
}

impl OwnFrameQueue {
    pub fn note(&mut self, after_capture: u32, notice: OwnNotice) {
        let late = after_capture != self.through && not_after(after_capture, self.through);
        let notice = if late { OwnNotice::Garbled } else { notice };
        let at = if late { self.through } else { after_capture };
        if self.pending.len() == OWN_FRAME_QUEUE_CAPACITY {
            self.pending.pop_front();
            self.overflowed = true;
        }
        self.pending.push_back((at, notice));
    }

    pub fn take_through(&mut self, capture: u32, mut emit: impl FnMut(ObservedItem)) {
        self.through = capture;
        if std::mem::take(&mut self.overflowed) {
            emit(ObservedItem::FrameUnseen);
        }
        while let Some(&(seq, notice)) = self.pending.front() {
            if !not_after(seq, capture) {
                return;
            }
            self.pending.pop_front();
            emit(notice.item());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(queue: &mut OwnFrameQueue, capture: u32) -> Vec<ObservedItem> {
        let mut items = Vec::new();
        queue.take_through(capture, |item| items.push(item));
        items
    }

    const DTR0_FA: u16 = 0xA3FA;

    #[test]
    fn an_own_frame_goes_after_the_capture_it_followed_and_before_the_next() {
        let mut queue = OwnFrameQueue::default();
        queue.note(5, OwnNotice::Frame(DTR0_FA));
        assert!(taken(&mut queue, 4).is_empty(), "capture 5 is still on its way");
        assert_eq!(taken(&mut queue, 5), [ObservedItem::OwnForward16([0xA3, 0xFA])]);
        assert!(taken(&mut queue, 6).is_empty());
    }

    #[test]
    fn an_own_frame_noted_after_later_captures_went_out_is_a_frame_nobody_can_place() {
        let mut queue = OwnFrameQueue::default();
        assert!(taken(&mut queue, 7).is_empty());
        queue.note(6, OwnNotice::Frame(DTR0_FA));
        assert_eq!(taken(&mut queue, 7), [ObservedItem::FrameUnseen]);
        queue.note(7, OwnNotice::Frame(DTR0_FA));
        assert_eq!(taken(&mut queue, 7), [ObservedItem::OwnForward16([0xA3, 0xFA])], "no capture after it went out yet");
    }

    #[test]
    fn a_full_queue_drops_its_oldest_frame_and_says_so_first() {
        let mut queue = OwnFrameQueue::default();
        for frame in 0..=OWN_FRAME_QUEUE_CAPACITY as u16 {
            queue.note(1, OwnNotice::Frame(frame));
        }
        let items = taken(&mut queue, 1);
        assert_eq!(items.len(), OWN_FRAME_QUEUE_CAPACITY + 1);
        assert_eq!(items[0], ObservedItem::FrameUnseen);
        assert_eq!(items[1], ObservedItem::OwnForward16(1u16.to_be_bytes()));
    }

    #[test]
    fn a_garbled_own_frame_and_the_sequence_wrap_keep_their_place() {
        let mut queue = OwnFrameQueue::default();
        assert!(taken(&mut queue, u32::MAX).is_empty());
        queue.note(u32::MAX, OwnNotice::Garbled);
        queue.note(0, OwnNotice::Frame(DTR0_FA));
        assert_eq!(taken(&mut queue, u32::MAX), [ObservedItem::FrameUnseen]);
        assert_eq!(taken(&mut queue, 0), [ObservedItem::OwnForward16([0xA3, 0xFA])]);
    }
}

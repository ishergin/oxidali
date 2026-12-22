use std::collections::VecDeque;

use dali2rust_platform::dali::ObservedItem;

use super::bus_unit_wire::frames_of_ours_between;

pub const OWN_FRAME_QUEUE_CAPACITY: usize = 8;
const HALF_SEQUENCE_SPACE: u32 = 1 << 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnFrame {
    Forward16(u16),
    Forward24,
    Forward32,
}

impl OwnFrame {
    const fn item(self) -> ObservedItem {
        match self {
            Self::Forward16(frame) => ObservedItem::OwnForward16(frame.to_be_bytes()),
            Self::Forward24 => ObservedItem::OwnForward24,
            Self::Forward32 => ObservedItem::OwnForward32,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CaptureMark {
    pub sniff_seq: u32,
    pub epoch: u8,
    pub forward_length: bool,
    pub after_gap: bool,
}

#[derive(Debug)]
pub struct OwnFrameQueue {
    pending: VecDeque<(u32, OwnFrame)>,
    passed: u32,
    last_epoch: Option<u8>,
    handed_since_capture: u8,
}

impl Default for OwnFrameQueue {
    fn default() -> Self {
        Self {
            pending: VecDeque::with_capacity(OWN_FRAME_QUEUE_CAPACITY),
            passed: 0,
            last_epoch: None,
            handed_since_capture: 0,
        }
    }
}

const fn not_after(seq: u32, bound: u32) -> bool {
    bound.wrapping_sub(seq) < HALF_SEQUENCE_SPACE
}

impl OwnFrameQueue {
    pub fn note(&mut self, after_capture: u32, frame: OwnFrame) {
        let place_passed = after_capture != self.passed && not_after(after_capture, self.passed);
        if !place_passed && self.pending.len() < OWN_FRAME_QUEUE_CAPACITY {
            self.pending.push_back((after_capture, frame));
        }
    }

    pub fn hand_over_rest(&mut self, mut emit: impl FnMut(ObservedItem)) {
        self.hand_over_through(self.passed, &mut emit);
    }

    pub fn before_capture(&mut self, mark: CaptureMark, mut emit: impl FnMut(ObservedItem)) {
        let ours = self.last_epoch.map(|last| frames_of_ours_between(Some(last), mark.epoch, mark.forward_length));
        self.last_epoch = Some(mark.epoch);
        self.hand_over_through(mark.sniff_seq.wrapping_sub(1), &mut emit);
        if mark.after_gap || ours != Some(self.handed_since_capture) {
            emit(ObservedItem::FrameUnseen);
        }
        self.handed_since_capture = 0;
        self.passed = mark.sniff_seq;
    }

    fn hand_over_through(&mut self, capture: u32, emit: &mut impl FnMut(ObservedItem)) {
        while let Some(&(seq, frame)) = self.pending.front() {
            if !not_after(seq, capture) {
                return;
            }
            self.pending.pop_front();
            self.handed_since_capture = self.handed_since_capture.wrapping_add(1);
            emit(frame.item());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DTR0_FA: u16 = 0xA3FA;
    const DTR0_ITEM: ObservedItem = ObservedItem::OwnForward16([0xA3, 0xFA]);

    fn capture(sniff_seq: u32, epoch: u8) -> CaptureMark {
        CaptureMark { sniff_seq, epoch, forward_length: true, after_gap: false }
    }

    fn before(queue: &mut OwnFrameQueue, mark: CaptureMark) -> Vec<ObservedItem> {
        let mut items = Vec::new();
        queue.before_capture(mark, |item| items.push(item));
        items
    }

    fn rest(queue: &mut OwnFrameQueue) -> Vec<ObservedItem> {
        let mut items = Vec::new();
        queue.hand_over_rest(|item| items.push(item));
        items
    }

    #[test]
    fn an_own_frame_goes_after_the_capture_it_followed_and_before_the_next() {
        let mut queue = OwnFrameQueue::default();
        assert_eq!(before(&mut queue, capture(5, 1)), [ObservedItem::FrameUnseen], "nothing counted before it");
        queue.note(5, OwnFrame::Forward16(DTR0_FA));
        assert_eq!(rest(&mut queue), [DTR0_ITEM]);
        assert!(before(&mut queue, capture(6, 3)).is_empty(), "the frame the epoch counts went over");
        queue.note(6, OwnFrame::Forward16(DTR0_FA));
        queue.note(6, OwnFrame::Forward24);
        assert_eq!(before(&mut queue, capture(7, 6)), [DTR0_ITEM, ObservedItem::OwnForward24]);
    }

    fn counting(first_capture: u32, epoch: u8) -> OwnFrameQueue {
        let mut queue = OwnFrameQueue::default();
        assert_eq!(before(&mut queue, capture(first_capture, epoch)), [ObservedItem::FrameUnseen]);
        queue
    }

    #[test]
    fn a_frame_of_ours_the_worker_has_not_noted_yet_is_a_frame_nobody_can_place() {
        let mut queue = counting(1, 1);
        assert_eq!(before(&mut queue, capture(2, 3)), [ObservedItem::FrameUnseen], "a frame of ours started before capture 2");
        queue.note(1, OwnFrame::Forward16(DTR0_FA));
        assert!(rest(&mut queue).is_empty(), "its place is behind capture 2 now");
        assert!(before(&mut queue, capture(3, 4)).is_empty());
        queue.note(3, OwnFrame::Forward16(DTR0_FA));
        assert_eq!(rest(&mut queue), [DTR0_ITEM]);
        assert!(before(&mut queue, capture(4, 6)).is_empty());
        assert_eq!(before(&mut queue, capture(5, 8)), [ObservedItem::FrameUnseen], "each capture counts its own");
    }

    #[test]
    fn a_capture_after_a_gap_takes_the_frames_of_ours_first_and_then_the_lost_ones() {
        let mut queue = counting(1, 1);
        queue.note(1, OwnFrame::Forward16(DTR0_FA));
        queue.note(3, OwnFrame::Forward24);
        let lost_backward_captures_keep_the_epoch = 1 + 2 + 1;
        let mark = CaptureMark { after_gap: true, ..capture(4, lost_backward_captures_keep_the_epoch) };
        assert_eq!(before(&mut queue, mark), [DTR0_ITEM, ObservedItem::OwnForward24, ObservedItem::FrameUnseen]);
    }

    #[test]
    fn the_count_of_frames_of_ours_wraps_with_the_epoch() {
        let mut queue = counting(1, 1);
        let reported = 300u16;
        for _ in 0..reported {
            queue.note(1, OwnFrame::Forward16(DTR0_FA));
            assert_eq!(rest(&mut queue), [DTR0_ITEM]);
        }
        let epoch = 1u8.wrapping_add(1).wrapping_add(reported as u8);
        assert!(before(&mut queue, capture(2, epoch)).is_empty());
        let epoch_with_one_unreported = epoch.wrapping_add(1).wrapping_add(reported as u8).wrapping_add(1);
        for _ in 0..reported {
            queue.note(2, OwnFrame::Forward16(DTR0_FA));
            assert_eq!(rest(&mut queue), [DTR0_ITEM]);
        }
        assert_eq!(before(&mut queue, capture(3, epoch_with_one_unreported)), [ObservedItem::FrameUnseen]);
    }

    #[test]
    fn a_backward_capture_carries_the_epoch_and_a_full_queue_drops_the_newest() {
        let mut queue = counting(1, 1);
        for frame in 0..=OWN_FRAME_QUEUE_CAPACITY as u16 {
            queue.note(1, OwnFrame::Forward16(frame));
        }
        let epoch = 1 + OWN_FRAME_QUEUE_CAPACITY as u8 + 1;
        let items = before(&mut queue, CaptureMark { forward_length: false, ..capture(2, epoch) });
        assert_eq!(items.len(), OWN_FRAME_QUEUE_CAPACITY + 1);
        assert_eq!(items[0], ObservedItem::OwnForward16(0u16.to_be_bytes()));
        assert_eq!(items[OWN_FRAME_QUEUE_CAPACITY], ObservedItem::FrameUnseen);
    }

    #[test]
    fn the_sequence_and_the_epoch_wrap_keep_their_place() {
        let mut queue = counting(u32::MAX, u8::MAX);
        queue.note(u32::MAX, OwnFrame::Forward16(DTR0_FA));
        assert_eq!(before(&mut queue, capture(0, 1)), [DTR0_ITEM]);
        queue.note(0, OwnFrame::Forward16(DTR0_FA));
        assert_eq!(rest(&mut queue), [DTR0_ITEM]);
    }
}

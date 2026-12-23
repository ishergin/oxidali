use dali2rust_button_core::frame::FORWARD_24;

pub const PLAN_EDGES: usize = (FORWARD_24 as usize + 1) * 2 + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxPlan {
    halves: [u8; PLAN_EDGES],
    after: [u8; PLAN_EDGES],
    count: u8,
}

impl TxPlan {
    pub const EMPTY: Self = Self { halves: [0; PLAN_EDGES], after: [0; PLAN_EDGES], count: 0 };

    #[must_use]
    pub const fn count(&self) -> u32 {
        self.count as u32
    }

    #[must_use]
    pub fn halves(&self) -> &[u8] {
        self.halves.get(..usize::from(self.count)).unwrap_or(&[])
    }

    #[must_use]
    pub fn half_after(&self, edge: u32) -> u32 {
        self.after.get(edge as usize).map_or(0, |&half| u32::from(half))
    }

    fn close(&mut self, halves: u32, after: u32) {
        let segment = usize::from(self.count).wrapping_sub(1);
        if let (Some(width), Some(last)) = (self.halves.get_mut(segment), self.after.get_mut(segment)) {
            *width = halves as u8;
            *last = after as u8;
        }
    }

    pub fn load(&mut self, frame: u32, length: u32) {
        self.count = 0;
        let mut started = 0;
        let mut low = false;
        for half in 0..length * 2 {
            let one = frame.wrapping_shr(length - 1 - half / 2) & 1 == 1;
            let slot = one != (half % 2 != 0);
            if slot != low {
                self.close(half - started, half.wrapping_sub(1));
                self.count += 1;
                started = half;
                low = slot;
            }
        }
        let halves = length * 2;
        if low {
            self.close(halves - started, halves - 1);
            self.count += 1;
            self.close(0, halves);
        } else {
            self.close(halves - started, halves - 1);
        }
    }
}

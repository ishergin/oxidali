use dali2rust_button_core::core::Core;

use super::{Half, Machine, Power, ProgramFlash, Service, HALF_WORDS};
use crate::image::PAGE_WORDS;
use crate::io::Io;

const ATTEMPTS: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Erase,
    Program(Half),
    Verify,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Page {
    index: u32,
    step: Step,
    words: [u32; PAGE_WORDS],
}

impl Page {
    fn half(&self, half: Half) -> &[u32; HALF_WORDS] {
        let words = match half {
            Half::First => self.words.first_chunk(),
            Half::Second => self.words.last_chunk(),
        };
        words.unwrap_or(&[0; HALF_WORDS])
    }

    fn begin(&self, flash: &mut impl ProgramFlash) -> bool {
        match self.step {
            Step::Program(half) => flash.begin_half(self.index, half, self.half(half)),
            _ => flash.begin_erase(self.index),
        }
    }
}

impl Service {
    pub(super) fn fetch_page(&mut self, core: &Core) {
        if self.flash_busy {
            return;
        }
        let Some(page) = core.update.page() else {
            self.page = None;
            return;
        };
        let begun = self.page.as_ref().filter(|begun| begun.index == page.index);
        let step = begun.map_or(Step::Erase, |begun| begun.step);
        let mut words = [0; PAGE_WORDS];
        for (word, bytes) in words.iter_mut().zip(page.data.chunks_exact(size_of::<u32>())) {
            *word = bytes.first_chunk().map_or(0, |bytes| u32::from_le_bytes(*bytes));
        }
        self.page = Some(Page { index: page.index, step, words });
    }

    fn page_finished(&mut self, written: bool) {
        self.finished = self.page.take().map(|page| (page.index, written));
        self.failures = 0;
    }

    fn page_failed(&mut self) {
        if let Some(page) = &mut self.page {
            page.step = Step::Erase;
        }
        self.failures += 1;
        if self.failures >= ATTEMPTS {
            self.page_finished(false);
        }
    }

    fn image_discarded(&mut self, erased: bool) {
        if !erased {
            self.failures += 1;
            if self.failures < ATTEMPTS {
                return;
            }
        }
        self.failures = 0;
        self.discarding = false;
        self.verdict = Some(false);
    }

    fn page_stepped(&mut self) {
        if let Some(page) = &mut self.page {
            page.step = match page.step {
                Step::Erase => Step::Program(Half::First),
                Step::Program(Half::First) => Step::Program(Half::Second),
                Step::Program(Half::Second) | Step::Verify => Step::Verify,
            };
        }
    }

    pub(super) fn poll_page(&mut self, flash: &mut impl ProgramFlash) {
        if !self.flash_busy {
            return;
        }
        let result = flash.poll();
        if result == Io::Busy {
            return;
        }
        self.flash_busy = false;
        if self.discarding {
            self.image_discarded(result == Io::Done);
        } else if result == Io::Failed {
            self.page_failed();
        } else {
            self.page_stepped();
        }
    }

    fn begin_page(&mut self, flash: &mut impl ProgramFlash) {
        if self.discarding {
            self.flash_busy = flash.begin_erase(0);
            if !self.flash_busy {
                self.image_discarded(false);
            }
            return;
        }
        let Some(page) = &self.page else {
            return;
        };
        if page.step == Step::Verify {
            if flash.page_matches(page.index, &page.words) {
                self.page_finished(true);
            } else {
                self.page_failed();
            }
            return;
        }
        self.flash_busy = page.begin(flash);
        if !self.flash_busy {
            self.page_failed();
        }
    }

    fn page_is_ready(&self, power: &Power) -> bool {
        (self.page.is_some() || self.discarding) && self.confirmed && !self.flash_busy && power.suits_flash()
    }

    pub(super) fn store(&mut self, machine: &mut impl Machine, power: &Power) -> bool {
        if self.checking {
            return false;
        }
        let record_due = self.journals.is_due(power.now) && !self.flash_busy;
        let ready = if record_due { power.suits_eeprom() } else { self.page_is_ready(power) };
        let permitted = ready && self.sample_used != power.store_at && machine.reserve_line(power.now);
        let writes = self.journals.writes;
        self.journals.service(machine.cells(), power.now, permitted && record_due);
        if permitted && !record_due {
            self.begin_page(machine.flash());
        }
        if writes != self.journals.writes || permitted && self.flash_busy {
            self.sample_used = power.store_at;
            self.io_at = power.now;
        }
        if !self.io_runs() {
            machine.release_line();
        }
        permitted
    }
}

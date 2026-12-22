mod storage;
pub mod tag;

use dali2rust_button_core::core::{Core, Stored, Unsaved};
use dali2rust_button_core::settings::{KEYS, SETTINGS_WORDS};
use dali2rust_button_core::update::Restart;
use dali2rust_button_core::variables::VARIABLE_WORDS;

use crate::image::PAGE_WORDS;
use crate::io::Io;
use crate::journal::{power_ready, Eeprom, Journals, Kind, POLL_US, SETTINGS_RECORD_WORDS};
use crate::store::STORE_TX_START_MV;
use crate::time::{reached, sooner, Micros};
use storage::Page;

pub const HALF_WORDS: usize = PAGE_WORDS / 2;

const LIGHTS_PERIOD_US: Micros = 20_000;
const HOLD_RETRY_US: Micros = 1_000;
const IO_LATEST_US: Micros = 100_000;
const RESTART_LATEST_US: Micros = 2_000_000;
const FAREWELL_US: Micros = 1_000_000;
const TRIAL_US: Micros = 600_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    First,
    Second,
}

pub trait ProgramFlash {
    fn begin_erase(&mut self, page: u32) -> bool;
    fn begin_half(&mut self, page: u32, half: Half, words: &[u32; HALF_WORDS]) -> bool;
    fn poll(&mut self) -> Io;
    fn page_matches(&self, page: u32, words: &[u32; PAGE_WORDS]) -> bool;
}

pub trait Machine {
    type Cells: Eeprom;
    type Flash: ProgramFlash;

    fn cells(&mut self) -> &mut Self::Cells;
    fn flash(&mut self) -> &mut Self::Flash;
    fn with_core<T>(&mut self, work: impl FnOnce(&mut Core) -> T) -> Option<T>;
    fn reserve_line(&mut self, now: Micros) -> bool;
    fn release_line(&mut self);
    fn has_heard(&self) -> bool;
    fn light(&mut self, duty: [u8; KEYS]);
    fn check_image(&mut self, pages: Option<u32>) -> Io;
    fn confirm(&mut self) -> bool;
    fn restart(&mut self, new_image: bool);
    fn now(&self) -> Micros;
}

#[derive(Debug, Clone, Copy)]
pub struct Power {
    pub now: Micros,
    pub store_at: Micros,
    pub store_mv: u16,
    pub clock_ok: bool,
}

impl Power {
    const fn age(&self) -> Micros {
        self.now.wrapping_sub(self.store_at)
    }

    const fn suits_eeprom(&self) -> bool {
        power_ready(self.clock_ok, self.store_mv, self.age())
    }

    const fn suits_flash(&self) -> bool {
        self.suits_eeprom() && self.store_mv >= STORE_TX_START_MV
    }
}

struct Exchange {
    unsaved: Unsaved,
    variables: [u32; VARIABLE_WORDS],
    settings: [u32; SETTINGS_RECORD_WORDS],
    restart: Restart,
    pages: Option<u32>,
    lights: Option<[u8; KEYS]>,
}

#[derive(Debug)]
pub struct Service {
    pub journals: Journals,
    page: Option<Page>,
    finished: Option<(u32, bool)>,
    verdict: Option<bool>,
    failures: u8,
    sample_used: Micros,
    io_at: Micros,
    restart_at: Option<Micros>,
    lights_at: Micros,
    trial_until: Micros,
    flash_busy: bool,
    discarding: bool,
    checking: bool,
    confirmed: bool,
    visited: bool,
}

impl Service {
    #[must_use]
    pub const fn new(now: Micros, on_trial: bool) -> Self {
        Self {
            journals: Journals::EMPTY,
            page: None,
            finished: None,
            verdict: None,
            failures: 0,
            sample_used: 0,
            io_at: 0,
            restart_at: None,
            lights_at: now,
            trial_until: now.wrapping_add(TRIAL_US),
            flash_busy: false,
            discarding: false,
            checking: false,
            confirmed: !on_trial,
            visited: false,
        }
    }

    #[must_use]
    pub fn stored(&self) -> Stored<'_> {
        let settings = self.journals.stored(Kind::Settings).and_then(|record| {
            let (words, rest) = record.split_first_chunk::<SETTINGS_WORDS>()?;
            Some((words, *rest.first()? as u16))
        });
        let variables = self.journals.stored(Kind::Variables).and_then(<[u32]>::first_chunk);
        Stored { variables, settings }
    }

    #[must_use]
    pub fn is_storing(&self) -> bool {
        self.page.is_some() || self.journals.is_pending()
    }

    #[must_use]
    pub const fn is_confirmed(&self) -> bool {
        self.confirmed
    }

    const fn io_runs(&self) -> bool {
        self.journals.is_awaiting() || self.flash_busy
    }

    fn hand_over(&mut self, core: &mut Core) {
        if let Some((page, written)) = self.finished.take() {
            core.update.page_done(page, written);
        }
        if let Some(intact) = self.verdict.take() {
            core.update.checked(intact);
        }
    }

    fn collect(&mut self, core: &mut Core, power: &Power) -> Exchange {
        self.hand_over(core);
        let unsaved = core.unsaved();
        let mut settings = [0; SETTINGS_RECORD_WORDS];
        if unsaved.settings {
            let (words, generation) = core.setting_words();
            for (to, from) in settings.iter_mut().zip(words.into_iter().chain([generation.into()])) {
                *to = from;
            }
        }
        let variables = if unsaved.variables || unsaved.now { core.variable_words() } else { [0; VARIABLE_WORDS] };
        core.saved(unsaved);
        self.fetch_page(core);
        let pages = core.update.pages_to_check();
        let restart = core.update.restart();
        let lights = reached(power.now, self.lights_at).then(|| {
            core.supply(power.store_mv);
            core.lights(power.now)
        });
        Exchange { unsaved, variables, settings, restart, pages, lights }
    }

    fn show(&mut self, machine: &mut impl Machine, lights: Option<[u8; KEYS]>, now: Micros) {
        if let Some(duty) = lights {
            machine.light(duty);
            self.lights_at = now.wrapping_add(LIGHTS_PERIOD_US);
        }
    }

    fn request_records(&mut self, traded: &Exchange, now: Micros) {
        let Unsaved { variables, settings, now: forced } = traded.unsaved;
        if settings {
            self.journals.request(Kind::Settings, &traded.settings, now, false);
        }
        if variables || forced {
            self.journals.request(Kind::Variables, &traded.variables, now, forced);
        }
    }

    fn follow_check(&mut self, machine: &mut impl Machine, pages: Option<u32>) {
        if self.discarding || self.io_runs() {
            return;
        }
        let verdict = machine.check_image(pages);
        self.checking = verdict == Io::Busy;
        if pages.is_none() {
            return;
        }
        self.discarding = verdict == Io::Failed;
        if verdict == Io::Done {
            self.verdict = Some(true);
        }
    }

    fn follow_restart(&mut self, machine: &mut impl Machine, power: &Power, wanted: Restart) {
        if wanted == Restart::None {
            self.restart_at = None;
            return;
        }
        let now = power.now;
        let at = *self.restart_at.get_or_insert(now.wrapping_add(RESTART_LATEST_US));
        if self.visited && !reached(now, at.wrapping_sub(FAREWELL_US)) {
            return;
        }
        let settled = !self.journals.is_pending() && !self.io_runs() && power.suits_flash();
        if reached(now, at) || settled && machine.reserve_line(now) {
            machine.restart(wanted == Restart::NewImage);
        }
    }

    fn follow_trial(&mut self, machine: &mut impl Machine, power: &Power) {
        if self.confirmed {
            return;
        }
        if reached(power.now, self.trial_until) {
            machine.restart(false);
        }
        let idle = !self.io_runs() && !self.checking && power.suits_flash();
        if !machine.has_heard() || !idle || !machine.reserve_line(power.now) {
            return;
        }
        self.confirmed = machine.confirm();
        machine.release_line();
    }

    fn next_pass(&self, next: Micros, now: Micros, stepped: bool) -> Micros {
        let next = sooner(now, next, self.lights_at);
        let storing = self.is_storing() || self.discarding || self.finished.is_some();
        if self.io_runs() || stepped && storing { sooner(now, next, now.wrapping_add(POLL_US)) } else { next }
    }

    pub fn run(&mut self, machine: &mut impl Machine, power: &Power, next: Micros) -> Micros {
        let now = power.now;
        self.poll_page(machine.flash());
        if self.io_runs() && now.wrapping_sub(self.io_at) >= IO_LATEST_US {
            machine.restart(false);
        }
        let Some(traded) = machine.with_core(|core| self.collect(core, power)) else {
            return sooner(now, next, now.wrapping_add(HOLD_RETRY_US));
        };
        self.show(machine, traded.lights, now);
        self.request_records(&traded, now);
        self.follow_check(machine, traded.pages);
        let stepped = self.store(machine, power);
        self.follow_restart(machine, power, traded.restart);
        self.follow_trial(machine, power);
        self.next_pass(next, now, stepped)
    }
}

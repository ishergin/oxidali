use dali2rust_button_core::banks::Identity;
use dali2rust_button_core::core::{Core, Stored};
use dali2rust_button_core::settings::{Settings, KEYS, SETTINGS_BYTES};
use dali2rust_button_link::image::PAGE_WORDS;
use dali2rust_button_link::io::Io;
use dali2rust_button_link::journal::{Bank, Eeprom, BANK_WORDS, START_MV};
use dali2rust_button_link::service::{Half, Machine, Power, ProgramFlash, Service, HALF_WORDS};
use dali2rust_button_link::store::STORE_TX_START_MV;
use dali2rust_button_link::time::{Micros, MILLISECOND, SECOND};

const OPERATION_US: Micros = 7_880;
const SAMPLE_US: Micros = 11_000;
const HOLD_RETRY_US: Micros = 1_000;
const STUCK_US: Micros = 100_000;
const LIGHTS_US: Micros = 20_000;
const FULL_MV: u16 = 9_000;
const TRIAL_US: Micros = 600 * SECOND;
const GROUP_AT: usize = 2;
const IDENTITY: Identity = Identity { gtin: [1; 6], firmware: [1, 0], serial: [2; 8], hardware: [4, 1] };

struct Cells {
    banks: [[u32; BANK_WORDS]; 2],
    now: Micros,
    started: Option<(Micros, usize, u32)>,
    starts: Vec<Micros>,
    stuck: bool,
}

impl Eeprom for Cells {
    fn is_ready(&self) -> bool {
        true
    }

    fn read(&self, bank: Bank, index: usize) -> u32 {
        self.banks[bank as usize][index]
    }

    fn begin(&mut self, index: usize, value: u32) -> bool {
        assert!(self.started.is_none());
        self.started = Some((self.now + OPERATION_US, index, value));
        self.starts.push(self.now);
        true
    }

    fn poll(&mut self) -> Io {
        let (ready, index, value) = self.started.expect("a write");
        if self.stuck || self.now < ready {
            return Io::Busy;
        }
        self.started = None;
        self.banks[Bank::Write as usize][index] = value;
        Io::Done
    }
}

struct NoFlash;

impl ProgramFlash for NoFlash {
    fn begin_erase(&mut self, _: u32) -> bool {
        unreachable!("no image was offered")
    }

    fn begin_half(&mut self, _: u32, _: Half, _: &[u32; HALF_WORDS]) -> bool {
        unreachable!("no image was offered")
    }

    fn poll(&mut self) -> Io {
        unreachable!("no image was offered")
    }

    fn page_matches(&self, _: u32, _: &[u32; PAGE_WORDS]) -> bool {
        unreachable!("no image was offered")
    }
}

struct Bench {
    core: Core,
    cells: Cells,
    flash: NoFlash,
    lights: Vec<Micros>,
    restarts: Vec<Micros>,
    confirmations: Vec<Micros>,
    core_is_busy: bool,
    line_is_busy: bool,
    heard: bool,
}

impl Machine for Bench {
    type Cells = Cells;
    type Flash = NoFlash;

    fn cells(&mut self) -> &mut Cells {
        &mut self.cells
    }

    fn flash(&mut self) -> &mut NoFlash {
        &mut self.flash
    }

    fn with_core<T>(&mut self, work: impl FnOnce(&mut Core) -> T) -> Option<T> {
        (!self.core_is_busy).then(|| work(&mut self.core))
    }

    fn reserve_line(&mut self, _: Micros) -> bool {
        !self.line_is_busy
    }

    fn release_line(&mut self) {}

    fn has_heard(&self) -> bool {
        self.heard
    }

    fn light(&mut self, _: [u8; KEYS]) {
        self.lights.push(self.cells.now);
    }

    fn check_image(&mut self, pages: Option<u32>) -> Io {
        assert_eq!(pages, None);
        Io::Failed
    }

    fn confirm(&mut self) -> bool {
        self.confirmations.push(self.cells.now);
        true
    }

    fn try_new_image(&mut self) -> bool {
        unreachable!("no image was offered")
    }

    fn restart(&mut self) {
        self.restarts.push(self.cells.now);
    }

    fn now(&self) -> Micros {
        self.cells.now
    }
}

struct Rig {
    bench: Bench,
    service: Service,
    mv: u16,
}

fn settings_with(group: u8) -> [u8; SETTINGS_BYTES] {
    let mut bytes = *Settings::DEFAULT.bytes();
    bytes[GROUP_AT] = group;
    bytes
}

impl Rig {
    fn new(on_trial: bool) -> Self {
        let cells = Cells { banks: [[0; BANK_WORDS]; 2], now: 0, started: None, starts: vec![], stuck: false };
        let bench = Bench {
            core: Core::new(IDENTITY, &Stored::default(), 0, 1),
            cells,
            flash: NoFlash,
            lights: vec![],
            restarts: vec![],
            confirmations: vec![],
            core_is_busy: false,
            line_is_busy: false,
            heard: false,
        };
        let mut service = Service::new(0, on_trial);
        service.journals.boot(&bench.cells);
        Self { bench, service, mv: FULL_MV }
    }

    fn with_new_settings() -> Self {
        let mut rig = Self::new(false);
        assert!(rig.bench.core.offer_settings(&settings_with(9), 0));
        rig
    }

    fn step(&mut self) -> Micros {
        let now = self.bench.cells.now;
        let power = Power { now, store_at: now - now % SAMPLE_US, store_mv: self.mv, clock_ok: true };
        self.service.run(&mut self.bench, &power, now + SECOND)
    }

    fn run_for(&mut self, span: Micros) {
        let end = self.bench.cells.now + span;
        while self.bench.cells.now < end {
            let next = self.step();
            self.bench.cells.now = next.max(self.bench.cells.now + 1).min(end);
        }
    }
}

#[test]
fn new_settings_are_there_after_a_restart() {
    let mut rig = Rig::with_new_settings();
    rig.run_for(5 * SECOND);
    assert!(!rig.service.is_storing());
    let mut again = Service::new(0, false);
    again.journals.boot(&rig.bench.cells);
    let core = Core::new(IDENTITY, &again.stored(), 0, 1);
    assert_eq!(core.setting_words(), rig.bench.core.setting_words());
    assert_ne!(core.setting_words().0, Core::new(IDENTITY, &Stored::default(), 0, 1).setting_words().0);
}

#[test]
fn every_word_is_written_on_a_supply_sample_of_its_own() {
    let mut rig = Rig::with_new_settings();
    rig.run_for(5 * SECOND);
    let samples: Vec<_> = rig.bench.cells.starts.iter().map(|at| at / SAMPLE_US).collect();
    assert!(!samples.is_empty() && samples.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn nothing_is_written_while_the_line_is_busy_or_the_store_is_low() {
    let mut rig = Rig::with_new_settings();
    rig.bench.line_is_busy = true;
    rig.run_for(SECOND);
    assert_eq!(rig.bench.cells.starts, []);
    rig.bench.line_is_busy = false;
    rig.mv = START_MV.min(STORE_TX_START_MV) - 1;
    rig.run_for(SECOND);
    assert_eq!(rig.bench.cells.starts, []);
    rig.mv = FULL_MV;
    rig.run_for(SECOND);
    assert_ne!(rig.bench.cells.starts, []);
}

#[test]
fn a_busy_core_is_asked_again_soon_and_changes_nothing() {
    let mut rig = Rig::with_new_settings();
    rig.bench.core_is_busy = true;
    assert_eq!(rig.step(), HOLD_RETRY_US);
    assert!(!rig.service.is_storing() && rig.bench.lights.is_empty());
    rig.bench.core_is_busy = false;
    rig.step();
    assert!(rig.service.is_storing());
}

#[test]
fn the_lights_are_refreshed_at_a_steady_pace() {
    let mut rig = Rig::new(false);
    rig.run_for(SECOND);
    assert_eq!(rig.bench.lights, (0..SECOND / LIGHTS_US).map(|pass| pass * LIGHTS_US).collect::<Vec<_>>());
}

#[test]
fn a_memory_that_never_answers_restarts_the_button() {
    let mut rig = Rig::with_new_settings();
    rig.bench.cells.stuck = true;
    rig.run_for(SECOND);
    let begun = rig.bench.cells.starts[0];
    assert!((STUCK_US..STUCK_US + MILLISECOND).contains(&(rig.bench.restarts[0] - begun)));
}

#[test]
fn an_image_on_trial_is_kept_once_the_bus_was_heard() {
    let mut rig = Rig::new(true);
    rig.run_for(SECOND);
    assert_eq!((rig.bench.confirmations.len(), rig.service.is_confirmed()), (0, false));
    rig.bench.heard = true;
    rig.run_for(TRIAL_US);
    assert_eq!((rig.bench.confirmations.len(), rig.service.is_confirmed()), (1, true));
    assert_eq!(rig.bench.restarts, []);
}

#[test]
fn an_image_that_hears_nothing_restarts_when_its_trial_is_over() {
    let mut rig = Rig::new(true);
    rig.run_for(TRIAL_US);
    assert_eq!(rig.bench.restarts, []);
    rig.step();
    assert_eq!(rig.bench.restarts, [TRIAL_US]);
}

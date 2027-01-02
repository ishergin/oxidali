use std::collections::VecDeque;

use dali2rust_button_record::PortMode;
use dali2rust_contracts::msg::FirmwarePauseCause;
use dali2rust_domain::dali::dev105::{block_data_frame, step_wire, ForwardFrame32};
use dali2rust_gear_model::device_memory::ButtonSpec;
use dali2rust_gear_model::firmware_image::Image;
use dali2rust_gear_model::input_device::{DeviceFleet, InputDeviceSpec, InstanceSpec};
use dali2rust_platform::dali::TransferOutcome;

use super::participants::BLOCKS_BETWEEN_LOOKS;
use super::*;
use crate::record::ButtonProgress;

const OLD: Version = [1, 0];
const NEW: Version = [1, 1];
const PAGES: u32 = 3 * BLOCKS_BETWEEN_LOOKS + 4;
const FRAME_BYTES: usize = 3;
const FRAME_MS: u32 = 31;
const MINUTE: u32 = 60_000;
const DEADLINE: u32 = 24 * 60 * MINUTE;

const RUNNING: [u8; 4] = [0xBF, 0xFB, 0x07, 0x00];
const FAULT: [u8; 4] = [0xBF, 0xFB, 0x08, 0x00];
const FINISH: [u8; 4] = [0xBF, 0xFB, 0x03, 0x00];
const START_0: [u8; 4] = [0x01, 0xFB, 0x00, 0x00];
const START_1: [u8; 4] = [0x03, 0xFB, 0x00, 0x00];
const RESTART_0: [u8; 4] = [0x01, 0xFB, 0x01, 0x00];
const RESTART_1: [u8; 4] = [0x03, 0xFB, 0x01, 0x00];
const CANCEL: [u8; 4] = [0xBF, 0xFB, 0x04, 0x00];
const FEATURES_0: [u8; 4] = [0x01, 0xFB, 0x05, 0x00];
const START_BOTH: [[u8; 4]; 2] = [START_0, START_1];
const NEWCOMER: Serial = [0x77; 8];
const HOLDS_1: [u8; 4] = [0x03, 0xFB, 0x06, 0x00];
const BEGIN_50: [u8; 4] = [0xCB, 0x00, 0x00, 50];

type Event = Box<dyn FnMut(&mut Bus)>;

struct Hook {
    frame: [u8; 4],
    event: Option<Event>,
    each_time: bool,
}

struct Bus {
    buttons: Vec<DeviceFleet>,
    package: Vec<Vec<u8>>,
    sent: Vec<[u8; 4]>,
    blocks: Vec<u32>,
    now: u32,
    passive: bool,
    cancelled: bool,
    deaf_to: Vec<(usize, u32, u32)>,
    pauses: VecDeque<(u32, u8, FirmwarePauseCause)>,
    rolls_back: Option<(u8, u32)>,
    returns: Option<(u32, Vec<usize>)>,
    mutes: Vec<(usize, [u8; 4], u32)>,
    hears_nothing_until: Option<(usize, u32)>,
    dead: bool,
    active_at: Option<u32>,
    kept: Vec<UpdateRecord>,
    frames_before_a_record: Option<usize>,
    shown: Vec<(UpdateRecord, Pace)>,
    events: Vec<(u32, Option<Event>)>,
    on_frame: Vec<Hook>,
    cancelled_when: Option<ButtonState>,
    preempted_reads: u32,
    misread_serials: u32,
    version_misread_from: Option<u32>,
    unreadable: Option<u8>,
    replaced_at: Option<(u32, usize)>,
}

fn identity(serial: Serial, version: Version, gtin: [u8; 6]) -> [u8; 18] {
    [&gtin[..], &version, &serial, &Image::HARDWARE].concat().try_into().expect("the identity of bank 0")
}

fn button((short, gtin): (u8, &[u8; 6])) -> DeviceFleet {
    button_of(short, identity(serial_of(short), OLD, *gtin))
}

const fn serial_of(short: u8) -> Serial {
    [short; 8]
}

fn button_of(short: u8, identity: [u8; 18]) -> DeviceFleet {
    let spec = InputDeviceSpec {
        short_address: Some(short),
        random_address: u32::from(short),
        application_controller: false,
        manual_config: None,
        button: Some(ButtonSpec { identity, port_mode: PortMode::FourKeys, generation: 1 }),
        instances: vec![InstanceSpec { instance_type: 1, feedback: None }],
    };
    DeviceFleet::new(vec![spec])
}

impl Bus {
    fn with(gtins: &[[u8; 6]]) -> Self {
        Self {
            buttons: (0..).zip(gtins).map(button).collect(),
            package: Image::new(NEW, PAGES as usize, true).package(),
            sent: Vec::new(),
            blocks: Vec::new(),
            now: 0,
            passive: false,
            cancelled: false,
            deaf_to: Vec::new(),
            pauses: VecDeque::new(),
            rolls_back: None,
            returns: None,
            mutes: Vec::new(),
            hears_nothing_until: None,
            dead: false,
            active_at: None,
            kept: Vec::new(),
            frames_before_a_record: None,
            shown: Vec::new(),
            events: Vec::new(),
            on_frame: Vec::new(),
            cancelled_when: None,
            preempted_reads: 0,
            misread_serials: 0,
            version_misread_from: None,
            unreadable: None,
            replaced_at: None,
        }
    }

    fn two() -> Self {
        Self::with(&[Image::GTIN; 2])
    }

    fn at(mut self, block: u32, event: impl FnMut(&mut Self) + 'static) -> Self {
        self.events.push((block, Some(Box::new(event))));
        self
    }

    fn after(mut self, frame: [u8; 4], event: impl FnMut(&mut Self) + 'static) -> Self {
        self.on_frame.push(Hook { frame, event: Some(Box::new(event)), each_time: false });
        self
    }

    fn after_each(mut self, frame: [u8; 4], event: impl FnMut(&mut Self) + 'static) -> Self {
        self.on_frame.push(Hook { frame, event: Some(Box::new(event)), each_time: true });
        self
    }

    fn send(&mut self, bytes: [u8; 4]) -> TransferOutcome {
        let answer = self.send_past(bytes, &[]);
        let due = self.on_frame.iter().position(|hook| hook.frame == bytes && hook.event.is_some());
        if let Some((at, mut event)) = due.and_then(|at| Some((at, self.on_frame[at].event.take()?))) {
            event(self);
            self.on_frame[at].event = Some(event).filter(|_| self.on_frame[at].each_time);
        }
        answer
    }

    fn send_past(&mut self, bytes: [u8; 4], deaf: &[usize]) -> TransferOutcome {
        self.now += FRAME_MS;
        self.sent.push(bytes);
        let muted = self.muted(bytes);
        let hearing = self.buttons.iter_mut().enumerate().filter(|(button, _)| !deaf.contains(button) && !muted.contains(button));
        let answers = hearing.map(|(_, button)| button.exchange32(bytes));
        let mut answers = answers.filter(|answer| *answer != TransferOutcome::NoAnswer);
        match (answers.next(), answers.count()) {
            (None, _) => TransferOutcome::NoAnswer,
            (Some(only), 0) => only,
            _ => TransferOutcome::CorruptedInWindow,
        }
    }

    fn muted(&mut self, bytes: [u8; 4]) -> Vec<usize> {
        let away = self.hears_nothing_until.filter(|(_, until)| self.now < *until).map(|(button, _)| button);
        let muted = self.mutes.iter_mut().filter(|(_, frame, left)| *frame == bytes && *left > 0);
        muted.map(|(button, _, left)| {
            *left -= 1;
            *button
        })
        .chain(away)
        .collect()
    }

    fn ask(&mut self, bytes: [u8; 4]) -> bool {
        self.send(bytes) != TransferOutcome::NoAnswer
    }

    fn power(&mut self, button: usize, on: bool) {
        assert!(self.buttons[button].set_on_the_line(0, on));
    }

    fn blink(&mut self, button: usize) {
        self.power(button, false);
        self.power(button, true);
    }

    fn replace(&mut self, button: usize) {
        self.buttons[button] = button_of(button as u8, identity(NEWCOMER, OLD, Image::GTIN));
    }

    fn sent_since(&self, begun: usize, frame: [u8; 4]) -> bool {
        self.sent[begun..].contains(&frame)
    }

    fn bring_back(&mut self) {
        if let Some((_, buttons)) = self.returns.take_if(|(at, _)| self.now >= *at) {
            buttons.into_iter().for_each(|button| self.power(button, true));
        }
    }

    fn put_in_a_session_of(&mut self, other: &Image) {
        [START_0, START_0, START_1, START_1].into_iter().for_each(|start| {
            self.send(start);
        });
        let ours = std::mem::replace(&mut self.package, other.package());
        self.carry(0, 0..self.package[0].len().div_ceil(FRAME_BYTES), &[]);
        assert!(!self.ask(FAULT) && self.ask(RUNNING), "the other session runs");
        self.package = ours;
        self.sent.clear();
    }

    fn times(&self, block: u32) -> usize {
        self.blocks.iter().filter(|sent| **sent == block).count()
    }

    fn installed(&mut self, short: u8) -> Option<Version> {
        self.found(short).map(|found| found.version)
    }

    fn found(&mut self, short: u8) -> Option<Found> {
        let button = self.buttons.get_mut(usize::from(short))?;
        button.exchange24([0xC1, 0x31, 0x00], false);
        button.exchange24([0xC1, 0x30, 0x09], false);
        let mut bytes = [0; 10];
        for byte in &mut bytes {
            let TransferOutcome::Answer(value) = button.exchange24([short << 1 | 1, 0xFE, 0x3C], true) else {
                return None;
            };
            *byte = value;
        }
        let (version, serial) = bytes.split_first_chunk::<2>()?;
        Some(Found { version: *version, serial: serial.try_into().ok()? })
    }

    fn seek(&mut self, short_address: u8) -> Result<Reading<Found>, Passive> {
        if self.passive {
            return Err(Passive);
        }
        if self.preempted_reads > 0 {
            self.preempted_reads -= 1;
            return Ok(Reading::NotAsked);
        }
        let away = self.hears_nothing_until.is_some_and(|(button, until)| button == usize::from(short_address) && self.now < until);
        if self.dead || away {
            return Ok(Reading::Silence);
        }
        let back = self.rolls_back.is_some_and(|(short, after)| short == short_address && self.now >= after);
        let Some(mut found) = self.found(short_address) else {
            return Ok(Reading::Silence);
        };
        found.version = if back { OLD } else { found.version };
        if self.version_misread_from.take_if(|from| self.now >= *from).is_some() {
            found.version[0] ^= 1;
        }
        if self.misread_serials > 0 {
            self.misread_serials -= 1;
            found.serial[0] ^= 1 << (self.misread_serials % 8);
        }
        Ok(Reading::Got(found))
    }

    fn happen(&mut self, block: u32) {
        let mut events = std::mem::take(&mut self.events);
        for (_, event) in events.iter_mut().filter(|(at, _)| *at == block) {
            if let Some(mut event) = event.take() {
                event(self);
            }
        }
        self.events.append(&mut events);
    }

    fn is_lost_for(&mut self, block: u32) -> Vec<usize> {
        let lost = self.deaf_to.iter_mut().filter(|(_, at, left)| *at == block && *left > 0);
        lost.map(|(device, _, left)| {
            *left -= 1;
            *device
        })
        .collect()
    }

    fn carry(&mut self, block: u32, frames: std::ops::Range<usize>, deaf: &[usize]) {
        if frames.start == 0 {
            let begin = ForwardFrame32::begin_block(block).as_bytes();
            self.send(begin);
            self.send(begin);
        }
        let bytes = self.package[block as usize].clone();
        for frame in frames.map_while(|index| block_data_frame(&bytes, index)) {
            self.send_past(frame.as_bytes(), deaf);
        }
    }
}

impl UpdateLink for Bus {
    fn step(&mut self, step: DeviceFirmwareStep) -> Result<Option<DeviceFirmwareAnswer>, Passive> {
        if self.passive {
            return Err(Passive);
        }
        if self.dead {
            return Ok(None);
        }
        let wire = step_wire(step);
        if wire.send_twice {
            self.send(wire.frame.as_bytes());
        }
        Ok(Some(match self.send(wire.frame.as_bytes()) {
            TransferOutcome::Answer(value) => DeviceFirmwareAnswer::Value(value),
            TransferOutcome::NoAnswer => DeviceFirmwareAnswer::Silence,
            _ => DeviceFirmwareAnswer::Garbled,
        }))
    }

    fn block(&mut self, block: u32, from_frame: u8) -> Result<Option<FirmwareBlockOutcome>, Passive> {
        self.happen(block);
        self.bring_back();
        if self.passive {
            return Err(Passive);
        }
        if self.dead {
            return Ok(Some(FirmwareBlockOutcome::Paused { next_frame: from_frame, cause: FirmwarePauseCause::Contended }));
        }
        if let Some((_, next_frame, cause)) = self.pauses.pop_front_if(|(at, ..)| *at == block) {
            self.carry(block, usize::from(from_frame)..usize::from(next_frame), &[]);
            return Ok(Some(FirmwareBlockOutcome::Paused { next_frame, cause }));
        }
        self.blocks.push(block);
        let lost = self.is_lost_for(block);
        let last = self.package[block as usize].len().div_ceil(FRAME_BYTES) - 1;
        self.carry(block, usize::from(from_frame)..last, &[]);
        self.carry(block, last.max(usize::from(from_frame))..last + 1, &lost);
        if self.ask(FAULT) {
            return Ok(Some(FirmwareBlockOutcome::Faulty));
        }
        let running = self.ask(RUNNING);
        Ok(Some(if running { FirmwareBlockOutcome::Accepted } else { FirmwareBlockOutcome::NobodyReceives }))
    }

    fn presence(&mut self, short_address: u8) -> Result<Reading<()>, Passive> {
        Ok(match self.seek(short_address)? {
            Reading::Got(_) => Reading::Got(()),
            Reading::Silence => Reading::Silence,
            Reading::NotAsked => Reading::NotAsked,
        })
    }

    fn identity(&mut self, short_address: u8) -> Result<Reading<Found>, Passive> {
        let found = self.seek(short_address)?;
        Ok(if self.unreadable == Some(short_address) { Reading::NotAsked } else { found })
    }

    fn now_ms(&self) -> u32 {
        assert!(self.now < DEADLINE, "the update never ends");
        self.now
    }

    fn wait(&mut self, ms: u32) -> Result<(), Passive> {
        self.now += ms;
        self.passive &= self.active_at.is_none_or(|at| self.now < at);
        self.bring_back();
        if let Some((_, button)) = self.replaced_at.take_if(|(at, _)| self.now >= *at) {
            self.replace(button);
        }
        Ok(())
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn keep(&mut self, record: &UpdateRecord) {
        self.frames_before_a_record.get_or_insert(self.sent.len());
        self.kept.push(record.clone());
    }

    fn show(&mut self, record: &UpdateRecord, pace: Pace) {
        self.shown.push((record.clone(), pace));
        self.cancelled |= record.phase == Phase::Sending && self.cancelled_when.is_some_and(|state| record.any(|other| other == state));
    }
}

fn begun() -> UpdateRecord {
    UpdateRecord {
        operation_key: "btn-fw-0-1".into(),
        adapter_id: 0,
        version: NEW,
        session: *b"BDD-0001",
        pages: PAGES,
        next_block: 1,
        sent: 0,
        phase: Phase::Sending,
        session_open: false,
        cancelled: false,
        buttons: (0..2).map(|short| ButtonProgress::waiting(short, serial_of(short))).collect(),
    }
}

fn states(record: &UpdateRecord) -> Vec<ButtonState> {
    record.buttons.iter().map(|button| button.state).collect()
}

fn run(bus: &mut Bus) -> UpdateRecord {
    Transfer::new(bus, begun()).run()
}

fn each_block_once() -> Vec<u32> {
    (0..=PAGES).collect()
}

#[test]
fn a_package_crosses_once_and_both_buttons_run_the_new_image() {
    let mut bus = Bus::two();
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Completed, vec![ButtonState::Updated; 2]));
    assert_eq!(bus.blocks, each_block_once());
    assert_eq!((bus.installed(0), bus.installed(1)), (Some(NEW), Some(NEW)));
    assert!(!ended.session_open && !bus.sent.contains(&CANCEL));
    assert!(ended.buttons.iter().all(|button| button.from_version == Some(OLD)));
}

#[test]
fn the_verdict_waits_half_an_hour_after_the_restart() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let trying = bus.kept.iter().position(|record| record.phase == Phase::Trying).expect("a trial");
    assert_eq!(states(&bus.kept[trying]), [ButtonState::Trying; 2]);
    let sending = PAGES * 60 * FRAME_MS;
    assert!((30 * MINUTE..30 * MINUTE + sending).contains(&bus.now), "{} ms", bus.now);
}

#[test]
fn an_image_that_rolls_back_is_told_from_one_that_stays() {
    let mut bus = Bus::two();
    bus.rolls_back = Some((1, 25 * MINUTE));
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::WentBack]);
    assert!(bus.kept.iter().any(|record| states(record) == [ButtonState::Trying; 2]), "it ran the new image first");
}

#[test]
fn a_button_that_falls_silent_after_the_restart_gives_neither_outcome() {
    let mut bus = Bus::two();
    let mut link = Silenced { bus: &mut bus, short: 1 };
    let ended = Transfer::new(&mut link, begun()).run();
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::NoAnswer]);
}

#[test]
fn a_damaged_image_leaves_the_old_one_and_that_is_known_before_the_trial() {
    let mut bus = Bus::two();
    bus.package = Image::new(NEW, PAGES as usize, true).damaged().package();
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Completed, vec![ButtonState::WentBack; 2]));
    assert!(bus.now < 30 * MINUTE);
}

#[test]
fn a_button_of_another_product_leaves_and_the_other_is_updated() {
    let mut bus = Bus::with(&[Image::GTIN, [0; 6]]);
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Refused]);
    assert_eq!(bus.installed(1), Some(OLD));
}

#[test]
fn a_block_lost_for_one_button_goes_again_to_all() {
    let mut bus = Bus::two();
    bus.deaf_to = vec![(1, 7, 1)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert_eq!(bus.blocks.iter().filter(|block| **block == 7).count(), 2);
    assert_eq!(bus.blocks.len(), PAGES as usize + 2);
}

#[test]
fn a_block_lost_for_all_goes_again() {
    let mut bus = Bus::two();
    bus.deaf_to = vec![(0, 7, 2), (1, 7, 2)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert_eq!(bus.blocks.len(), PAGES as usize + 3);
}

#[test]
fn a_block_one_button_never_takes_does_not_keep_the_other_from_its_image() {
    let mut bus = Bus::two();
    bus.deaf_to = vec![(1, 7, u32::MAX)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Incomplete]);
    assert_eq!(bus.blocks.iter().filter(|block| **block != 7).count(), PAGES as usize, "only the lost block is repeated");
    assert_eq!((bus.times(7), ended.percent()), (3 * 8, 100), "three passes of its own");
    assert!(bus.sent.contains(&CANCEL), "the button is not left in the session");
    assert!(!bus.ask(RUNNING) && !ended.session_open);
}

#[test]
fn a_button_that_takes_no_block_at_all_slows_the_others_only_at_first() {
    let mut bus = Bus::two();
    bus.deaf_to = (1..=PAGES).map(|block| (1, block, u32::MAX)).collect();
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Incomplete]);
    assert_eq!(bus.blocks.len(), 1 + PAGES as usize + 3 * 7, "one try each after three lost blocks");
}

#[test]
fn a_paused_block_goes_on_from_its_frame() {
    let mut bus = Bus::two();
    bus.pauses = VecDeque::from([(5, 20, FirmwarePauseCause::Preempted), (5, 30, FirmwarePauseCause::Contended)]);
    let mut quiet = Bus::two();
    let ended = (run(&mut bus), run(&mut quiet));
    assert_eq!(states(&ended.0), states(&ended.1));
    assert_eq!(bus.sent, quiet.sent, "no frame of the block goes twice");
}

#[test]
fn a_cancel_lets_the_block_end_and_every_button_out() {
    let mut bus = Bus::two().at(9, |bus| bus.cancelled = true);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Cancelled, vec![ButtonState::Cancelled; 2]));
    assert_eq!(bus.blocks.last(), Some(&9));
    assert!(!bus.ask(RUNNING) && !ended.session_open);
    assert_eq!(bus.installed(0), Some(OLD));
    assert!(bus.now < MINUTE);
}

#[test]
fn a_cancel_before_the_first_block_ends_the_same_way() {
    let mut bus = Bus::two();
    bus.cancelled = true;
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Cancelled; 2]);
    assert!(bus.blocks.is_empty() && !bus.ask(RUNNING));
}

#[test]
fn a_restart_of_the_controller_goes_on_from_the_checkpoint() {
    for (stopped_at, resumes_from) in [(41, 33), (33, 33), (32, 1)] {
        let mut bus = Bus::two();
        let record = stopped_by_a_crash(&mut bus, stopped_at);
        assert_eq!(record.next_block, resumes_from);
        bus.blocks.clear();
        let ended = Transfer::new(&mut bus, record).resumed().run();
        assert_eq!(states(&ended), [ButtonState::Updated; 2]);
        let expected: Vec<u32> = (resumes_from..=PAGES).collect();
        assert_eq!(bus.blocks[bus.blocks.len() - expected.len()..], expected);
        assert!(bus.blocks[..bus.blocks.len() - expected.len()].iter().all(|block| *block == 0));
    }
}

#[test]
fn a_button_that_already_holds_the_image_is_only_restarted() {
    let mut bus = Bus::two();
    let record = stopped_by_a_crash(&mut bus, PAGES);
    let last = PAGES;
    assert_eq!(bus.block(last, 0), Ok(Some(FirmwareBlockOutcome::Accepted)));
    let _finished = bus.step(DeviceFirmwareStep::Session(FirmwareSessionAction::Finish));
    bus.blocks.clear();
    let ended = Transfer::new(&mut bus, record).resumed().run();
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert!(bus.blocks.is_empty(), "{:?}", bus.blocks);
}

#[test]
fn a_restart_in_the_trial_reads_the_verdict_and_sends_nothing() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let trying = bus.kept.iter().find(|record| record.phase == Phase::Trying).cloned().expect("a trial");
    bus.blocks.clear();
    let ended = Transfer::new(&mut bus, trying).resumed().run();
    assert_eq!((ended.phase, states(&ended)), (Phase::Completed, vec![ButtonState::Updated; 2]));
    assert!(bus.blocks.is_empty());
}

#[test]
fn a_loss_of_the_bus_power_starts_the_buttons_again_when_it_returns() {
    let mut bus = Bus::two().at(40, |bus| {
        (0..2).for_each(|button| bus.power(button, false));
        bus.returns = Some((bus.now + 10 * MINUTE, vec![0, 1]));
    });
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    let after_the_loss = [0].into_iter().chain(41..=PAGES).chain(1..=40);
    assert_eq!(bus.blocks, (0..=40).chain(after_the_loss).collect::<Vec<_>>());
}

#[test]
fn a_button_gone_for_half_an_hour_is_given_up_and_the_other_is_not_held() {
    let mut bus = Bus::two().at(40, |bus| bus.power(1, false));
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::NoAnswer]);
    assert_eq!(bus.blocks.iter().filter(|block| **block > 0).count(), PAGES as usize);
    let first = bus.kept.iter().find(|record| record.buttons[0].state == ButtonState::Trying).expect("a trial");
    assert_eq!(first.buttons[1].state, ButtonState::Absent, "the present one restarts without waiting");
}

#[test]
fn a_button_back_after_a_while_gets_what_it_missed() {
    let mut bus = Bus::two().at(40, |bus| {
        bus.power(1, false);
        bus.returns = Some((bus.now + 60 * FRAME_MS * BLOCKS_BETWEEN_LOOKS, vec![1]));
    });
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
}

#[test]
fn a_controller_that_turns_passive_stops_and_remembers_the_open_session() {
    let mut bus = Bus::two().at(9, |bus| bus.passive = true);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Interrupted, vec![ButtonState::Interrupted; 2]));
    assert!(ended.session_open && !bus.sent.contains(&CANCEL));
    assert!(!close_the_left_session(&mut bus, &ended), "a passive controller says nothing");
    bus.passive = false;
    assert!(close_the_left_session(&mut bus, &ended) && !bus.ask(RUNNING));
}

#[test]
fn a_controller_back_as_the_passive_one_does_not_go_on() {
    let mut bus = Bus::two();
    let record = stopped_by_a_crash(&mut bus, 40);
    bus.passive = true;
    let sent = bus.sent.len();
    let ended = Transfer::new(&mut bus, record).resumed().run();
    assert_eq!((ended.phase, bus.sent.len()), (Phase::Interrupted, sent));
    assert!(ended.session_open);
}

#[test]
fn the_progress_counts_down_and_the_estimate_follows_the_bus() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let left: Vec<u32> = bus.shown.iter().map(|(_, pace)| pace.blocks_left).collect();
    assert!(left.is_sorted_by(|a, b| a >= b), "{left:?}");
    assert_eq!((left.first(), left.last()), (Some(&PAGES), Some(&0)));
    let frames_of_a_block = 2 + 49 + 2;
    let last = bus.shown.iter().rfind(|(_, pace)| pace.blocks_left > 0).expect("a block").1;
    assert!(last.block_ms.expect("a pace").abs_diff(frames_of_a_block * FRAME_MS) < FRAME_MS, "{last:?}");
}

struct Silenced<'a> {
    bus: &'a mut Bus,
    short: u8,
}

impl UpdateLink for Silenced<'_> {
    fn step(&mut self, step: DeviceFirmwareStep) -> Result<Option<DeviceFirmwareAnswer>, Passive> {
        self.bus.step(step)
    }

    fn block(&mut self, block: u32, from_frame: u8) -> Result<Option<FirmwareBlockOutcome>, Passive> {
        self.bus.block(block, from_frame)
    }

    fn presence(&mut self, short_address: u8) -> Result<Reading<()>, Passive> {
        self.bus.presence(short_address)
    }

    fn identity(&mut self, short_address: u8) -> Result<Reading<Found>, Passive> {
        let found = self.bus.identity(short_address)?;
        let silenced = short_address == self.short && matches!(found, Reading::Got(Found { version: NEW, .. }));
        Ok(if silenced { Reading::Silence } else { found })
    }

    fn now_ms(&self) -> u32 {
        self.bus.now_ms()
    }

    fn wait(&mut self, ms: u32) -> Result<(), Passive> {
        self.bus.wait(ms)
    }

    fn is_cancelled(&self) -> bool {
        self.bus.is_cancelled()
    }

    fn keep(&mut self, record: &UpdateRecord) {
        self.bus.keep(record);
    }

    fn show(&mut self, record: &UpdateRecord, pace: Pace) {
        self.bus.show(record, pace);
    }
}

fn stopped_by_a_crash(bus: &mut Bus, block: u32) -> UpdateRecord {
    bus.events.push((block, Some(Box::new(|bus| bus.passive = true))));
    let _lost_with_the_memory = run(bus);
    bus.passive = false;
    bus.kept.iter().rfind(|record| record.phase == Phase::Sending).cloned().expect("a checkpoint")
}

#[test]
fn a_bus_that_carries_nothing_is_waited_for_and_then_given_up() {
    let mut bus = Bus::two().at(40, |bus| bus.dead = true);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Completed, vec![ButtonState::NoAnswer; 2]));
    assert!((30 * MINUTE..40 * MINUTE).contains(&bus.now), "{} ms", bus.now);
}

#[test]
fn a_restart_nobody_heard_is_sent_again() {
    let mut bus = Bus::two();
    bus.mutes = vec![(1, RESTART_1, 2)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
}

#[test]
fn a_button_that_never_holds_the_whole_image_is_given_up_after_three_rounds() {
    let mut bus = Bus::two();
    bus.mutes = vec![(1, FINISH, u32::MAX)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Incomplete]);
    assert_eq!(bus.blocks.len(), 1 + 3 * PAGES as usize);
}

#[test]
fn a_button_that_heard_nothing_for_a_while_gets_only_what_it_missed() {
    let mut bus = Bus::two().at(20, |bus| bus.hears_nothing_until = Some((1, bus.now + 40 * 53 * FRAME_MS)));
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    let again = bus.blocks.len() - each_block_once().len();
    assert!((40..=64).contains(&again), "{again} blocks go again");
}

#[test]
fn a_button_that_restarted_just_before_the_crash_goes_to_its_trial() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let mut record = bus.kept.iter().find(|record| record.next_block > PAGES).cloned().expect("the last checkpoint");
    record.phase = Phase::Sending;
    record.buttons.iter_mut().for_each(|button| (button.state, button.joined) = (ButtonState::Receiving, true));
    bus.blocks.clear();
    let ended = Transfer::new(&mut bus, record).resumed().run();
    assert_eq!((states(&ended), bus.blocks.len()), (vec![ButtonState::Updated; 2], 0));
}

#[test]
fn a_block_paused_by_the_loss_of_the_active_role_ends_the_update() {
    let mut bus = Bus::two();
    bus.pauses = VecDeque::from([(5, 20, FirmwarePauseCause::Passive)]);
    assert_eq!(run(&mut bus).phase, Phase::Interrupted);
    assert_eq!(bus.blocks.last(), Some(&4));
}

#[test]
fn a_passive_controller_does_not_begin_and_does_not_wait() {
    let mut bus = Bus::two();
    bus.passive = true;
    assert_eq!((run(&mut bus).phase, bus.now), (Phase::Interrupted, 0));
}

#[test]
fn a_controller_that_gets_the_bus_soon_after_its_start_goes_on() {
    let mut bus = Bus::two();
    let record = stopped_by_a_crash(&mut bus, 40);
    bus.passive = true;
    bus.active_at = Some(bus.now + MINUTE / 2);
    assert_eq!(states(&Transfer::new(&mut bus, record).resumed().run()), [ButtonState::Updated; 2]);
}

fn of_another_package() -> Image {
    Image::new(OLD, 5, true).in_session(*b"ANOTHER1")
}

#[test]
fn the_record_is_kept_and_shown_before_the_first_frame() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    assert_eq!(bus.frames_before_a_record, Some(0));
    assert_eq!((states(&bus.kept[0]), states(&bus.shown[0].0)), (vec![ButtonState::Waiting; 2], vec![ButtonState::Waiting; 2]));
}

#[test]
fn a_session_of_another_package_is_closed_before_ours_opens() {
    let mut bus = Bus::two();
    bus.put_in_a_session_of(&of_another_package());
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert_eq!(bus.blocks, each_block_once());
    let place = |frame| bus.sent.iter().position(|sent| *sent == frame);
    assert!(place(CANCEL).is_some() && place(CANCEL) < place(START_0));
}

#[test]
fn a_crash_before_any_button_joined_leaves_nothing_to_go_on_with() {
    let mut bus = Bus::two();
    bus.put_in_a_session_of(&of_another_package());
    let ended = Transfer::new(&mut bus, UpdateRecord { session_open: true, ..begun() }).resumed().run();
    assert_eq!((states(&ended), &bus.blocks), (vec![ButtonState::Updated; 2], &each_block_once()));
}

#[test]
fn the_role_lost_right_after_a_start_leaves_a_session_to_close() {
    let mut bus = Bus::two().after(START_1, |bus| bus.passive = true);
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Interrupted; 2]);
    assert!(ended.session_open && bus.blocks.is_empty());
    assert!(bus.kept.iter().any(|record| record.session_open && record.phase == Phase::Sending), "a crash there knows it too");
    bus.passive = false;
    assert!(bus.ask(RUNNING) && close_the_left_session(&mut bus, &ended) && !bus.ask(RUNNING));
}

#[test]
fn a_button_given_up_for_its_silence_is_let_out_of_the_session() {
    let mut bus = Bus::two().at(40, |bus| bus.hears_nothing_until = Some((1, bus.now + 40 * MINUTE)));
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::NoAnswer]);
    assert!(bus.sent.contains(&CANCEL) && !ended.session_open);
}

#[test]
fn a_cancel_between_the_finish_and_the_restart_leaves_the_old_image() {
    let mut bus = Bus::two().after(FINISH, |bus| bus.cancelled = true);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Cancelled, vec![ButtonState::Cancelled; 2]));
    assert!(!bus.sent.contains(&RESTART_0) && !bus.sent.contains(&RESTART_1));
    assert_eq!((bus.installed(0), bus.installed(1)), (Some(OLD), Some(OLD)));
    let holds = |bus: &mut Bus, short: u8| bus.ask([short << 1 | 1, 0xFB, 0x06, 0x00]);
    assert!(!holds(&mut bus, 0) && !holds(&mut bus, 1), "the whole image is not left for a stray restart");
    assert!(!bus.ask(RUNNING) && !ended.session_open);
}

#[test]
fn from_the_first_restart_on_there_is_nothing_to_cancel() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let can = |state| {
        let found = bus.kept.iter().filter(|record| states(record) == [state; 2]);
        found.map(UpdateRecord::can_be_cancelled).collect::<Vec<_>>()
    };
    assert_eq!((can(ButtonState::Ready), can(ButtonState::Restarting)), (vec![true], vec![false]));
}

#[test]
fn a_cancel_while_one_button_tries_the_image_stops_only_the_other() {
    let mut bus = Bus::two().at(40, |bus| bus.power(1, false)).after(RESTART_0, |bus| bus.cancelled = true);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Cancelled, vec![ButtonState::Updated, ButtonState::Cancelled]));
    assert_eq!(bus.installed(0), Some(NEW));
}

#[test]
fn a_finish_nobody_heard_goes_again_and_not_the_image() {
    let mut bus = Bus::two();
    bus.mutes = vec![(1, FINISH, 2)];
    let ended = run(&mut bus);
    assert_eq!((states(&ended), &bus.blocks), (vec![ButtonState::Updated; 2], &each_block_once()));
}

#[test]
fn a_whole_image_found_after_a_crash_is_not_wiped_by_a_start() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let ready = bus.kept.iter().find(|record| states(record) == [ButtonState::Ready; 2]).cloned().expect("both hold it");
    let mut again = Bus::two();
    let _record = stopped_by_a_crash(&mut again, PAGES);
    let _last = again.block(PAGES, 0);
    let _finished = again.step(DeviceFirmwareStep::Session(FirmwareSessionAction::Finish));
    again.sent.clear();
    again.blocks.clear();
    let mut record = ready;
    record.buttons.iter_mut().for_each(|button| button.state = ButtonState::Left);
    let ended = Transfer::new(&mut again, record).resumed().run();
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert!(!again.sent.contains(&START_0) && again.blocks.is_empty());
}

#[test]
fn a_button_is_in_the_session_only_with_the_information_block() {
    let mut bus = Bus::two();
    bus.deaf_to = vec![(1, 0, 2)];
    let ended = run(&mut bus);
    assert_eq!((states(&ended), bus.times(0)), (vec![ButtonState::Updated; 2], 3));
    assert_eq!(bus.blocks.len(), PAGES as usize + 3);
}

#[test]
fn a_button_that_never_takes_the_information_is_given_up_and_the_other_is_updated() {
    for deaf in [0, 1] {
        let mut bus = Bus::two();
        bus.deaf_to = vec![(deaf, 0, u32::MAX)];
        let ended = run(&mut bus);
        assert_eq!((ended.buttons[deaf].state, ended.buttons[1 - deaf].state), (ButtonState::Incomplete, ButtonState::Updated));
        assert!(!ended.buttons[deaf].joined && !ended.session_open && !bus.ask(RUNNING));
    }
}

#[test]
fn a_bad_end_of_a_pass_does_not_make_a_button_deaf() {
    let mut bus = Bus::two();
    bus.deaf_to = (PAGES - 3..=PAGES).map(|block| (1, block, 8)).collect();
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
}

#[test]
fn each_button_has_three_passes_of_its_own() {
    let mut bus = Bus::two().at(PAGES, |bus| {
        bus.power(1, false);
        bus.returns = Some((bus.now, vec![1]));
    });
    bus.deaf_to = vec![(0, 7, u32::MAX), (1, 50, 17)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Incomplete, ButtonState::Updated]);
}

#[test]
fn a_pass_a_button_joined_midway_is_not_one_of_its_three() {
    let mut bus = Bus::two().at(20, |bus| {
        bus.power(1, false);
        bus.returns = Some((bus.now, vec![1]));
    });
    bus.deaf_to = vec![(1, 50, 3 * 8)];
    assert_eq!(states(&run(&mut bus)), [ButtonState::Updated; 2]);
}

#[test]
fn the_progress_stands_while_only_an_absent_button_is_awaited() {
    let after_the_last_look = PAGES - 1;
    for lost_at in [40, after_the_last_look] {
        let mut bus = Bus::two().at(lost_at, |bus| bus.power(1, false));
        let _ended = run(&mut bus);
        let waiting = bus.shown.iter().filter(|(record, _)| states(record) == [ButtonState::Trying, ButtonState::Absent]);
        let told: Vec<_> = waiting.map(|(record, pace)| (record.percent(), pace.seconds_left(), record.holds_the_bus())).collect();
        assert!(told.len() > 2 && told.iter().all(|told| *told == (100, None, false)), "{told:?}");
    }
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    assert!(bus.shown.iter().filter(|(record, _)| states(record) == [ButtonState::Receiving; 2]).all(|(record, _)| record.holds_the_bus()));
}

#[test]
fn an_ended_update_keeps_the_share_it_sent() {
    let mut cancelled = Bus::two().at(40, |bus| bus.cancelled = true);
    assert_eq!(run(&mut cancelled).percent(), 40);
    let mut bus = Bus::two();
    assert_eq!(run(&mut bus).percent(), 100);
    let trying = bus.kept.iter().find(|record| record.phase == Phase::Trying).cloned().expect("a trial");
    assert_eq!(Transfer::new(&mut bus, trying).resumed().run().percent(), 100);
}

#[test]
fn the_pace_is_unknown_until_a_block_went() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let first = bus.shown.iter().position(|(_, pace)| pace.seconds_left().is_some()).expect("an estimate");
    let (record, pace) = &bus.shown[first];
    assert_eq!((states(record), pace.blocks_left), (vec![ButtonState::Receiving; 2], PAGES - 1));
}

#[test]
fn a_read_that_gave_way_to_a_person_is_neither_silence_nor_an_absence() {
    let mut bus = Bus::two().at(BLOCKS_BETWEEN_LOOKS, |bus| bus.preempted_reads = 3);
    bus.preempted_reads = 3;
    let ended = run(&mut bus);
    assert!(ended.buttons.iter().all(|button| (button.state, button.from_version) == (ButtonState::Updated, Some(OLD))));
    assert!(bus.kept.iter().all(|record| !states(record).contains(&ButtonState::Absent)));
}

#[test]
fn a_role_lost_in_the_trial_leaves_the_verdict_unknown() {
    let mut bus = Bus::two();
    bus.active_at = Some(DEADLINE);
    let mut bus = bus.after(RESTART_1, |bus| bus.passive = true);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Interrupted, vec![ButtonState::Unjudged; 2]));

    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let trying = bus.kept.iter().find(|record| record.phase == Phase::Trying).cloned().expect("a trial");
    bus.passive = true;
    let ended = Transfer::new(&mut bus, trying).resumed().run();
    assert_eq!((ended.phase, states(&ended)), (Phase::Interrupted, vec![ButtonState::Unjudged; 2]));
}

#[test]
fn a_button_away_at_some_look_of_every_pass_is_given_up() {
    let away = 45_000;
    let mut bus = Bus::two().after_each(BEGIN_50, move |bus| bus.hears_nothing_until = Some((1, bus.now + away)));
    bus.deaf_to = vec![(1, 50, u32::MAX)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Incomplete]);
    assert!(!ended.session_open && !bus.ask(RUNNING));
}

#[test]
fn a_button_stuck_before_the_information_does_not_make_the_other_one_deaf() {
    for stuck in [0, 1] {
        let mut bus = Bus::two();
        bus.deaf_to = vec![(stuck, 0, u32::MAX), (1 - stuck, 50, 2)];
        let ended = run(&mut bus);
        assert_eq!((ended.buttons[stuck].state, ended.buttons[1 - stuck].state), (ButtonState::Incomplete, ButtonState::Updated));
    }
}

#[test]
fn a_role_lost_between_two_restarts_leaves_the_second_button_as_it_was() {
    let mut bus = Bus::two().after(RESTART_0, |bus| bus.passive = true);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Interrupted, vec![ButtonState::Unjudged, ButtonState::Interrupted]));
    assert!(!bus.sent.contains(&RESTART_1));
    let before_the_frame = bus.kept.iter().find(|record| record.any(ButtonState::is_on_trial)).expect("kept before the restart");
    assert_eq!(states(before_the_frame), [ButtonState::Restarting; 2], "a crash there asks both again");
}

#[test]
fn a_button_that_lost_its_power_before_the_restart_gets_the_image_again() {
    let mut bus = Bus::two().after(RESTART_0, |bus| bus.blink(1));
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert_eq!((bus.times(PAGES), bus.installed(1)), (2, Some(NEW)));
}

#[test]
fn a_button_that_is_off_at_the_restart_is_awaited_and_gets_the_image_again() {
    let mut bus = Bus::two().after(RESTART_0, |bus| {
        bus.power(1, false);
        bus.returns = Some((bus.now + 10 * MINUTE, vec![1]));
    });
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert!(bus.kept.iter().any(|record| states(record) == [ButtonState::Trying, ButtonState::Absent]));
}

#[test]
fn a_button_that_loses_its_power_before_every_restart_is_given_up() {
    let mut bus = Bus::two().after_each(HOLDS_1, |bus| bus.blink(1));
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Incomplete]);
}

#[test]
fn an_accepted_cancel_is_the_ending_even_when_nobody_was_left_to_stop() {
    let mut bus = Bus::two().at(40, |bus| bus.power(1, false));
    bus.cancelled_when = Some(ButtonState::NoAnswer);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Cancelled, vec![ButtonState::Updated, ButtonState::NoAnswer]));
}

#[test]
fn an_accepted_cancel_is_the_ending_even_when_the_role_is_lost_with_it() {
    let mut bus = Bus::two().at(9, |bus| (bus.cancelled, bus.passive) = (true, true));
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended), ended.session_open), (Phase::Cancelled, vec![ButtonState::Cancelled; 2], true));
}

#[test]
fn an_image_is_taken_back_also_from_a_button_that_missed_the_start() {
    let mut bus = Bus::two().after(FINISH, |bus| {
        bus.cancelled = true;
        bus.mutes = vec![(1, START_1, 2)];
    });
    let ended = run(&mut bus);
    assert_eq!(ended.phase, Phase::Cancelled);
    assert!(!bus.ask(HOLDS_1), "the whole image is not left for a stray restart");
    assert!(!bus.ask(RUNNING) && !ended.session_open);
}

#[test]
fn a_session_changed_while_the_controller_was_down_is_taken_over_by_our_information() {
    let mut bus = Bus::two();
    let record = stopped_by_a_crash(&mut bus, 41);
    bus.put_in_a_session_of(&of_another_package());
    bus.blocks.clear();
    let ended = Transfer::new(&mut bus, record).resumed().run();
    assert_eq!((states(&ended), bus.blocks[0]), (vec![ButtonState::Updated; 2], 0));
    let (rest, whole) = (PAGES as usize - 32, PAGES as usize);
    assert_eq!(bus.blocks.len(), 1 + rest + whole, "no block is offered to a session that cannot take it");
}

#[test]
fn a_button_away_at_the_end_of_every_pass_is_given_up() {
    let away = MINUTE / 3;
    let mut bus = Bus::two().after_each(FINISH, move |bus| bus.hears_nothing_until = Some((1, bus.now + away)));
    bus.deaf_to = vec![(1, 50, u32::MAX)];
    assert_eq!(states(&run(&mut bus)), [ButtonState::Updated, ButtonState::Incomplete]);
}

#[test]
fn the_passes_a_button_was_away_for_are_not_its_own() {
    let mut bus = Bus::two().at(40, |bus| {
        bus.power(1, false);
        bus.returns = Some((bus.now + 10 * MINUTE, vec![1]));
    });
    bus.deaf_to = vec![(0, 50, 16)];
    assert_eq!(states(&run(&mut bus)), [ButtonState::Updated; 2]);
}

fn restarting(phase: Phase) -> UpdateRecord {
    let mut record = UpdateRecord { phase, session_open: true, next_block: PAGES + 1, sent: PAGES, ..begun() };
    record.buttons.iter_mut().for_each(|button| (button.state, button.joined) = (ButtonState::Restarting, true));
    record
}

#[test]
fn a_crash_around_the_restart_does_not_wipe_a_button_that_is_only_silent() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    bus.sent.clear();
    let mut link = Silenced { bus: &mut bus, short: 1 };
    let ended = Transfer::new(&mut link, restarting(Phase::Sending)).resumed().run();
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::NoAnswer]);
    assert!(!bus.sent.contains(&START_1));
}

#[test]
fn a_crash_before_the_restart_and_a_lost_image_send_it_again() {
    let mut bus = Bus::two().after(RESTART_0, |bus| bus.passive = true);
    let ended = Transfer::new(&mut bus, restarting(Phase::Sending)).resumed().run();
    assert_eq!(bus.times(PAGES), 1);
    assert_eq!(states(&ended), [ButtonState::Unjudged, ButtonState::Interrupted], "the second order was not given");
}

#[test]
fn a_button_found_untried_when_nothing_is_sent_any_more_was_interrupted() {
    let mut bus = Bus::two();
    let ended = Transfer::new(&mut bus, restarting(Phase::Trying)).resumed().run();
    assert_eq!((ended.phase, states(&ended)), (Phase::Interrupted, vec![ButtonState::Interrupted; 2]));
    assert!(bus.blocks.is_empty());
}

#[test]
fn a_checkpoint_after_an_accepted_cancel_remembers_it() {
    let mut bus = Bus::two().after(FEATURES_0, |bus| bus.cancelled = true);
    let _ended = run(&mut bus);
    assert!(bus.kept.iter().any(|record| record.phase == Phase::Sending && record.cancelled));
}

#[test]
fn a_button_that_took_the_place_of_the_chosen_one_is_not_updated() {
    let mut bus = Bus::two();
    bus.replace(1);
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Completed, vec![ButtonState::Updated, ButtonState::Replaced]));
    assert!(!bus.sent.contains(&START_1) && !bus.sent.contains(&RESTART_1));
    assert_eq!((bus.installed(1), ended.buttons[1].from_version), (Some(OLD), None));
}

#[test]
fn a_button_replaced_during_the_transfer_leaves_the_new_one_as_it_is() {
    let mut bus = Bus::two().at(40, |bus| {
        bus.replace(1);
        bus.power(1, false);
        bus.returns = Some((bus.now + 60 * FRAME_MS * BLOCKS_BETWEEN_LOOKS, vec![1]));
        bus.sent.clear();
    });
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Replaced]);
    assert!(!bus.sent.contains(&START_1) && !bus.sent.contains(&RESTART_1));
    assert_eq!(bus.installed(1), Some(OLD));
}

#[test]
fn a_button_replaced_before_its_restart_gives_the_new_one_no_restart() {
    let mut bus = Bus::two().after(FINISH, |bus| bus.replace(1));
    bus.mutes = vec![(1, FINISH, 1)];
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Replaced]);
    assert!(!bus.sent.contains(&RESTART_1));
}

#[test]
fn a_button_replaced_in_its_trial_has_no_verdict() {
    for replaced_at in [MINUTE, 25 * MINUTE] {
        let mut bus = Bus::two().after(RESTART_1, move |bus| bus.replaced_at = Some((bus.now + replaced_at, 1)));
        let ended = run(&mut bus);
        assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Replaced]);
        assert!(bus.replaced_at.is_none() && bus.installed(1) == Some(OLD));
    }
}

#[test]
fn a_cancel_does_not_start_a_transfer_in_a_button_nobody_chose() {
    let mut bus = Bus::two().after(HOLDS_1, |bus| {
        bus.replace(1);
        bus.cancelled = true;
        bus.sent.clear();
    });
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Cancelled, vec![ButtonState::Cancelled, ButtonState::Replaced]));
    assert!(bus.sent.contains(&START_0) && !bus.sent.contains(&START_1));
}

#[test]
fn a_serial_read_wrong_once_is_not_a_replacement() {
    for wrong in [1, 2] {
        let mut bus = Bus::two();
        bus.misread_serials = wrong;
        assert_eq!(states(&run(&mut bus)), [ButtonState::Updated; 2]);
    }
}

#[test]
fn a_version_read_wrong_once_is_not_an_image_that_went_back() {
    let mut bus = Bus::two().after(RESTART_1, |bus| bus.version_misread_from = Some(bus.now + 25 * MINUTE));
    assert_eq!(states(&run(&mut bus)), [ButtonState::Updated; 2]);
    assert!(bus.version_misread_from.is_none(), "nobody read a version after the trial");
}

#[test]
fn a_button_whose_serial_is_never_read_gets_no_start() {
    let mut bus = Bus::two();
    bus.unreadable = Some(1);
    let ended = run(&mut bus);
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Incomplete]);
    assert!(!bus.sent.contains(&START_1) && !bus.sent.contains(&RESTART_1));
}

#[test]
fn a_button_that_runs_the_image_already_is_passed_by_as_up_to_date() {
    let mut bus = Bus::two();
    bus.buttons[1] = button_of(1, identity(serial_of(1), NEW, Image::GTIN));
    let ended = run(&mut bus);
    assert_eq!((states(&ended), ended.buttons[1].from_version), (vec![ButtonState::Updated, ButtonState::UpToDate], Some(NEW)));
    assert!(!bus.sent.contains(&START_1));

    let mut bus = Bus::two();
    (0..2).for_each(|short| bus.buttons[usize::from(short)] = button_of(short, identity(serial_of(short), NEW, Image::GTIN)));
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended), ended.percent()), (Phase::Completed, vec![ButtonState::UpToDate; 2], 0));
    assert!(bus.blocks.is_empty() && !START_BOTH.iter().any(|start| bus.sent.contains(start)));
}

#[test]
fn a_button_that_did_not_start_the_image_it_holds_is_told_from_one_that_went_back() {
    let mut bus = Bus::two();
    bus.mutes = vec![(1, RESTART_1, u32::MAX)];
    let ended = run(&mut bus);
    assert_eq!((ended.phase, states(&ended)), (Phase::Completed, vec![ButtonState::Updated, ButtonState::NotStarted]));
    assert!(bus.ask(HOLDS_1), "it still holds the whole image");
}

#[test]
fn a_restart_of_the_controller_remembers_which_button_was_chosen() {
    let mut bus = Bus::two();
    let record = stopped_by_a_crash(&mut bus, 40);
    bus.replace(1);
    let begun = bus.sent.len();
    let ended = Transfer::new(&mut bus, record).resumed().run();
    assert_eq!(states(&ended), [ButtonState::Updated, ButtonState::Replaced]);
    assert!(!bus.sent_since(begun, START_1) && !bus.sent_since(begun, RESTART_1));
}

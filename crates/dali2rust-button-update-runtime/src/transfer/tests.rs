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
const RESTART_1: [u8; 4] = [0x03, 0xFB, 0x01, 0x00];
const CANCEL: [u8; 4] = [0xBF, 0xFB, 0x04, 0x00];

type Event = Box<dyn FnMut(&mut Bus)>;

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
    shown: Vec<(UpdateRecord, Pace)>,
    events: Vec<(u32, Option<Event>)>,
}

fn identity(short: u8, gtin: [u8; 6]) -> [u8; 18] {
    [&gtin[..], &OLD, &[short; 8], &Image::HARDWARE].concat().try_into().expect("the identity of bank 0")
}

fn button((short, gtin): (u8, &[u8; 6])) -> DeviceFleet {
    let spec = InputDeviceSpec {
        short_address: Some(short),
        random_address: u32::from(short),
        application_controller: false,
        manual_config: None,
        button: Some(ButtonSpec { identity: identity(short, *gtin), port_mode: PortMode::FourKeys, generation: 1 }),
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
            shown: Vec::new(),
            events: Vec::new(),
        }
    }

    fn two() -> Self {
        Self::with(&[Image::GTIN; 2])
    }

    fn at(mut self, block: u32, event: impl FnMut(&mut Self) + 'static) -> Self {
        self.events.push((block, Some(Box::new(event))));
        self
    }

    fn send(&mut self, bytes: [u8; 4]) -> TransferOutcome {
        self.send_past(bytes, &[])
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

    fn bring_back(&mut self) {
        if let Some((_, buttons)) = self.returns.take_if(|(at, _)| self.now >= *at) {
            buttons.into_iter().for_each(|button| self.power(button, true));
        }
    }

    fn installed(&mut self, short: u8) -> Option<Version> {
        let button = self.buttons.get_mut(usize::from(short))?;
        button.exchange24([0xC1, 0x31, 0x00], false);
        button.exchange24([0xC1, 0x30, 0x09], false);
        let mut byte = || match button.exchange24([short << 1 | 1, 0xFE, 0x3C], true) {
            TransferOutcome::Answer(value) => Some(value),
            _ => None,
        };
        Some([byte()?, byte()?])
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

    fn answers(&mut self, short_address: u8) -> Result<bool, Passive> {
        self.version(short_address).map(|version| version.is_some())
    }

    fn version(&mut self, short_address: u8) -> Result<Option<Version>, Passive> {
        if self.passive {
            return Err(Passive);
        }
        let away = self.hears_nothing_until.is_some_and(|(button, until)| button == usize::from(short_address) && self.now < until);
        if self.dead || away {
            return Ok(None);
        }
        let back = self.rolls_back.is_some_and(|(short, after)| short == short_address && self.now >= after);
        let version = self.installed(short_address);
        Ok(version.map(|version| if back { OLD } else { version }))
    }

    fn now_ms(&self) -> u32 {
        assert!(self.now < DEADLINE, "the update never ends");
        self.now
    }

    fn wait(&mut self, ms: u32) -> Result<(), Passive> {
        self.now += ms;
        self.passive &= self.active_at.is_none_or(|at| self.now < at);
        self.bring_back();
        Ok(())
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn keep(&mut self, record: &UpdateRecord) {
        self.kept.push(record.clone());
    }

    fn show(&mut self, record: &UpdateRecord, pace: Pace) {
        self.shown.push((record.clone(), pace));
    }
}

fn begun() -> UpdateRecord {
    let button = |short_address| ButtonProgress { short_address, from_version: None, state: ButtonState::Waiting };
    UpdateRecord {
        operation_key: "btn-fw-0-1".into(),
        adapter_id: 0,
        version: NEW,
        session: *b"BDD-0001",
        pages: PAGES,
        next_block: 1,
        phase: Phase::Sending,
        session_left_open: false,
        buttons: vec![button(0), button(1)],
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
    assert!(!ended.session_left_open && !bus.sent.contains(&CANCEL));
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
    assert!(bus.sent.contains(&CANCEL), "the button is not left in the session");
    assert!(!bus.ask(RUNNING) && !ended.session_left_open);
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
    assert!(!bus.ask(RUNNING) && !ended.session_left_open);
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
        let ended = Transfer::new(&mut bus, record).run();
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
    let ended = Transfer::new(&mut bus, record).run();
    assert_eq!(states(&ended), [ButtonState::Updated; 2]);
    assert!(bus.blocks.is_empty(), "{:?}", bus.blocks);
}

#[test]
fn a_restart_in_the_trial_reads_the_verdict_and_sends_nothing() {
    let mut bus = Bus::two();
    let _ended = run(&mut bus);
    let trying = bus.kept.iter().find(|record| record.phase == Phase::Trying).cloned().expect("a trial");
    bus.blocks.clear();
    let ended = Transfer::new(&mut bus, trying).run();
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
    assert!(ended.session_left_open && !bus.sent.contains(&CANCEL));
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
    let ended = Transfer::new(&mut bus, record).run();
    assert_eq!((ended.phase, bus.sent.len()), (Phase::Interrupted, sent));
    assert!(ended.session_left_open);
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
    assert!(last.block_ms.abs_diff(frames_of_a_block * FRAME_MS) < FRAME_MS, "{last:?}");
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

    fn answers(&mut self, short_address: u8) -> Result<bool, Passive> {
        self.bus.answers(short_address)
    }

    fn version(&mut self, short_address: u8) -> Result<Option<Version>, Passive> {
        let version = self.bus.version(short_address)?;
        Ok(version.filter(|version| short_address != self.short || *version != NEW))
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
    record.buttons.iter_mut().for_each(|button| button.state = ButtonState::Receiving);
    bus.blocks.clear();
    let ended = Transfer::new(&mut bus, record).run();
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
    assert_eq!(states(&Transfer::new(&mut bus, record).run()), [ButtonState::Updated; 2]);
}

use dali2rust_button_record::statistics::Counter;
use dali2rust_button_record::{Source, Turn};

use crate::banks::Identity;
use crate::button::{event_code, passes, Gesture, Key, KeyEvent, SecondPress};
use crate::device::{Device, Effects, Inputs};
use crate::encoder::Encoder;
use crate::event::{event_frame, power_notification_frame};
use crate::frame::{Received, Reply, FORWARD_16, FORWARD_24};
use crate::governor::Governor;
use crate::outbox::{Outbox, Outcome, Transmit, Work, TRANSACTION_PRIORITY};
use crate::run::Runner;
use crate::settings::{Settings, KEYS, SETTINGS_BYTES, SETTINGS_WORDS};
use crate::statistics::{LineCounts, Uptime};
use crate::time::{Micros, Timer, MILLISECOND};
use crate::update::Update;
use crate::variables::{instance_count, instance_kind, key_of, Instance, InstanceKind, Variables, VARIABLE_WORDS};

const NOTIFY_MIN: Micros = 1_300 * MILLISECOND;
const NOTIFY_SPAN: Micros = 3_600 * MILLISECOND;
const IDENTIFY_HALF_PERIOD: Micros = 500 * MILLISECOND;
const NOTIFY_PRIORITY: u8 = 2;
const PUSH_KEY: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InFlight {
    Nothing,
    Queued,
    Position,
    Replacement(u8),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stored<'a> {
    pub variables: Option<&'a [u32; VARIABLE_WORDS]>,
    pub settings: Option<(&'a [u32; SETTINGS_WORDS], u16)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unsaved {
    pub variables: bool,
    pub settings: bool,
    pub now: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Core {
    pub(crate) device: Device,
    keys: [Key; KEYS],
    encoder: Encoder,
    outbox: Outbox,
    in_flight: InFlight,
    runner: Runner,
    notify: Timer,
    governor: Governor,
    unsaved: Unsaved,
    uptime: Uptime,
    pub update: Update,
}

// IEC 62386-103 §9.9.1
fn may_drive_lamps(device: &Device, index: usize) -> bool {
    device.variables.application_active && device.variables.instances.get(index).is_some_and(|instance| instance.active)
}

fn acts_itself(device: &Device) -> bool {
    device.variables.application_active && device.settings.asks_nobody()
}

fn second_press(device: &Device, index: usize, config: &Instance) -> SecondPress {
    let replaced = || device.settings.action(index as u8, Source::Key(Gesture::Double)).is_some();
    if may_drive_lamps(device, index) && replaced() {
        SecondPress::Awaited
    } else if acts_itself(device) {
        SecondPress::Ignored
    } else if passes(Gesture::Double, config.filter) {
        SecondPress::Awaited
    } else {
        SecondPress::Timed
    }
}

fn reports(device: &Device, index: usize, passes: impl FnOnce(u8) -> bool) -> bool {
    let instance = device.variables.instances.get(index);
    instance.is_some_and(|instance| instance.active && passes(instance.filter)) && !acts_itself(device)
}

impl Core {
    #[must_use]
    pub fn new(identity: Identity, stored: &Stored, now: Micros, entropy: u32) -> Self {
        let restored = stored.settings.and_then(|(words, generation)| {
            Settings::from_words(words).map(|settings| (settings, generation))
        });
        let (settings, generation) = restored.unwrap_or((Settings::DEFAULT, 0));
        let mode = settings.port_mode();
        let variables = stored
            .variables
            .and_then(|words| Variables::from_words(words, mode))
            .unwrap_or(Variables::factory(mode));
        Self::started(Device::new(identity, settings, generation, variables), now, entropy)
    }

    fn started(device: Device, now: Micros, entropy: u32) -> Self {
        let delay = NOTIFY_MIN + entropy % NOTIFY_SPAN;
        Self {
            notify: if device.variables.power_notification {
                Timer::until(now.wrapping_add(delay))
            } else {
                Timer::STOPPED
            },
            device,
            keys: [Key::NEW; KEYS],
            encoder: Encoder::NEW,
            outbox: Outbox::EMPTY,
            in_flight: InFlight::Nothing,
            runner: Runner::NEW,
            governor: Governor::DARK,
            unsaved: Unsaved::default(),
            uptime: Uptime::starting(now),
            update: Update::IDLE,
        }
    }

    // IEC 62386-101 §4.11.5
    pub fn power_cycle(&mut self, now: Micros, entropy: u32) {
        let kept = &self.device;
        let device = Device::new(kept.identity, kept.settings, kept.bank.generation, kept.variables);
        let mut started = Self::started(device, now, entropy);
        (started.unsaved, started.uptime) = (self.unsaved, self.uptime);
        started.device.counts = kept.counts;
        (started.runner.counts, started.outbox.discarded) = (self.runner.counts, self.outbox.discarded);
        *self = started;
    }

    // IEC 62386-301 §9.4.7
    pub fn bus_down(&mut self) {
        self.reception_interrupted();
        self.silence();
        self.encoder.cancel();
        for key in &mut self.keys {
            key.cancel();
        }
    }

    fn silence(&mut self) {
        self.outbox.clear();
        self.runner.clear();
        self.in_flight = InFlight::Nothing;
    }

    pub fn reception_interrupted(&mut self) {
        self.device.interrupt();
        self.update.interrupt();
    }

    pub fn receive(&mut self, frame: &Received, line: impl FnOnce() -> LineCounts, entropy: u32) -> Reply {
        let transfer = self.update.receive(frame, self.device.variables.address, &self.device.identity);
        if frame.bits >= FORWARD_16 {
            self.runner.interrupted(frame.end);
            self.outbox.interrupted(frame.end);
        }
        if transfer != Reply::None {
            self.device.interrupt();
            return transfer;
        }
        let inputs = self.inputs_state();
        let reply = self.device.receive(frame, &inputs, entropy);
        let statistic = self.device.effects.statistics_read.take();
        self.apply_effects(frame.end);
        statistic.map_or(reply, |location| self.read_statistics(location, &line()))
    }

    fn read_statistics(&mut self, location: u8, line: &LineCounts) -> Reply {
        let value = Counter::at(location).map_or(0, |(counter, _)| self.counted(counter, line));
        self.device.statistics.read(location, value).map_or(Reply::None, Reply::Byte)
    }

    const fn counted(&self, counter: Counter, line: &LineCounts) -> u32 {
        match counter {
            Counter::Seconds => self.uptime.seconds,
            Counter::FramesReceived => line.frames_received,
            Counter::CommandsReceived => self.device.counts.commands,
            Counter::QueriesReceived => self.device.counts.queries,
            Counter::AnswersSent => line.answers,
            Counter::EventsSent => line.events,
            Counter::CommandsSent => line.commands,
            Counter::QueriesSent => line.queries,
            Counter::Lost => line.lost,
            Counter::Repeated => line.repeated,
            Counter::Collisions => line.collisions,
            Counter::Yielded => line.yielded,
            Counter::EventsDiscarded => self.outbox.discarded,
            Counter::ActionsDiscarded => self.runner.counts.discarded,
            Counter::ControllerAnswers => self.runner.counts.answers,
            Counter::ControllerSilences => self.runner.counts.silences,
            Counter::ActionsExecuted => self.runner.counts.executed,
        }
    }

    fn inputs_state(&self) -> Inputs {
        let mode = self.device.mode();
        let mut inputs = Inputs { position: self.encoder.position(), ..Inputs::default() };
        let states = inputs.pressed.iter_mut().zip(&mut inputs.stuck).enumerate();
        for (index, (pressed, stuck)) in states.take(instance_count(mode)) {
            if instance_kind(mode, index) == InstanceKind::Encoder {
                continue;
            }
            if let Some(key) = self.keys.get(key_of(mode, index)) {
                *pressed = key.is_pressed();
                *stuck = key.is_stuck();
            }
        }
        inputs
    }

    fn apply_effects(&mut self, now: Micros) {
        let effects = core::mem::take(&mut self.device.effects);
        self.unsaved.variables |= effects.variables_changed;
        self.unsaved.settings |= effects.settings_changed;
        self.unsaved.now |= effects.save_requested;
        if effects.settings_changed {
            self.bus_down();
            self.encoder = Encoder::NEW;
        }
        if effects.recentre {
            self.encoder.recentre();
        }
        self.queue_test(&effects, now);
    }

    fn queue_test(&mut self, effects: &Effects, now: Micros) {
        if let Some(frame) = effects.test_frame {
            self.outbox.push(Work::Test(frame), now);
        }
    }

    pub fn tick(&mut self, now: Micros) {
        self.uptime.tick(now);
        self.device.expire(now);
        self.update.expire(now);
        self.runner.expire(now);
        if self.notify.take_expired(now) {
            self.outbox.push(Work::PowerNotification, now);
        }
    }

    pub fn inputs(&mut self, now: Micros, pressed: u8) {
        self.tick(now);
        let mode = self.device.mode();
        if mode.has_encoder() {
            self.turned(now, pressed);
        }
        for index in 0..instance_count(mode) {
            if instance_kind(mode, index) == InstanceKind::Encoder {
                continue;
            }
            let key = key_of(mode, index);
            let Some(&config) = self.device.variables.instances.get(index) else {
                continue;
            };
            let device = &self.device;
            let double = || second_press(device, index, &config);
            let sampled = self.keys.get_mut(key);
            if let Some(event) = sampled.and_then(|state| state.sample(now, pressed >> key & 1 != 0, &config, double)) {
                self.key_event(index, config.filter, event, now);
            }
        }
    }

    fn key_event(&mut self, index: usize, filter: u8, event: KeyEvent, now: Micros) {
        if event.gesture == Some(Gesture::Double) && !passes(Gesture::Double, filter) {
            self.report(index, Gesture::Short, now);
            self.report(index, Gesture::Short, now);
        }
        for gesture in event.messages(filter).into_iter().flatten() {
            self.report(index, gesture, now);
        }
        for gesture in [event.gesture, event.edge].into_iter().flatten() {
            self.replace(index, gesture, now);
        }
    }

    fn report(&mut self, index: usize, gesture: Gesture, now: Micros) {
        if reports(&self.device, index, |filter| passes(gesture, filter)) {
            let mode = self.device.mode();
            let is_push = mode.has_push() && key_of(mode, index) == PUSH_KEY;
            if is_push && self.encoder.await_the_report(now) {
                self.outbox.push(Work::Position, now);
            }
            self.outbox.push(Work::Event { instance: index as u8, gesture }, now);
        }
    }

    fn replace(&mut self, index: usize, gesture: Gesture, now: Micros) {
        if gesture == Gesture::Pressed {
            self.runner.pressed(index);
        }
        self.run(index, Source::Key(gesture), false, now);
        if gesture == Gesture::LongRepeat {
            self.run(index, Source::Key(Gesture::LongStart), true, now);
        }
    }

    fn turned(&mut self, now: Micros, contacts: u8) {
        let settings = &self.device.settings;
        let detent = self.encoder.sample(contacts, settings.transitions_per_detent(), settings.encoder_reversed());
        if detent == 0 {
            return;
        }
        let push = &mut self.keys[PUSH_KEY];
        let pressed = settings.port_mode().has_push() && push.is_pressed();
        if pressed {
            push.turned();
        }
        self.runner.turned(0, now);
        self.run(0, Source::Knob(Turn::new(detent > 0, pressed)), false, now);
    }

    fn run(&mut self, index: usize, source: Source, repeated: bool, now: Micros) {
        if !self.may_drive_lamps(index) {
            return;
        }
        if let Some((at, action)) = self.device.settings.action(index as u8, source) {
            if action.repeats || !repeated {
                self.runner.start(at, &action, repeated, now);
            }
        }
    }

    fn may_drive_lamps(&self, index: usize) -> bool {
        may_drive_lamps(&self.device, index)
    }

    pub fn next(&mut self, now: Micros) -> Option<Transmit> {
        if self.device.is_quiescent() {
            self.silence();
            return None;
        }
        if self.runner.open_transaction().is_some() {
            if let Some(transmit) = self.next_replacement(now) {
                return Some(transmit);
            }
        }
        while let Some(work) = self.outbox.head() {
            if self.waits_for_the_knob(work) {
                break;
            }
            if let Some(transmit) = self.frame_of(&work) {
                self.in_flight = InFlight::Queued;
                return Some(transmit);
            }
            self.outbox.finish();
        }
        self.next_position(now).or_else(|| self.next_replacement(now))
    }

    fn next_replacement(&mut self, now: Micros) -> Option<Transmit> {
        let device = &self.device;
        let (id, transmit) = self.runner.next(&device.settings, now, |index| may_drive_lamps(device, usize::from(index)))?;
        self.in_flight = InFlight::Replacement(id);
        Some(transmit)
    }

    fn waits_for_the_knob(&self, work: Work) -> bool {
        work == Work::Position && self.knob_is_heard() && self.encoder.is_awaited()
    }

    fn knob_is_heard(&self) -> bool {
        self.device.mode().has_encoder() && reports(&self.device, 0, |filter| filter & 1 != 0)
    }

    fn next_position(&mut self, now: Micros) -> Option<Transmit> {
        self.in_flight = InFlight::Nothing;
        let config = self.device.variables.instances[0];
        let enabled = self.knob_is_heard();
        if !enabled {
            self.encoder.pause();
        }
        if !enabled || !self.encoder.report_due(now, &config) {
            return None;
        }
        self.in_flight = InFlight::Position;
        let data = event_frame(&self.device.variables, InstanceKind::Encoder, 0, self.encoder.offered());
        Some(Transmit { data, bits: FORWARD_24, priority: config.priority, expects_answer: false })
    }

    fn frame_of(&self, work: &Work) -> Option<Transmit> {
        let variables = &self.device.variables;
        let first = |priority: u8| if self.outbox.step == 0 { priority } else { TRANSACTION_PRIORITY };
        let event = |data: u32, priority: u8| Transmit { data, bits: FORWARD_24, priority, expects_answer: false };
        match *work {
            Work::Event { instance, gesture } => {
                let index = usize::from(instance);
                let config = variables.instances.get(index)?;
                let kind = self.device.kind(index);
                reports(&self.device, index, |filter| passes(gesture, filter))
                    .then(|| event(event_frame(variables, kind, index, event_code(gesture)), config.priority))
            }
            Work::Position => None,
            Work::PowerNotification => Some(event(power_notification_frame(variables), NOTIFY_PRIORITY)),
            Work::Test(test) => Some(Transmit {
                data: test.data,
                bits: test.bits,
                priority: if test.transaction { first(test.priority) } else { test.priority },
                expects_answer: false,
            }),
        }
    }

    pub fn transmitted(&mut self, now: Micros, outcome: Outcome) {
        match (core::mem::replace(&mut self.in_flight, InFlight::Nothing), outcome) {
            (InFlight::Nothing, _) | (InFlight::Position, Outcome::Lost) => {}
            (InFlight::Position, Outcome::Sent(_)) => {
                let config = self.device.variables.instances[0];
                self.encoder.reported(now, &config);
            }
            (InFlight::Replacement(id), outcome) => {
                if let Some(shown) = self.runner.transmitted(id, &self.device.settings, outcome, now) {
                    self.show(usize::from(shown.instance), shown.on, now);
                }
            }
            (InFlight::Queued, Outcome::Lost) => self.outbox.retry(now),
            (InFlight::Queued, Outcome::Sent(_)) => self.sent(),
        }
    }

    fn sent(&mut self) {
        match self.outbox.head() {
            Some(Work::Test(test)) if self.outbox.step + 1 < test.count => self.outbox.advance(),
            _ => self.outbox.finish(),
        }
    }

    fn show(&mut self, index: usize, on: bool, now: Micros) {
        if self.device.has_feedback(index) {
            if let Some(light) = self.device.feedback.get_mut(index) {
                light.set(on, now);
            }
        }
    }

    pub fn supply(&mut self, store_mv: u16) {
        self.governor.measured(store_mv);
    }

    pub fn lights(&mut self, now: Micros) -> [u8; KEYS] {
        let mode = self.device.mode();
        let mut wanted = [0; KEYS];
        for index in 0..instance_count(mode) {
            if !self.device.has_feedback(index) {
                continue;
            }
            let config = self.device.variables.feedback.get(index);
            let shown = config.zip(self.device.feedback.get_mut(index)).map(|(config, light)| light.brightness(now, config));
            let blink = if (now / IDENTIFY_HALF_PERIOD) & 1 == 0 { u8::MAX } else { 0 };
            if let Some((light, shown)) = wanted.get_mut(key_of(mode, index)).zip(shown) {
                *light = if self.device.is_identifying() { blink } else { shown };
            }
        }
        let has_a_frame = self.outbox.head().is_some_and(|work| !self.waits_for_the_knob(work));
        self.governor.grant(wanted, has_a_frame || self.runner.wants_the_line(now))
    }

    pub fn offer_settings(&mut self, bytes: &[u8; SETTINGS_BYTES], now: Micros) -> bool {
        let Ok(settings) = Settings::parse(bytes) else {
            return false;
        };
        if settings.bytes() != self.device.settings.bytes() {
            self.device.bank.applied(&settings);
            self.device.commit(settings);
            self.apply_effects(now);
        }
        true
    }

    pub const fn store_settings(&mut self) {
        self.unsaved.settings = true;
    }

    pub fn offer_block(&mut self, number: u32, bytes: &[u8]) -> bool {
        self.update.offer_block(number, bytes, &self.device.identity)
    }

    #[must_use]
    pub const fn unsaved(&self) -> Unsaved {
        self.unsaved
    }

    #[must_use]
    pub fn variable_words(&self) -> [u32; VARIABLE_WORDS] {
        self.device.variables.to_words()
    }

    #[must_use]
    pub fn setting_words(&self) -> ([u32; SETTINGS_WORDS], u16) {
        (self.device.settings.to_words(), self.device.bank.generation)
    }

    pub fn saved(&mut self, saved: Unsaved) {
        self.unsaved.variables &= !saved.variables;
        self.unsaved.settings &= !saved.settings;
        self.unsaved.now &= !saved.now;
    }

    #[must_use]
    pub const fn address(&self) -> u8 {
        self.device.variables.address
    }

    #[must_use]
    pub fn has_encoder(&self) -> bool {
        self.device.mode().has_encoder()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::frame::FORWARD_32;
    use crate::settings::{PortMode, SettingsWriter, SETTINGS_BYTES};
    use crate::time::SECOND;
    use dali2rust_button_record::{Condition, NewAction, Step, Target};

    const FRAME_GAP: Micros = 17_000;
    const FRAME_TIME: Micros = 21_000;
    const UPDATE_TIME: Micros = 27_500;
    const ENABLE_RESTART: u32 = 0xFFFB_0200;
    const QUERY_RESTART: u32 = 0xFFFB_0600;
    const QUERY_UPDATE_FEATURES: u32 = 0xFFFB_0500;
    const SAVE: u32 = 0xFF_FE21;
    const SCAN: Micros = 4 * MILLISECOND;
    const RANDOM: u32 = 0x12_3456;
    const IDENTITY: Identity =
        Identity { gtin: [1, 2, 3, 4, 5, 6], firmware: [1, 0], serial: [1; 8], hardware: [1, 0] };

    pub(crate) struct Bus {
        pub core: Core,
        pub now: Micros,
        entropy: u32,
        pub counts: LineCounts,
        pub sent: Vec<Transmit>,
        pub line: fn(&Transmit, usize) -> Outcome,
    }

    impl Bus {
        pub fn new() -> Self {
            Self::starting_at(0)
        }

        pub fn starting_at(now: Micros) -> Self {
            let core = Core::new(IDENTITY, &Stored::default(), now, 0);
            Self { core, now, entropy: RANDOM, counts: LineCounts::default(), sent: Vec::new(), line: |_, _| Outcome::Sent(Reply::None) }
        }

        pub fn with_entropy(entropy: u32) -> Self {
            Self { entropy, ..Self::new() }
        }

        pub fn send_ending_at(&mut self, word: u32, end: Micros) -> Reply {
            self.now = end;
            let start = end.wrapping_sub(FRAME_TIME);
            self.core.receive(&Received { data: word, bits: FORWARD_24, start, end }, || self.counts, self.entropy)
        }

        pub fn send_after(&mut self, gap: Micros, word: u32) -> Reply {
            self.send_ending_at(word, self.now.wrapping_add(gap).wrapping_add(FRAME_TIME))
        }

        pub fn send(&mut self, word: u32) -> Reply {
            self.send_after(FRAME_GAP, word)
        }

        fn update_frame(&mut self, data: u32) -> Reply {
            let start = self.now.wrapping_add(FRAME_GAP);
            self.now = start.wrapping_add(UPDATE_TIME);
            self.core.receive(&Received { data, bits: FORWARD_32, start, end: self.now }, || self.counts, self.entropy)
        }

        pub fn twice(&mut self, word: u32) {
            assert_eq!(self.send(word), Reply::None, "{word:06x}");
            assert_eq!(self.send(word), Reply::None, "{word:06x}");
        }

        pub fn keys(&mut self, pressed: u8, milliseconds: u32) -> Vec<u32> {
            for _ in 0..milliseconds * MILLISECOND / SCAN {
                self.now = self.now.wrapping_add(SCAN);
                self.core.inputs(self.now, pressed);
                self.drain();
            }
            core::mem::take(&mut self.sent).into_iter().map(|transmit| transmit.data).collect()
        }

        fn drain(&mut self) {
            while let Some(transmit) = self.core.next(self.now) {
                let outcome = (self.line)(&transmit, self.sent.len());
                self.sent.push(transmit);
                self.core.transmitted(self.now, outcome);
            }
        }

        pub fn counted(&self, counter: Counter) -> u32 {
            self.core.counted(counter, &self.counts)
        }

        pub fn click(&mut self, key: u8) -> Vec<u32> {
            let mut sent = self.keys(0, 40);
            sent.extend(self.keys(1 << key, 200));
            sent.extend(self.keys(0, 100));
            sent
        }
    }

    fn map_short_press_to_off(bus: &mut Bus) {
        let mut writer = SettingsWriter::new(PortMode::FourKeys);
        let lamp = Target::Short(5);
        let off = NewAction {
            instance: 0, source: Source::Key(Gesture::Short), repeats: false, condition: Condition::Always,
            lit: &[Step::Off(lamp)], dark: &[],
        };
        writer.action(&off).expect("room");
        assert!(bus.core.offer_settings(writer.finish().expect("valid").bytes(), bus.now));
    }

    #[test]
    fn an_indicator_does_not_blink_while_the_push_waits_for_the_deadtime_of_the_knob() {
        let mut bus = Bus::new();
        let settings = SettingsWriter::new(PortMode::EncoderWithPushAndKey).indicators(true).finish().expect("valid");
        assert!(bus.core.offer_settings(settings.bytes(), bus.now));
        bus.send(0xC1_3003);
        bus.twice(0xFF_0168);
        bus.keys(0, 40);
        bus.core.supply(7_000);
        bus.core.show(1, true, bus.now);
        let shown = bus.core.lights(bus.now);
        assert_ne!(shown, [0; KEYS]);
        bus.keys(0b100, 200);
        for contacts in [0b101, 0b111, 0b110, 0b100].repeat(2) {
            bus.keys(contacts, 4);
        }
        assert_eq!(bus.keys(0, 40), []);
        assert_eq!(bus.core.outbox.head(), Some(Work::Position));
        assert_eq!(bus.core.lights(bus.now), shown);
        bus.core.outbox.push(Work::PowerNotification, bus.now);
        bus.core.outbox.finish();
        assert_eq!(bus.core.lights(bus.now), [0; KEYS], "a frame that may leave darkens them");
    }

    #[test]
    fn a_short_press_is_reported_under_the_scheme_set_over_the_bus() {
        let mut bus = Bus::new();
        assert_eq!(bus.click(3), [0x82_8C02]);
        bus.send(0xC1_3007);
        bus.twice(0xFF_FE14);
        bus.send(0xC1_3002);
        bus.twice(0x0F_0367);
        assert_eq!(bus.click(3), [0x0E_8C02]);
    }

    #[test]
    fn an_event_can_be_named_by_the_instance_group() {
        let mut bus = Bus::new();
        bus.send(0xC1_3003);
        bus.twice(0xFF_0064);
        bus.send(0xC1_3004);
        bus.twice(0xFF_8367);
        assert_eq!(bus.click(0), [0xC6_0402]);
    }

    #[test]
    fn an_event_filter_set_over_the_bus_applies_to_the_addressed_instance_alone() {
        let mut bus = Bus::new();
        bus.send(0xC1_3007);
        bus.twice(0xFF_0068);
        assert_eq!(bus.click(0), [0x82_8001, 0x82_8002], "pressed and short press");
        bus.keys(0, 40);
        assert_eq!(bus.keys(0b01, 700), [0x82_8001], "the long press is filtered out");
        bus.keys(0, 100);
        assert_eq!(bus.keys(0b10, 700)[0], 0x82_8409, "the other instance keeps its filter");
    }

    #[test]
    fn a_disabled_instance_sends_nothing_until_it_is_enabled() {
        let mut bus = Bus::new();
        bus.twice(0xFF_0363);
        assert_eq!(bus.send(0xFF_0386), Reply::None);
        assert_eq!(bus.click(3), []);
        bus.twice(0xFF_0362);
        assert_eq!(bus.send(0xFF_0386), Reply::Byte(0xFF));
        assert_eq!(bus.click(3), [0x82_8C02]);
    }

    #[test]
    fn an_event_that_still_waits_is_dropped_with_its_instance() {
        let mut bus = Bus::new();
        bus.keys(0, 40);
        bus.keys(0b1000, 200);
        for _ in 0..20 {
            bus.now = bus.now.wrapping_add(SCAN);
            bus.core.inputs(bus.now, 0);
        }
        bus.twice(0xFF_0363);
        assert!(bus.core.next(bus.now).is_none());
    }

    #[test]
    fn queries_leave_the_identification_running_and_a_command_ends_it() {
        let mut bus = Bus::new();
        bus.twice(0xFF_FE00);
        bus.send(0xFF_FE35);
        assert!(bus.core.device.is_identifying());
        bus.send(0xFF_FE1E);
        assert!(!bus.core.device.is_identifying());
    }

    #[test]
    fn the_settings_bank_is_reset_only_while_it_is_unlocked() {
        let mut bus = Bus::new();
        map_short_press_to_off(&mut bus);
        bus.send(0xC1_3002);
        bus.twice(0xFF_FE11);
        assert_ne!(bus.core.device.settings, Settings::DEFAULT);
        bus.send(0xC1_3102);
        bus.twice(0xFF_FE15);
        bus.send(0xC1_2155);
        bus.send(0xC1_3002);
        bus.twice(0xFF_FE11);
        assert_eq!(bus.core.device.settings, Settings::DEFAULT);
    }

    #[test]
    fn a_settings_bank_nobody_writes_to_for_a_minute_closes_and_drops_what_was_staged() {
        const HALF_A_MINUTE: Micros = 30_000_000;
        let mut bus = Bus::new();
        let mut written = |gap, location: u32, value: u32| {
            bus.send_after(gap, 0xC1_3102);
            bus.send(0xC1_3000 | location);
            bus.twice(0xFF_FE15);
            bus.send(0xC1_2000 | value)
        };
        assert_eq!(written(0, 0x02, 0x55), Reply::Byte(0x55));
        assert_eq!(written(HALF_A_MINUTE, 0x10, 1), Reply::Byte(1));
        assert_eq!(written(HALF_A_MINUTE, 0x13, 1), Reply::Byte(1), "each write starts the minute anew");
        assert_eq!(written(2 * HALF_A_MINUTE, 0x10, 1), Reply::None);
        let header = [0x01, 0x02, 0x10].map(|location| {
            bus.send(0xC1_3000 | location);
            bus.send(0xFF_FE3C)
        });
        assert_eq!(header, [Reply::Byte(0), Reply::Byte(0xFF), Reply::Byte(0)]);
    }

    #[test]
    fn another_port_mode_returns_the_indicators_to_factory_values() {
        let mut bus = Bus::new();
        let factory = bus.core.device.variables.feedback;
        bus.core.device.variables.feedback[0].active_brightness = 9;
        let mut bytes: [u8; SETTINGS_BYTES] = *Settings::DEFAULT.bytes();
        bytes[0] = 1;
        assert!(bus.core.offer_settings(&bytes, bus.now));
        assert_eq!(bus.core.device.variables.feedback, factory);
    }

    #[test]
    fn quiescent_mode_silences_events_until_it_is_stopped() {
        let mut bus = Bus::new();
        bus.twice(0xFF_FE1D);
        assert_eq!(bus.send(0xFF_FE40), Reply::Byte(0xFF));
        assert_eq!(bus.click(3), []);
        bus.twice(0xFF_FE1E);
        assert_eq!(bus.send(0xFF_FE40), Reply::None);
        assert_eq!(bus.click(3), [0x82_8C02]);
    }

    #[test]
    fn a_disabled_application_controller_drives_no_lamps_but_keeps_reporting() {
        let mut bus = Bus::new();
        map_short_press_to_off(&mut bus);
        assert_eq!(bus.click(0), [0x0B00]);
        bus.twice(0xFF_FE17);
        assert_eq!(bus.send(0xFF_FE3D), Reply::None);
        assert_eq!(bus.click(0), [0x82_8002]);
        bus.twice(0xFF_FE16);
        assert_eq!(bus.send(0xFF_FE3D), Reply::Byte(0xFF));
        assert_eq!(bus.click(0), [0x0B00]);
    }

    #[test]
    fn an_answered_update_query_breaks_a_configuration_pair() {
        let mut bus = Bus::new();
        bus.send(SAVE);
        assert_eq!(bus.update_frame(QUERY_UPDATE_FEATURES), Reply::Byte(1));
        bus.send(SAVE);
        assert!(!bus.core.unsaved().now);
        bus.send(SAVE);
        assert!(bus.core.unsaved().now);
    }

    #[test]
    fn a_lone_enable_restart_cannot_survive_a_full_clock_cycle() {
        let mut bus = Bus::new();
        bus.update_frame(ENABLE_RESTART);
        for _ in 0..=Micros::MAX / SECOND {
            bus.now = bus.now.wrapping_add(SECOND);
            bus.core.tick(bus.now);
        }
        bus.update_frame(ENABLE_RESTART);
        assert_eq!(bus.update_frame(QUERY_RESTART), Reply::None);
        bus.update_frame(ENABLE_RESTART);
        bus.update_frame(ENABLE_RESTART);
        assert_eq!(bus.update_frame(QUERY_RESTART), Reply::Byte(0xFF));
    }

    #[test]
    fn save_persistent_variables_needs_two_frames() {
        let mut bus = Bus::new();
        assert_eq!(bus.send(0x0F_FE21), Reply::None);
        bus.twice(0xC1_3007);
        bus.twice(0xFF_FE14);
        bus.send(0x0F_FE21);
        assert!(!bus.core.unsaved().now, "one frame saves nothing");
        bus.send(0x0F_FE21);
        assert!(bus.core.unsaved().now);
    }
}

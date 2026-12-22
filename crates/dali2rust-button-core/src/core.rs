use crate::banks::Identity;
use crate::button::{Gesture, Key, KeyEvent};
use crate::device::{Device, Effects, Inputs};
use crate::encoder::Encoder;
use crate::event::{event_frame, power_notification_frame};
use crate::fallback::{lamp_command, lamp_is_on, level_query, LampMemory, Supervision};
use crate::frame::{Received, Reply, FORWARD_16, FORWARD_24};
use crate::governor::Governor;
use crate::outbox::{Outbox, Outcome, Transmit, Work, KEY_COMMAND_PRIORITY, TRANSACTION_PRIORITY};
use crate::settings::{Action, Settings, Verb, KEYS, SETTINGS_BYTES, SETTINGS_WORDS};
use crate::time::{Micros, Timer, MILLISECOND};
use crate::update::Update;
use crate::variables::{instance_count, instance_kind, key_of, InstanceKind, Variables, VARIABLE_WORDS};

const NOTIFY_MIN: Micros = 1_300 * MILLISECOND;
const NOTIFY_SPAN: Micros = 3_600 * MILLISECOND;
const IDENTIFY_HALF_PERIOD: Micros = 500 * MILLISECOND;
const NOTIFY_PRIORITY: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InFlight {
    Nothing,
    Queued,
    Position,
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
    supervision: Supervision,
    memory: LampMemory,
    dim_up: [bool; KEYS],
    notify: Timer,
    governor: Governor,
    unsaved: Unsaved,
    pub update: Update,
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
            supervision: Supervision::starting(now, &device.settings),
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
            memory: LampMemory::EMPTY,
            dim_up: [false; KEYS],
            governor: Governor::DARK,
            unsaved: Unsaved::default(),
            update: Update::IDLE,
        }
    }

    // IEC 62386-101 §4.11.5
    pub fn power_cycle(&mut self, now: Micros, entropy: u32) {
        let kept = &self.device;
        let device = Device::new(kept.identity, kept.settings, kept.bank.generation, kept.variables);
        let unsaved = self.unsaved;
        *self = Self::started(device, now, entropy);
        self.unsaved = unsaved;
    }

    // IEC 62386-301 §9.4.7
    pub fn bus_down(&mut self) {
        self.reception_interrupted();
        self.outbox.clear();
        self.in_flight = InFlight::Nothing;
        self.encoder.cancel();
        for key in &mut self.keys {
            key.cancel();
        }
    }

    pub fn reception_interrupted(&mut self) {
        self.device.interrupt();
        self.update.interrupt();
    }

    pub fn receive(&mut self, frame: &Received, entropy: u32) -> Reply {
        let transfer = self.update.receive(frame, self.device.variables.address, &self.device.identity);
        if transfer != Reply::None {
            return transfer;
        }
        let inputs = self.inputs_state();
        let reply = self.device.receive(frame, &inputs, entropy);
        if self.is_supervision(frame) {
            self.supervision.query_heard(frame.end, &self.device.settings);
        }
        self.apply_effects(frame.end);
        reply
    }

    fn is_supervision(&self, frame: &Received) -> bool {
        let [_, address, instance, opcode] = frame.data.to_be_bytes();
        let query = if instance == 0xFE { (0x30..=0x4F).contains(&opcode) } else { opcode >= 0x80 };
        let own = self.device.variables.address;
        frame.bits == FORWARD_24 && own < 64 && address == own << 1 | 1 && query
    }

    fn inputs_state(&self) -> Inputs {
        let mode = self.device.mode();
        let mut inputs = Inputs { position: self.encoder.position(), ..Inputs::default() };
        for index in 0..instance_count(mode) {
            let key = &self.keys[key_of(mode, index)];
            let is_button = instance_kind(mode, index) == InstanceKind::Button;
            inputs.pressed[index] = is_button && key.is_pressed();
            inputs.stuck[index] = is_button && key.is_stuck();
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
        self.device.expire(now);
        self.supervision.expire(now);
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
            let config = self.device.variables.instances[index];
            let acts_on_double = self.device.settings.action(index, Gesture::Double).is_some();
            let double = Gesture::Double.passes(config.filter) || (acts_on_double && self.drives_lamps(index));
            if let Some(event) = self.keys[key].sample(now, pressed >> key & 1 != 0, &config, double) {
                self.key_event(index, event, now);
            }
        }
    }

    fn key_event(&mut self, index: usize, event: KeyEvent, now: Micros) {
        if event.gesture == Some(Gesture::LongStart) {
            self.dim_up[index] = !self.dim_up[index];
        }
        for gesture in [event.edge, event.gesture].into_iter().flatten() {
            let action = self.device.settings.action(index, gesture);
            self.act(index, action, now);
        }
        let instance = self.device.variables.instances[index];
        for gesture in event.messages(instance.filter).into_iter().flatten().filter(|_| instance.active) {
            self.outbox.push(Work::Event { instance: index as u8, gesture }, now);
        }
    }

    fn turned(&mut self, now: Micros, contacts: u8) {
        let settings = &self.device.settings;
        let detent = self.encoder.sample(contacts, settings.transitions_per_detent(), settings.encoder_reversed());
        if detent != 0 {
            let action = settings.turn_action(0, detent > 0);
            self.act(0, action, now);
        }
    }

    fn act(&mut self, index: usize, action: Option<Action>, now: Micros) {
        let Some(action) = action.filter(|_| self.drives_lamps(index)) else {
            return;
        };
        let check = self.device.settings.checks_level(index) && matches!(action.verb, Verb::Toggle { .. });
        let dim_up = self.dim_up[index];
        self.outbox.push(Work::Lamp { instance: index as u8, action, check, dim_up }, now);
    }

    // IEC 62386-103 §9.9.1
    fn drives_lamps(&self, index: usize) -> bool {
        self.device.variables.application_active
            && self.device.variables.instances[index].active
            && self.supervision.is_lost()
    }

    pub fn next(&mut self, now: Micros) -> Option<Transmit> {
        if self.device.is_quiescent() {
            self.outbox.clear();
            self.in_flight = InFlight::Nothing;
            return None;
        }
        while let Some(work) = self.outbox.head() {
            if let Some(transmit) = self.frame_of(&work) {
                self.in_flight = InFlight::Queued;
                return Some(transmit);
            }
            self.outbox.finish();
        }
        self.next_position(now)
    }

    fn next_position(&mut self, now: Micros) -> Option<Transmit> {
        self.in_flight = InFlight::Nothing;
        let config = self.device.variables.instances[0];
        let enabled = self.device.mode().has_encoder() && config.active && config.filter & 1 != 0;
        if !enabled {
            self.encoder.pause();
        }
        if !enabled || !self.encoder.report_due(now, &config) {
            return None;
        }
        self.in_flight = InFlight::Position;
        let data = event_frame(&self.device.variables, InstanceKind::Encoder, 0, self.encoder.position());
        Some(Transmit { data, bits: FORWARD_24, priority: config.priority, expects_answer: false })
    }

    fn frame_of(&self, work: &Work) -> Option<Transmit> {
        let variables = &self.device.variables;
        let first = |priority: u8| if self.outbox.step == 0 { priority } else { TRANSACTION_PRIORITY };
        let event = |data: u32, priority: u8| Transmit { data, bits: FORWARD_24, priority, expects_answer: false };
        match *work {
            Work::Event { instance, gesture } => {
                let index = usize::from(instance);
                let config = &variables.instances[index];
                let kind = self.device.kind(index);
                (config.active && gesture.passes(config.filter))
                    .then(|| event(event_frame(variables, kind, index, gesture.event_code()), config.priority))
            }
            Work::PowerNotification => Some(event(power_notification_frame(variables), NOTIFY_PRIORITY)),
            Work::Test(test) => Some(Transmit {
                data: test.data,
                bits: test.bits,
                priority: if test.transaction { first(test.priority) } else { test.priority },
                expects_answer: false,
            }),
            Work::Lamp { instance, .. } if !self.drives_lamps(usize::from(instance)) => None,
            Work::Lamp { action, check, dim_up, .. } => {
                let querying = check && self.outbox.step == 0;
                let command = lamp_command(action, self.believes_on(&action, check), dim_up).frame;
                let frame = if querying { level_query(action.target) } else { command };
                Some(Transmit {
                    data: u32::from(frame),
                    bits: FORWARD_16,
                    priority: first(KEY_COMMAND_PRIORITY),
                    expects_answer: querying,
                })
            }
        }
    }

    fn believes_on(&self, action: &Action, check: bool) -> bool {
        if check { self.outbox.lamp_on } else { self.memory.is_on(action.target) }
    }

    pub fn transmitted(&mut self, now: Micros, outcome: Outcome) {
        match (core::mem::replace(&mut self.in_flight, InFlight::Nothing), outcome) {
            (InFlight::Nothing, _) | (InFlight::Position, Outcome::Lost) => {}
            (InFlight::Position, Outcome::Sent(_)) => {
                let config = self.device.variables.instances[0];
                self.encoder.reported(now, &config);
            }
            (InFlight::Queued, Outcome::Lost) => self.outbox.retry(now),
            (InFlight::Queued, Outcome::Sent(answer)) => self.sent(now, answer),
        }
    }

    fn sent(&mut self, now: Micros, answer: Reply) {
        match self.outbox.head() {
            Some(Work::Lamp { action, check: true, .. }) if self.outbox.step == 0 => {
                let remembered = self.memory.is_on(action.target);
                self.outbox.lamp_on = lamp_is_on(action.target, answer, remembered);
                self.outbox.advance();
            }
            Some(Work::Lamp { instance, action, check, dim_up }) => {
                let command = lamp_command(action, self.believes_on(&action, check), dim_up);
                if let Some(on) = command.leaves_on {
                    self.memory.remember(action.target, on);
                    self.show(usize::from(instance), on, now);
                }
                self.outbox.finish();
            }
            Some(Work::Test(test)) if self.outbox.step + 1 < test.count => self.outbox.advance(),
            _ => self.outbox.finish(),
        }
    }

    fn show(&mut self, index: usize, on: bool, now: Micros) {
        if self.device.has_feedback(index) {
            self.device.feedback[index].set(on, now);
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
            let config = self.device.variables.feedback[index];
            let shown = self.device.feedback[index].brightness(now, &config);
            let blink = if (now / IDENTIFY_HALF_PERIOD) & 1 == 0 { u8::MAX } else { 0 };
            wanted[key_of(mode, index)] = if self.device.is_identifying() { blink } else { shown };
        }
        self.governor.grant(wanted, !self.outbox.is_empty())
    }

    pub fn offer_settings(&mut self, bytes: &[u8; SETTINGS_BYTES], now: Micros) -> bool {
        let Some(settings) = Settings::parse(bytes) else {
            return false;
        };
        if settings.bytes() != self.device.settings.bytes() {
            self.device.bank.applied(&settings);
            self.device.commit(settings);
            self.apply_effects(now);
        }
        true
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
    pub const fn dropped(&self) -> u16 {
        self.outbox.dropped
    }

    #[must_use]
    pub fn has_encoder(&self) -> bool {
        self.device.mode().has_encoder()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::settings::SETTINGS_BYTES;

    const FRAME_GAP: Micros = 17_000;
    const FRAME_TIME: Micros = 21_000;
    const SCAN: Micros = 4 * MILLISECOND;
    const RANDOM: u32 = 0x12_3456;
    const ACTIONS_AT: usize = 8;
    const ACTION_BYTES: usize = 3;
    const VERB_OFF: u8 = 1;
    const IDENTITY: Identity =
        Identity { gtin: [1, 2, 3, 4, 5, 6], firmware: [1, 0], serial: [1; 8], hardware: [1, 0] };

    pub(crate) struct Bus {
        pub core: Core,
        pub now: Micros,
        entropy: u32,
    }

    impl Bus {
        pub fn new() -> Self {
            Self::starting_at(0)
        }

        pub fn starting_at(now: Micros) -> Self {
            Self { core: Core::new(IDENTITY, &Stored::default(), now, 0), now, entropy: RANDOM }
        }

        pub fn with_entropy(entropy: u32) -> Self {
            Self { entropy, ..Self::new() }
        }

        pub fn send_ending_at(&mut self, word: u32, end: Micros) -> Reply {
            self.now = end;
            let start = end.wrapping_sub(FRAME_TIME);
            self.core.receive(&Received { data: word, bits: FORWARD_24, start, end }, self.entropy)
        }

        pub fn send_after(&mut self, gap: Micros, word: u32) -> Reply {
            self.send_ending_at(word, self.now.wrapping_add(gap).wrapping_add(FRAME_TIME))
        }

        pub fn send(&mut self, word: u32) -> Reply {
            self.send_after(FRAME_GAP, word)
        }

        pub fn twice(&mut self, word: u32) {
            assert_eq!(self.send(word), Reply::None, "{word:06x}");
            assert_eq!(self.send(word), Reply::None, "{word:06x}");
        }

        pub fn keys(&mut self, pressed: u8, milliseconds: u32) -> Vec<u32> {
            let mut sent = Vec::new();
            for _ in 0..milliseconds * MILLISECOND / SCAN {
                self.now = self.now.wrapping_add(SCAN);
                self.core.inputs(self.now, pressed);
                self.drain(&mut sent);
            }
            sent
        }

        fn drain(&mut self, sent: &mut Vec<u32>) {
            while let Some(transmit) = self.core.next(self.now) {
                sent.push(transmit.data);
                self.core.transmitted(self.now, Outcome::Sent(Reply::None));
            }
        }

        pub fn click(&mut self, key: u8) -> Vec<u32> {
            let mut sent = self.keys(0, 40);
            sent.extend(self.keys(1 << key, 200));
            sent.extend(self.keys(0, 100));
            sent
        }
    }

    fn map_short_press_to_off(bus: &mut Bus) {
        let mut bytes: [u8; SETTINGS_BYTES] = *Settings::DEFAULT.bytes();
        let at = ACTIONS_AT + Gesture::Short as usize * ACTION_BYTES;
        bytes[at] = 5;
        bytes[at + 1] = VERB_OFF;
        assert!(bus.core.offer_settings(&bytes, bus.now));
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
        bus.now = bus.now.wrapping_add(31_000 * MILLISECOND);
        assert_eq!(bus.click(0), [0x0B00, 0x82_8002]);
        bus.twice(0xFF_FE17);
        assert_eq!(bus.send(0xFF_FE3D), Reply::None);
        assert_eq!(bus.click(0), [0x82_8002]);
        bus.twice(0xFF_FE16);
        assert_eq!(bus.send(0xFF_FE3D), Reply::Byte(0xFF));
        assert_eq!(bus.click(0), [0x0B00, 0x82_8002]);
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

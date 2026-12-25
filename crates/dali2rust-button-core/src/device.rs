use crate::banks::{identity_byte, BankWrite, Identity, SettingsBank, SETTINGS_BANK, STATISTICS_BANK};
use crate::feedback::Feedback;
use crate::frame::{Received, Reply, SendTwice, FORWARD_16, FORWARD_24};
use crate::settings::{PortMode, Settings, KEYS};
use crate::statistics::{count, DeviceCounts, StatisticsBank};
use crate::time::{Micros, Timer, SECOND};
use crate::variables::{instance_count, Variables, ADDRESS_MAX, GROUP_MAX, MASK, RANDOM_MASK};

pub const MODE_TIMEOUT: Micros = 900 * SECOND;
const IDENTIFY_TIME: Micros = 10 * SECOND;
const BANK_OPEN_TIME: Micros = 60 * SECOND;

const SPECIAL: u8 = 0xC1;
const DIRECT_WRITE: u8 = 0xC5;
const LOAD_DTR1_DTR0: u8 = 0xC7;
const LOAD_DTR2_DTR1: u8 = 0xC9;
const BROADCAST: u8 = 0xFF;
const BROADCAST_UNADDRESSED: u8 = 0xFD;
const DEVICE_LEVEL: u8 = 0xFE;
const READ_MEMORY_LOCATION: u8 = 0x3C;
const INITIALISE: u8 = 0x01;
const IDENTIFY: u8 = 0x00;
const INITIALISE_UNADDRESSED: u8 = 0x7F;

const VERSION_2_0: u8 = 0x08;
pub const NO_FEATURE: u8 = 0xFE;
const HAS_CONTROLLER_AND_INSTANCES: u8 = 0b11;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Initialisation {
    Disabled,
    Enabled,
    Withdrawn,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Inputs {
    pub pressed: [bool; KEYS],
    pub stuck: [bool; KEYS],
    pub position: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestFrame {
    pub data: u32,
    pub bits: u8,
    pub priority: u8,
    pub count: u8,
    pub transaction: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Effects {
    pub variables_changed: bool,
    pub settings_changed: bool,
    pub save_requested: bool,
    pub recentre: bool,
    pub test_frame: Option<TestFrame>,
    pub statistics_read: Option<u8>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Command {
    pub instance: u8,
    pub opcode: u8,
    pub twice: bool,
    pub now: Micros,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Query,
    Command,
}

#[derive(Debug, Clone, Copy)]
pub struct Device {
    pub settings: Settings,
    pub variables: Variables,
    pub bank: SettingsBank,
    pub(crate) statistics: StatisticsBank,
    pub(crate) counts: DeviceCounts,
    pub feedback: [Feedback; KEYS],
    pub effects: Effects,
    pub(crate) identity: Identity,
    pub(crate) dtr: [u8; 3],
    pub(crate) latch: Option<(u8, u8)>,
    search: u32,
    initialisation: Initialisation,
    initialised_until: Timer,
    quiescent_until: Timer,
    identify_until: Timer,
    bank_open_until: Timer,
    twice: SendTwice,
    write_enabled: bool,
    power_cycle_seen: bool,
}

const fn is_device_query(opcode: u8) -> bool {
    opcode >= 0x30 && opcode & 0xF0 != 0x60
}

// IEC 62386-103 §9.14.3
const fn keeps_identification(address: u8, command: Command) -> bool {
    match address {
        SPECIAL => command.instance == INITIALISE,
        DIRECT_WRITE | LOAD_DTR1_DTR0 | LOAD_DTR2_DTR1 => false,
        _ => command.instance == DEVICE_LEVEL && command.opcode == IDENTIFY,
    }
}

impl Device {
    #[must_use]
    pub const fn new(identity: Identity, settings: Settings, generation: u16, variables: Variables) -> Self {
        Self {
            bank: SettingsBank::new(&settings, generation),
            statistics: StatisticsBank::NEW,
            counts: DeviceCounts { commands: 0, queries: 0 },
            settings,
            variables,
            feedback: [Feedback::OFF; KEYS],
            effects: Effects {
                variables_changed: false,
                settings_changed: false,
                save_requested: false,
                recentre: false,
                test_frame: None,
                statistics_read: None,
            },
            identity,
            dtr: [0; 3],
            latch: None,
            search: RANDOM_MASK,
            initialisation: Initialisation::Disabled,
            initialised_until: Timer::STOPPED,
            quiescent_until: Timer::STOPPED,
            identify_until: Timer::STOPPED,
            bank_open_until: Timer::STOPPED,
            twice: SendTwice::NEW,
            write_enabled: false,
            power_cycle_seen: true,
        }
    }

    #[must_use]
    pub fn mode(&self) -> PortMode {
        self.settings.port_mode()
    }

    #[must_use]
    pub const fn is_quiescent(&self) -> bool {
        self.quiescent_until.is_running()
    }

    #[must_use]
    pub const fn is_identifying(&self) -> bool {
        self.identify_until.is_running()
    }

    pub fn interrupt(&mut self) {
        self.twice.interrupt();
    }

    pub fn expire(&mut self, now: Micros) {
        self.twice.expire(now);
        self.quiescent_until.take_expired(now);
        self.identify_until.take_expired(now);
        if self.initialised_until.take_expired(now) {
            self.initialisation = Initialisation::Disabled;
        }
        if self.bank_open_until.take_expired(now) {
            self.bank.relock(&self.settings);
        }
    }

    pub fn receive(&mut self, frame: &Received, inputs: &Inputs, entropy: u32) -> Reply {
        self.expire(frame.end);
        let twice = self.twice.completes(frame);
        if frame.bits != FORWARD_24 {
            return Reply::None;
        }
        let [_, address, instance, opcode] = frame.data.to_be_bytes();
        let command = Command { instance, opcode, twice, now: frame.end };
        if let Some(request) = self.request(address, command) {
            self.heard(request, address, command);
        }
        match address {
            SPECIAL => self.special(command, entropy),
            DIRECT_WRITE => {
                self.dtr[0] = if self.accepts_memory_write() { instance } else { self.dtr[0] };
                self.write_memory(opcode, command.now)
            }
            LOAD_DTR1_DTR0 => self.load_dtr(1, instance, opcode),
            LOAD_DTR2_DTR1 => self.load_dtr(2, instance, opcode),
            _ if self.is_addressed(address) => self.addressed(command, inputs),
            _ => Reply::None,
        }
    }

    fn request(&self, address: u8, command: Command) -> Option<Request> {
        let asks = match address {
            SPECIAL => matches!(command.instance, 0x03 | 0x09 | 0x0A),
            DIRECT_WRITE | LOAD_DTR1_DTR0 | LOAD_DTR2_DTR1 => false,
            _ if !self.is_addressed(address) => return None,
            _ if command.instance == DEVICE_LEVEL => is_device_query(command.opcode),
            _ => Self::is_instance_query(command.opcode),
        };
        Some(if asks { Request::Query } else { Request::Command })
    }

    fn heard(&mut self, request: Request, address: u8, command: Command) {
        match request {
            Request::Query => count(&mut self.counts.queries),
            Request::Command => {
                count(&mut self.counts.commands);
                if !keeps_identification(address, command) {
                    self.identify_until.stop();
                }
            }
        }
        // IEC 62386-103 §9.10.4
        if request == Request::Command || (command.instance, command.opcode) != (DEVICE_LEVEL, READ_MEMORY_LOCATION) {
            self.statistics.unlatch();
        }
    }

    fn load_dtr(&mut self, upper: usize, high: u8, low: u8) -> Reply {
        self.dtr[upper] = high;
        self.dtr[upper - 1] = low;
        Reply::None
    }

    // IEC 62386-103 Table 1
    fn is_addressed(&self, address: u8) -> bool {
        if address & 1 == 0 {
            return false;
        }
        match address {
            BROADCAST => true,
            BROADCAST_UNADDRESSED => self.variables.address == MASK,
            0..=0x7F => address >> 1 == self.variables.address,
            0x80..=0xBF => self.variables.groups >> (address >> 1 & GROUP_MAX) & 1 != 0,
            _ => false,
        }
    }

    fn addressed(&mut self, command: Command, inputs: &Inputs) -> Reply {
        if command.instance != DEVICE_LEVEL {
            self.write_enabled = false;
            return self.instances(command, inputs);
        }
        if !matches!(command.opcode, 0x36..=0x38) {
            self.write_enabled = false;
        }
        if is_device_query(command.opcode) {
            return self.query(command.opcode, inputs);
        }
        if command.twice {
            self.configure(command);
        }
        Reply::None
    }

    // IEC 62386-103 Table 21
    fn configure(&mut self, command: Command) {
        let before = self.variables;
        match command.opcode {
            0x00 => self.identify_until = Timer::until(command.now.wrapping_add(IDENTIFY_TIME)),
            0x01 => self.power_cycle_seen = false,
            0x10 => self.reset(),
            0x11 => self.reset_bank(),
            0x15 => self.write_enabled = true,
            0x16 => self.variables.application_active = true,
            0x17 => self.variables.application_active = false,
            0x1D => self.quiescent_until = Timer::until(command.now.wrapping_add(MODE_TIMEOUT)),
            0x1E => self.quiescent_until.stop(),
            0x1F => self.variables.power_notification = true,
            0x20 => self.variables.power_notification = false,
            0x21 => self.effects.save_requested = true,
            other => self.configure_membership(other),
        }
        self.settle(&before);
    }

    fn configure_membership(&mut self, opcode: u8) {
        let mask = u32::from(self.dtr[1]) | u32::from(self.dtr[2]) << 8;
        match opcode {
            0x14 => self.set_address(self.dtr[0]),
            0x19 => self.variables.groups |= mask,
            0x1A => self.variables.groups |= mask << 16,
            0x1B => self.variables.groups &= !mask,
            0x1C => self.variables.groups &= !(mask << 16),
            _ => {}
        }
    }

    pub(crate) fn settle(&mut self, before: &Variables) {
        if self.variables != *before {
            self.variables.settle_schemes();
            self.effects.variables_changed = true;
        }
    }

    // IEC 62386-103 §9.11.1, §12.7.1
    fn reset(&mut self) {
        self.variables.reset(self.settings.port_mode());
        self.search = RANDOM_MASK;
        self.quiescent_until.stop();
        self.write_enabled = false;
        self.power_cycle_seen = false;
        self.feedback = [Feedback::OFF; KEYS];
    }

    fn reset_bank(&mut self) {
        let selected = matches!(self.dtr[0], 0 | SETTINGS_BANK);
        if selected && self.bank.is_unlocked() {
            self.commit(Settings::DEFAULT);
            self.bank.applied(&Settings::DEFAULT);
            self.bank.relock(&Settings::DEFAULT);
        }
        if matches!(self.dtr[0], 0 | STATISTICS_BANK) {
            self.statistics.reset();
        }
    }

    pub fn commit(&mut self, settings: Settings) {
        let before = self.variables;
        let old_mode = self.settings.port_mode();
        let new_mode = settings.port_mode();
        self.settings = settings;
        if old_mode != new_mode {
            let fresh = Variables::factory(new_mode);
            self.variables.instances = fresh.instances;
            self.variables.feedback = fresh.feedback;
            self.feedback = [Feedback::OFF; KEYS];
        }
        self.settle(&before);
        self.effects.settings_changed = true;
    }

    fn set_address(&mut self, address: u8) {
        if address <= ADDRESS_MAX || address == MASK {
            self.variables.address = address;
        }
    }

    // IEC 62386-103 Table 22
    fn special(&mut self, command: Command, entropy: u32) -> Reply {
        let Command { instance: opcode, opcode: value, .. } = command;
        match opcode {
            0x20 => return self.write_memory(value, command.now),
            0x21 => {
                self.write_memory(value, command.now);
                return Reply::None;
            }
            0x30..=0x32 => {
                self.dtr[usize::from(opcode - 0x30)] = value;
                return Reply::None;
            }
            _ => self.write_enabled = false,
        }
        if opcode == 0x33 {
            self.effects.test_frame = self.test_frame(value);
            return Reply::None;
        }
        self.initialise(command, entropy)
    }

    fn initialise(&mut self, command: Command, entropy: u32) -> Reply {
        let Command { instance: opcode, opcode: value, twice, now } = command;
        if opcode == 0x00 && value == 0 {
            self.initialisation = Initialisation::Disabled;
            self.initialised_until.stop();
        }
        if opcode == 0x01 && twice && self.matches_initialise(value) {
            if self.initialisation == Initialisation::Disabled {
                self.initialisation = Initialisation::Enabled;
            }
            self.initialised_until = Timer::until(now.wrapping_add(MODE_TIMEOUT));
        }
        if self.initialisation == Initialisation::Disabled {
            return Reply::None;
        }
        match opcode {
            0x02 if value == 0 && twice => self.randomise(entropy),
            0x05..=0x07 => {
                let shift = u32::from(0x07 - opcode) * 8;
                self.search = self.search & !(0xFF << shift) | u32::from(value) << shift;
            }
            _ => return self.search_command(opcode, value),
        }
        Reply::None
    }

    fn search_command(&mut self, opcode: u8, value: u8) -> Reply {
        let enabled = self.initialisation == Initialisation::Enabled;
        let selected = self.variables.random == self.search;
        match (opcode, value) {
            (0x03, 0) => return Reply::yes_if(enabled && self.variables.random <= self.search),
            (0x04, 0) if enabled && selected => self.initialisation = Initialisation::Withdrawn,
            (0x08, _) if selected => {
                let before = self.variables;
                self.set_address(value);
                self.settle(&before);
            }
            (0x09, _) => return Reply::yes_if(value != MASK && value == self.variables.address),
            (0x0A, 0) if selected => return Reply::Byte(self.variables.address),
            _ => {}
        }
        Reply::None
    }

    fn matches_initialise(&self, value: u8) -> bool {
        match value {
            MASK => true,
            INITIALISE_UNADDRESSED => self.variables.address == MASK,
            _ => value <= ADDRESS_MAX && value == self.variables.address,
        }
    }

    // IEC 62386-103 §11.10.4
    fn randomise(&mut self, entropy: u32) {
        let random = entropy & RANDOM_MASK;
        let before = self.variables;
        self.variables.random = if random == RANDOM_MASK { random - 1 } else { random };
        self.settle(&before);
    }

    // IEC 62386-103 §11.10.21
    fn test_frame(&self, control: u8) -> Option<TestFrame> {
        let priority = control & 0b111;
        let gear = control & 0x20 != 0;
        let [dtr0, dtr1, dtr2] = self.dtr;
        (control & 0x80 == 0 && (1..=5).contains(&priority)).then(|| TestFrame {
            data: if gear { u32::from_be_bytes([0, 0, dtr0, dtr1]) } else { u32::from_be_bytes([0, dtr0, dtr1, dtr2]) },
            bits: if gear { FORWARD_16 } else { FORWARD_24 },
            priority,
            count: (control >> 3 & 0b11) + 1,
            transaction: control & 0x40 != 0,
        })
    }

    fn accepts_memory_write(&self) -> bool {
        self.write_enabled && matches!(self.dtr[1], 0 | SETTINGS_BANK | STATISTICS_BANK)
    }

    // IEC 62386-103 §9.10.5
    fn write_memory(&mut self, value: u8, now: Micros) -> Reply {
        if !self.accepts_memory_write() {
            return Reply::None;
        }
        let location = self.next_location();
        if self.dtr[1] == STATISTICS_BANK {
            return if self.statistics.write(location, value) { Reply::Byte(value) } else { Reply::None };
        }
        if self.dtr[1] != SETTINGS_BANK {
            return Reply::None;
        }
        self.bank_open_until = Timer::until(now.wrapping_add(BANK_OPEN_TIME));
        match self.bank.write(&self.settings, location, value) {
            BankWrite::Refused => return Reply::None,
            BankWrite::Stored => {}
            BankWrite::Recentre => self.effects.recentre = true,
            BankWrite::Commit => self.bank.commit().into_iter().for_each(|settings| self.commit(settings)),
        }
        Reply::Byte(value)
    }

    fn read_memory(&mut self) -> Reply {
        let bank = self.dtr[1];
        if !matches!(bank, 0 | SETTINGS_BANK | STATISTICS_BANK) {
            return Reply::None;
        }
        let location = self.next_location();
        if bank == STATISTICS_BANK {
            self.effects.statistics_read = Some(location);
            return Reply::None;
        }
        let byte = if bank == SETTINGS_BANK {
            self.bank.read(&self.settings, location)
        } else {
            identity_byte(&self.identity, location)
        };
        byte.map_or(Reply::None, Reply::Byte)
    }

    fn next_location(&mut self) -> u8 {
        let location = self.dtr[0];
        self.dtr[0] = location.saturating_add(1);
        location
    }

    fn query(&mut self, opcode: u8, inputs: &Inputs) -> Reply {
        match opcode {
            0x30 => Reply::Byte(self.status(inputs)),
            0x32 => Reply::yes_if(self.input_error(inputs)),
            0x33 => Reply::yes_if(self.variables.address == MASK),
            0x34 => Reply::Byte(VERSION_2_0),
            0x35 => Reply::Byte(instance_count(self.mode()) as u8),
            0x36..=0x38 => Reply::Byte(self.dtr[usize::from(opcode - 0x36)]),
            0x39..=0x3B => Reply::Byte(self.variables.random.to_be_bytes()[usize::from(opcode - 0x38)]),
            READ_MEMORY_LOCATION => self.read_memory(),
            0x3D => Reply::yes_if(self.variables.application_active),
            0x3E => Reply::Byte(0),
            0x40 => Reply::yes_if(self.is_quiescent()),
            0x41..=0x44 => Reply::Byte(self.variables.groups.to_le_bytes()[usize::from(opcode - 0x41)]),
            0x45 => Reply::yes_if(self.variables.power_notification),
            0x46 => Reply::Byte(HAS_CONTROLLER_AND_INSTANCES),
            0x47 => self.extended_version(),
            0x48 => Reply::yes_if(self.variables.is_reset(self.mode())),
            0x8E => Reply::Byte(NO_FEATURE),
            _ => Reply::None,
        }
    }

    fn extended_version(&self) -> Reply {
        let implemented = match self.dtr[0] {
            1 => true,
            2 => self.mode().has_encoder(),
            crate::feedback::FEATURE_FEEDBACK => self.settings.indicators_fitted(),
            _ => false,
        };
        if implemented { Reply::Byte(VERSION_2_0) } else { Reply::None }
    }

    fn input_error(&self, inputs: &Inputs) -> bool {
        (0..instance_count(self.mode())).any(|index| self.instance_error(index, inputs))
    }

    // IEC 62386-103 Table 15
    fn status(&self, inputs: &Inputs) -> u8 {
        u8::from(self.input_error(inputs))
            | u8::from(self.is_quiescent()) << 1
            | u8::from(self.variables.address == MASK) << 2
            | u8::from(self.variables.application_active) << 3
            | u8::from(self.power_cycle_seen) << 5
            | u8::from(self.variables.is_reset(self.mode())) << 6
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::Bus;

    const YES: Reply = Reply::Byte(crate::frame::YES);
    const INITIALISE_ALL: u32 = 0xC1_01FF;
    const COMPARE: u32 = 0xC1_0300;
    const QUERY_SHORT: u32 = 0xC1_0A00;

    fn search(bus: &mut Bus, address: u32) {
        let [_, high, middle, low] = address.to_be_bytes();
        for (command, byte) in [(0xC1_0500, high), (0xC1_0600, middle), (0xC1_0700, low)] {
            assert_eq!(bus.send(command | u32::from(byte)), Reply::None);
        }
    }

    fn selected() -> Bus {
        let mut bus = Bus::new();
        bus.twice(INITIALISE_ALL);
        bus.twice(0xC1_0200);
        search(&mut bus, 0x12_3456);
        bus
    }

    #[test]
    fn a_device_without_a_short_address_answers_only_the_forms_that_reach_it() {
        let mut bus = Bus::new();
        assert_eq!(bus.send(0xFF_FE33), YES);
        assert_eq!(bus.send(0xFD_FE35), Reply::Byte(4));
        assert_eq!(bus.send(0x0F_FE35), Reply::None);
        bus.send(0xC1_3007);
        bus.twice(0xFF_FE14);
        assert_eq!(bus.send(0x0F_FE35), Reply::Byte(4));
        assert_eq!(bus.send(0xFD_FE35), Reply::None);
        assert_eq!(bus.send(0x0F_0080), Reply::Byte(1));
        assert_eq!(bus.send(0x0F_0480), Reply::None, "there is no fifth instance");
    }

    #[test]
    fn one_initialise_frame_opens_nothing() {
        let mut bus = Bus::new();
        assert_eq!(bus.send(0xC1_017F), Reply::None);
        assert_eq!(bus.send(COMPARE), Reply::None);
        assert_eq!(bus.send(0xC1_3000), Reply::None);
        bus.twice(0xC1_017F);
        assert_eq!(bus.send(COMPARE), YES);
    }

    #[test]
    fn compare_answers_while_the_search_address_reaches_the_random_address() {
        let mut bus = selected();
        assert_eq!(bus.send(COMPARE), YES);
        search(&mut bus, 0x12_3455);
        assert_eq!(bus.send(COMPARE), Reply::None);
        search(&mut bus, 0x12_3457);
        assert_eq!(bus.send(COMPARE), YES);
    }

    #[test]
    fn a_short_address_is_programmed_only_into_the_selected_device_and_only_in_range() {
        let mut bus = selected();
        search(&mut bus, 0x12_3457);
        bus.send(0xC1_0807);
        assert_eq!(bus.core.address(), MASK, "another device is selected");
        search(&mut bus, 0x12_3456);
        bus.send(0xC1_0840);
        assert_eq!(bus.core.address(), MASK, "64 is no short address");
        bus.send(0xC1_0807);
        assert_eq!(bus.send(QUERY_SHORT), Reply::Byte(7));
        assert_eq!(bus.send(0xC1_0907), YES);
        assert_eq!(bus.send(0xC1_0908), Reply::None);
    }

    #[test]
    fn a_withdrawn_device_leaves_compare_until_terminate_ends_the_state() {
        let mut bus = selected();
        bus.send(0xC1_0807);
        bus.send(0xC1_0400);
        assert_eq!(bus.send(COMPARE), Reply::None);
        assert_eq!(bus.send(QUERY_SHORT), Reply::Byte(7));
        bus.send(0xC1_0000);
        assert_eq!(bus.send(QUERY_SHORT), Reply::None);
    }

    #[test]
    fn the_initialisation_state_ends_fifteen_minutes_after_initialise() {
        let mut bus = Bus::new();
        bus.twice(INITIALISE_ALL);
        let end = bus.now.wrapping_add(900 * SECOND);
        assert_eq!(bus.send_ending_at(COMPARE, end.wrapping_sub(1)), YES);
        assert_eq!(bus.send_ending_at(COMPARE, end), Reply::None);
    }

    #[test]
    fn a_pair_is_completed_across_the_clock_wrap() {
        let mut bus = Bus::starting_at(u32::MAX - 39_000);
        bus.send(INITIALISE_ALL);
        assert!(bus.now > u32::MAX - 39_000, "the first frame ends before the wrap");
        bus.send(INITIALISE_ALL);
        assert!(bus.now < 100_000, "the second ends after it");
        assert_eq!(bus.send(COMPARE), YES);
    }

    #[test]
    fn a_late_repetition_across_the_clock_wrap_is_no_pair() {
        let mut bus = Bus::starting_at(u32::MAX - 39_000);
        bus.send(INITIALISE_ALL);
        bus.send_after(100_000, INITIALISE_ALL);
        assert_eq!(bus.send(COMPARE), Reply::None);
    }

    #[test]
    fn an_interrupted_reception_breaks_a_pair() {
        let mut bus = Bus::new();
        bus.send(INITIALISE_ALL);
        bus.core.reception_interrupted();
        bus.send(INITIALISE_ALL);
        assert_eq!(bus.send_after(100_000, COMPARE), Reply::None);
        bus.twice(INITIALISE_ALL);
        assert_eq!(bus.send(COMPARE), YES);
    }

    #[test]
    fn a_device_group_address_reaches_its_members_alone() {
        let mut bus = Bus::new();
        bus.send(0xC1_3104);
        bus.send(0xC1_3200);
        bus.twice(0xFF_FE19);
        assert_eq!(bus.send(0x85_FE35), Reply::Byte(4));
        assert_eq!(bus.send(0x87_FE35), Reply::None);
    }
}

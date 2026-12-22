use crate::button::{passes, Gesture};
use crate::device::{Command, Device, Inputs, NO_FEATURE};
use crate::encoder::RESOLUTION;
use crate::feedback::{configure, FEATURE_FEEDBACK};
use crate::frame::Reply;
use crate::settings::KEYS;
use crate::variables::{
    instance_count, instance_kind, Instance, InstanceKind, DOUBLE_MIN, ENCODER_FILTER, GROUP_MAX, MASK,
    PRIORITY_MAX, PRIORITY_MIN, SCHEME_MAX, SHORT_MIN,
};

const NUMBER_MASK: u8 = 0x1F;
const BY_NUMBER: u8 = 0x00;
const BY_GROUP: u8 = 0x80;
const BY_TYPE: u8 = 0xC0;
const ALL: u8 = 0xFF;
const FEATURE_BY_NUMBER: u8 = 0x20;
const FEATURE_BY_GROUP: u8 = 0xA0;
const FEATURE_BY_TYPE: u8 = 0x60;
const FEATURE_ALL: u8 = 0xFD;
const STUCK_ERROR: u8 = 1;

impl Device {
    #[must_use]
    pub fn kind(&self, index: usize) -> InstanceKind {
        instance_kind(self.mode(), index)
    }

    #[must_use]
    pub fn has_feedback(&self, index: usize) -> bool {
        self.settings.indicators_fitted() && self.kind(index) == InstanceKind::Button
    }

    #[must_use]
    pub fn instance_error(&self, index: usize, inputs: &Inputs) -> bool {
        let instance = self.variables.instances.get(index).filter(|_| inputs.stuck.get(index) == Some(&true));
        instance.is_some_and(|instance| passes(Gesture::Stuck, instance.filter))
    }

    // IEC 62386-103 Table 21
    pub(crate) const fn is_instance_query(opcode: u8) -> bool {
        matches!(opcode, 0x0A..=0x0F | 0x1D..=0x1E | 0x4A..=0x4F | 0x80..=0xFF)
    }

    pub(crate) fn instances(&mut self, command: Command, inputs: &Inputs) -> Reply {
        let mut selected = [false; KEYS];
        for (index, slot) in selected.iter_mut().enumerate().take(instance_count(self.mode())) {
            *slot = self.matches(index, command.instance);
        }
        if let Some(selected) = self.features(command.instance) {
            return self.feature_command(command, &selected);
        }
        let count = selected.iter().filter(|&&hit| hit).count();
        if command.opcode == 0x8D || (command.opcode == 0x8C && count > 1) {
            return if count == 1 { self.latched(&selected) } else { Reply::None };
        }
        let mut reply = Reply::None;
        for (index, _) in selected.iter().enumerate().filter(|(_, &hit)| hit) {
            if command.twice {
                self.configure_instance(index, command.opcode);
            }
            reply = reply.merged(self.query_instance(index, command.opcode, inputs));
        }
        reply
    }

    // IEC 62386-103 Table 2
    fn matches(&self, index: usize, address: u8) -> bool {
        let number = address & NUMBER_MASK;
        match address & !NUMBER_MASK {
            BY_NUMBER => usize::from(number) == index,
            BY_GROUP => {
                self.variables.instances.get(index).is_some_and(|instance| instance.groups.contains(&number))
            }
            BY_TYPE => number == self.kind(index).type_number(),
            _ => address == ALL,
        }
    }

    fn features(&self, address: u8) -> Option<[bool; KEYS]> {
        let number = address & NUMBER_MASK;
        let level = match address & !NUMBER_MASK {
            FEATURE_BY_NUMBER => BY_NUMBER | number,
            FEATURE_BY_GROUP => BY_GROUP | number,
            FEATURE_BY_TYPE => BY_TYPE | number,
            _ if address == FEATURE_ALL => ALL,
            _ => return None,
        };
        let mut selected = [false; KEYS];
        for (index, slot) in selected.iter_mut().enumerate().take(instance_count(self.mode())) {
            *slot = self.has_feedback(index) && self.matches(index, level);
        }
        Some(selected)
    }

    fn feature_command(&mut self, command: Command, selected: &[bool; KEYS]) -> Reply {
        let before = self.variables;
        let mut reply = Reply::None;
        let features = self.variables.feedback.iter_mut().zip(&self.variables.instances).zip(&mut self.feedback);
        for (((config, instance), feedback), _) in features.zip(selected).filter(|(_, &hit)| hit) {
            if command.twice {
                configure(config, command.opcode, self.dtr[0]);
            }
            feedback.command(command.opcode, instance.groups[0], command.now);
            reply = reply.merged(feedback.query(command.opcode, config));
        }
        self.settle(&before);
        reply
    }

    fn configure_instance(&mut self, index: usize, opcode: u8) {
        let before = self.variables;
        let kind = self.kind(index);
        let value = self.dtr[0];
        let Some(instance) = self.variables.instances.get_mut(index) else {
            return;
        };
        if let Some(timer) = timer_of(kind, opcode) {
            if Instance::accepts_timer(kind, timer, value) {
                instance.timers[timer] = value;
            }
        } else {
            set_common(instance, kind, opcode, value);
        }
        self.settle(&before);
    }

    fn query_instance(&mut self, index: usize, opcode: u8, inputs: &Inputs) -> Reply {
        let Some(&instance) = self.variables.instances.get(index) else {
            return Reply::None;
        };
        let error = self.instance_error(index, inputs);
        match opcode {
            0x80 => Reply::Byte(self.kind(index).type_number()),
            0x81 => Reply::Byte(if self.kind(index) == InstanceKind::Encoder { RESOLUTION } else { 1 }),
            0x82 if error => Reply::Byte(STUCK_ERROR),
            0x83 => Reply::Byte(u8::from(error) | u8::from(instance.active) << 1),
            0x84 => Reply::Byte(instance.priority),
            0x86 => Reply::yes_if(instance.active),
            0x88..=0x8A => Reply::Byte(instance.groups[usize::from(opcode - 0x88)]),
            0x8B => Reply::Byte(instance.scheme),
            0x8C => self.input_value(index, inputs),
            0x8E => Reply::Byte(if self.has_feedback(index) { FEATURE_FEEDBACK } else { NO_FEATURE }),
            0x90 => Reply::Byte(instance.filter),
            _ => timer_query(self.kind(index), &instance, opcode),
        }
    }

    // IEC 62386-103 §9.8.2
    fn input_value(&mut self, index: usize, inputs: &Inputs) -> Reply {
        if self.kind(index) == InstanceKind::Button {
            self.latch = None;
            return Reply::Byte(if inputs.pressed.get(index) == Some(&true) { 0xFF } else { 0 });
        }
        let spare = u16::BITS - u32::from(RESOLUTION);
        let aligned = inputs.position << spare | inputs.position >> (u32::from(RESOLUTION) - spare);
        let [high, low] = aligned.to_be_bytes();
        self.latch = Some((index as u8, low));
        Reply::Byte(high)
    }

    // IEC 62386-301 §9.3
    fn latched(&mut self, selected: &[bool; KEYS]) -> Reply {
        match self.latch {
            Some((index, low)) if selected.get(usize::from(index)) == Some(&true) => {
                self.latch = None;
                Reply::Byte(low)
            }
            _ => Reply::None,
        }
    }
}

const fn timer_of(kind: InstanceKind, opcode: u8) -> Option<usize> {
    match (kind, opcode) {
        (InstanceKind::Button, 0x00..=0x03) => Some(opcode as usize),
        (InstanceKind::Encoder, 0x10) => Some(crate::encoder::T_REPORT),
        (InstanceKind::Encoder, 0x11) => Some(crate::encoder::T_DEADTIME),
        _ => None,
    }
}

fn set_common(instance: &mut Instance, kind: InstanceKind, opcode: u8, value: u8) {
    match opcode {
        0x61 if (PRIORITY_MIN..=PRIORITY_MAX).contains(&value) => instance.priority = value,
        0x62 => instance.active = true,
        0x63 => instance.active = false,
        0x64..=0x66 if value <= GROUP_MAX || value == MASK => {
            instance.groups[usize::from(opcode - 0x64)] = value;
        }
        0x67 if value <= SCHEME_MAX => instance.scheme = value,
        0x68 if kind == InstanceKind::Button || value <= ENCODER_FILTER => instance.filter = value,
        _ => {}
    }
}

fn timer_query(kind: InstanceKind, instance: &Instance, opcode: u8) -> Reply {
    let timers = instance.timers;
    match (kind, opcode) {
        (InstanceKind::Button, 0x0A) => Reply::Byte(timers[0]),
        (InstanceKind::Button, 0x0B) => Reply::Byte(SHORT_MIN),
        (InstanceKind::Button, 0x0C) => Reply::Byte(timers[1]),
        (InstanceKind::Button, 0x0D) => Reply::Byte(DOUBLE_MIN),
        (InstanceKind::Button, 0x0E) => Reply::Byte(timers[2]),
        (InstanceKind::Button, 0x0F) => Reply::Byte(timers[3]),
        (InstanceKind::Encoder, 0x1D) => Reply::Byte(timers[crate::encoder::T_DEADTIME]),
        (InstanceKind::Encoder, 0x1E) => Reply::Byte(timers[crate::encoder::T_REPORT]),
        _ => Reply::None,
    }
}

#[cfg(test)]
mod tests {
    use crate::core::tests::Bus;
    use crate::frame::Reply;

    #[test]
    fn a_fresh_button_instance_answers_its_factory_configuration() {
        let mut bus = Bus::new();
        for (query, value) in [(0x84, 3), (0x90, 0xF4), (0x0A, 25), (0x0E, 8), (0x0F, 20), (0x8B, 0)] {
            assert_eq!(bus.send(0xFF_0300 | query), Reply::Byte(value), "query {query:02x}");
        }
    }

    #[test]
    fn configuration_changes_the_addressed_instance_alone() {
        let mut bus = Bus::new();
        bus.send(0xC1_3005);
        bus.twice(0xFF_0361);
        assert_eq!(bus.send(0xFF_0384), Reply::Byte(5));
        assert_eq!(bus.send(0xFF_0284), Reply::Byte(3));
        bus.send(0xC1_300A);
        bus.twice(0xFF_0300);
        assert_eq!(bus.send(0xFF_030A), Reply::Byte(10));
        assert_eq!(bus.send(0xFF_020A), Reply::Byte(25));
    }

    #[test]
    fn a_scheme_that_needs_a_short_address_is_not_kept_without_one() {
        let mut bus = Bus::new();
        bus.send(0xC1_3002);
        bus.twice(0xFF_0367);
        assert_eq!(bus.send(0xFF_038B), Reply::Byte(0));
    }

    #[test]
    fn an_instance_group_address_reaches_its_members_alone() {
        let mut bus = Bus::new();
        bus.send(0xC1_3003);
        bus.twice(0xFF_0064);
        assert_eq!(bus.send(0xFF_8388), Reply::Byte(3));
        assert_eq!(bus.send(0xFF_8488), Reply::None);
    }
}

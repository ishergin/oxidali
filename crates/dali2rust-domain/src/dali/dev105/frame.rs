use dali2rust_contracts::msg::{
    DeviceCommandScope, DeviceFirmwareAction, DeviceFirmwareStep, FirmwareSessionAction,
};

use crate::dali::dev103::Device103Address;

const STANDARD: u8 = 0xFB;
const STANDARD_LAST: u8 = 0x00;
const SESSION: u8 = 0xBF;
const BEGIN_BLOCK: u8 = 0xCB;
const BLOCK_DATA: u8 = 0xBD;

const START_FW_TRANSFER: u8 = 0x00;
const RESTART_FW: u8 = 0x01;
const ENABLE_RESTART: u8 = 0x02;
const FINISH_FW_UPDATE: u8 = 0x03;
const CANCEL_FW_UPDATE: u8 = 0x04;
const QUERY_FW_UPDATE_FEATURES: u8 = 0x05;
const QUERY_FW_RESTART_ENABLED: u8 = 0x06;
const QUERY_FW_UPDATE_RUNNING: u8 = 0x07;
const QUERY_BLOCK_FAULT: u8 = 0x08;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForwardFrame32 {
    bytes: [u8; 4],
}

// IEC 62386-105 Table 6, Table 7
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirmwareFrame {
    Step(DeviceFirmwareStep),
    BeginBlock(u32),
    BlockData([u8; 3]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepWire {
    pub frame: ForwardFrame32,
    pub send_twice: bool,
    pub expects_backward: bool,
}

impl ForwardFrame32 {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self { bytes }
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 4] {
        self.bytes
    }

    #[must_use]
    pub const fn begin_block(block: u32) -> Self {
        let [_, high, middle, low] = block.to_be_bytes();
        Self::from_bytes([BEGIN_BLOCK, high, middle, low])
    }

    #[must_use]
    pub const fn block_data([high, middle, low]: [u8; 3]) -> Self {
        Self::from_bytes([BLOCK_DATA, high, middle, low])
    }

    #[must_use]
    pub fn decode(self) -> Option<FirmwareFrame> {
        match self.bytes {
            [BEGIN_BLOCK, high, middle, low] => {
                Some(FirmwareFrame::BeginBlock(u32::from_be_bytes([0, high, middle, low])))
            }
            [BLOCK_DATA, data @ ..] => Some(FirmwareFrame::BlockData(data)),
            [SESSION, STANDARD, opcode, STANDARD_LAST] => {
                session_action(opcode).map(|action| FirmwareFrame::Step(DeviceFirmwareStep::Session(action)))
            }
            [address, STANDARD, opcode, STANDARD_LAST] => {
                let step = DeviceFirmwareStep::Device { scope: scope_of(address)?, action: device_action(opcode)? };
                Some(FirmwareFrame::Step(step))
            }
            _ => None,
        }
    }
}

// IEC 62386-105 §11.3.2
#[must_use]
pub const fn step_wire(step: DeviceFirmwareStep) -> StepWire {
    let (address, (opcode, send_twice, expects_backward)) = match step {
        DeviceFirmwareStep::Device { scope, action } => (device_address(scope).encode(), device_row(action)),
        DeviceFirmwareStep::Session(action) => (SESSION, session_row(action)),
    };
    StepWire {
        frame: ForwardFrame32::from_bytes([address, STANDARD, opcode, STANDARD_LAST]),
        send_twice,
        expects_backward,
    }
}

const fn device_row(action: DeviceFirmwareAction) -> (u8, bool, bool) {
    match action {
        DeviceFirmwareAction::StartTransfer => (START_FW_TRANSFER, true, true),
        DeviceFirmwareAction::Restart => (RESTART_FW, true, true),
        DeviceFirmwareAction::EnableRestart => (ENABLE_RESTART, true, false),
        DeviceFirmwareAction::QueryFeatures => (QUERY_FW_UPDATE_FEATURES, false, true),
        DeviceFirmwareAction::QueryRestartEnabled => (QUERY_FW_RESTART_ENABLED, false, true),
    }
}

const fn session_row(action: FirmwareSessionAction) -> (u8, bool, bool) {
    match action {
        FirmwareSessionAction::Finish => (FINISH_FW_UPDATE, true, true),
        FirmwareSessionAction::Cancel => (CANCEL_FW_UPDATE, true, false),
        FirmwareSessionAction::QueryRunning => (QUERY_FW_UPDATE_RUNNING, false, true),
        FirmwareSessionAction::QueryBlockFault => (QUERY_BLOCK_FAULT, false, true),
    }
}

const fn device_action(opcode: u8) -> Option<DeviceFirmwareAction> {
    Some(match opcode {
        START_FW_TRANSFER => DeviceFirmwareAction::StartTransfer,
        RESTART_FW => DeviceFirmwareAction::Restart,
        ENABLE_RESTART => DeviceFirmwareAction::EnableRestart,
        QUERY_FW_UPDATE_FEATURES => DeviceFirmwareAction::QueryFeatures,
        QUERY_FW_RESTART_ENABLED => DeviceFirmwareAction::QueryRestartEnabled,
        _ => return None,
    })
}

const fn session_action(opcode: u8) -> Option<FirmwareSessionAction> {
    Some(match opcode {
        FINISH_FW_UPDATE => FirmwareSessionAction::Finish,
        CANCEL_FW_UPDATE => FirmwareSessionAction::Cancel,
        QUERY_FW_UPDATE_RUNNING => FirmwareSessionAction::QueryRunning,
        QUERY_BLOCK_FAULT => FirmwareSessionAction::QueryBlockFault,
        _ => return None,
    })
}

// IEC 62386-105 §7.2.2
const fn device_address(scope: DeviceCommandScope) -> Device103Address {
    match scope {
        DeviceCommandScope::Broadcast => Device103Address::Broadcast,
        DeviceCommandScope::Unaddressed => Device103Address::BroadcastUnaddressed,
        DeviceCommandScope::Short(short) => Device103Address::Short(short),
    }
}

const fn scope_of(address: u8) -> Option<DeviceCommandScope> {
    if address & 1 == 0 {
        return None;
    }
    match Device103Address::decode(address) {
        Some(Device103Address::Broadcast) => Some(DeviceCommandScope::Broadcast),
        Some(Device103Address::BroadcastUnaddressed) => Some(DeviceCommandScope::Unaddressed),
        Some(Device103Address::Short(short)) => Some(DeviceCommandScope::Short(short)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE_ACTIONS: [DeviceFirmwareAction; 5] = [
        DeviceFirmwareAction::StartTransfer,
        DeviceFirmwareAction::Restart,
        DeviceFirmwareAction::EnableRestart,
        DeviceFirmwareAction::QueryFeatures,
        DeviceFirmwareAction::QueryRestartEnabled,
    ];
    const SESSION_ACTIONS: [FirmwareSessionAction; 4] = [
        FirmwareSessionAction::Finish,
        FirmwareSessionAction::Cancel,
        FirmwareSessionAction::QueryRunning,
        FirmwareSessionAction::QueryBlockFault,
    ];

    fn device(short: u8, action: DeviceFirmwareAction) -> DeviceFirmwareStep {
        DeviceFirmwareStep::Device { scope: DeviceCommandScope::Short(short), action }
    }

    // IEC 62386-105 Table 6
    #[test]
    fn every_step_has_the_frame_of_the_command_table() {
        let opcodes: Vec<[u8; 4]> = DEVICE_ACTIONS
            .into_iter()
            .map(|action| step_wire(device(10, action)).frame.as_bytes())
            .collect();
        assert_eq!(opcodes, [0x00, 0x01, 0x02, 0x05, 0x06].map(|opcode| [0x15, 0xFB, opcode, 0x00]));
        let opcodes: Vec<[u8; 4]> = SESSION_ACTIONS
            .into_iter()
            .map(|action| step_wire(DeviceFirmwareStep::Session(action)).frame.as_bytes())
            .collect();
        assert_eq!(opcodes, [0x03, 0x04, 0x07, 0x08].map(|opcode| [0xBF, 0xFB, opcode, 0x00]));
    }

    // IEC 62386-105 Table 6
    #[test]
    fn every_row_of_the_command_table_has_its_answer_and_send_twice_columns() {
        const ANSWER: bool = true;
        const TWICE: bool = true;
        let rows = [
            (device(1, DeviceFirmwareAction::StartTransfer), ANSWER, TWICE),
            (device(1, DeviceFirmwareAction::Restart), ANSWER, TWICE),
            (device(1, DeviceFirmwareAction::EnableRestart), !ANSWER, TWICE),
            (DeviceFirmwareStep::Session(FirmwareSessionAction::Finish), ANSWER, TWICE),
            (DeviceFirmwareStep::Session(FirmwareSessionAction::Cancel), !ANSWER, TWICE),
            (device(1, DeviceFirmwareAction::QueryFeatures), ANSWER, !TWICE),
            (device(1, DeviceFirmwareAction::QueryRestartEnabled), ANSWER, !TWICE),
            (DeviceFirmwareStep::Session(FirmwareSessionAction::QueryRunning), ANSWER, !TWICE),
            (DeviceFirmwareStep::Session(FirmwareSessionAction::QueryBlockFault), ANSWER, !TWICE),
        ];
        assert_eq!(rows.len(), DEVICE_ACTIONS.len() + SESSION_ACTIONS.len());
        for (step, answer, twice) in rows {
            let wire = step_wire(step);
            assert_eq!((wire.expects_backward, wire.send_twice), (answer, twice), "{step:?}");
        }
    }

    #[test]
    fn a_query_goes_once_and_everything_that_changes_a_device_goes_twice() {
        let steps = DEVICE_ACTIONS.map(|action| device(1, action)).into_iter()
            .chain(SESSION_ACTIONS.map(DeviceFirmwareStep::Session));
        for step in steps {
            let wire = step_wire(step);
            assert_eq!(wire.send_twice, wire.frame.as_bytes()[2] < QUERY_FW_UPDATE_FEATURES, "{step:?}");
            assert!(wire.send_twice || wire.expects_backward, "{step:?}");
        }
    }

    #[test]
    fn a_frame_reads_back_as_the_step_it_was_built_from() {
        for scope in [DeviceCommandScope::Short(63), DeviceCommandScope::Broadcast, DeviceCommandScope::Unaddressed] {
            for action in DEVICE_ACTIONS {
                let step = DeviceFirmwareStep::Device { scope, action };
                assert_eq!(step_wire(step).frame.decode(), Some(FirmwareFrame::Step(step)));
            }
        }
        for action in SESSION_ACTIONS {
            let step = DeviceFirmwareStep::Session(action);
            assert_eq!(step_wire(step).frame.decode(), Some(FirmwareFrame::Step(step)));
        }
        assert_eq!(ForwardFrame32::begin_block(0x01_0203).decode(), Some(FirmwareFrame::BeginBlock(0x01_0203)));
        assert_eq!(ForwardFrame32::block_data([1, 2, 3]).decode(), Some(FirmwareFrame::BlockData([1, 2, 3])));
    }

    // IEC 62386-105 §7.2.2
    #[test]
    fn a_frame_for_control_gear_or_an_unknown_command_is_no_step() {
        for bytes in [[0x14, 0xFB, 0x00, 0x00], [0x15, 0xFB, 0x09, 0x00], [0x15, 0xFB, 0x00, 0x01], [0x15, 0x00, 0x00, 0x00]] {
            assert_eq!(ForwardFrame32::from_bytes(bytes).decode(), None, "{bytes:02X?}");
        }
    }
}

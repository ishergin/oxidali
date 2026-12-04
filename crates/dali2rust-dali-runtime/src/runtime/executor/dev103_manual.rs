use dali2rust_contracts::msg::{
    MANUAL_CONFIG_WRITTEN_103, MANUAL_CONFIG_WRITTEN_3XX, MANUAL_CONFIG_WRITTEN_FEATURE,
};
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::dev103::{
    Device103Address, ForwardFrame24, InstanceAddress, Manual333Command, MANUAL_CONFIG_BYTE_MAX,
    MANUAL_CONFIG_DEVICE_MAX,
    MANUAL_CONFIG_DEVICE_SHORT_ADDRESS, MANUAL_CONFIG_INSTANCE_103_MAX,
};
use dali2rust_domain::dali::pres::DaliResponse;

use super::dev103::{read_declared, send, send_twice, stage_dtr0, verify_readback};
use crate::runtime::executor::SemanticDaliError;

pub const MANUAL_CONFIG_NOT_SUPPORTED: &str = "manual_config_not_supported";
pub const MANUAL_CONFIG_UNANSWERED: &str = "manual_config_unanswered";
pub const MANUAL_CONFIG_WOULD_UNADDRESS: &str = "manual_config_would_unaddress";
pub const MANUAL_CONFIG_WOULD_READDRESS: &str = "manual_config_would_readdress";


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualConfigPart {
    Part103,
    Part3xx,
    Feature,
}

impl ManualConfigPart {
    pub const ALL: [Self; 3] = [Self::Part103, Self::Part3xx, Self::Feature];

    #[must_use]
    pub const fn bit(self) -> u8 {
        match self {
            Self::Part103 => MANUAL_CONFIG_WRITTEN_103,
            Self::Part3xx => MANUAL_CONFIG_WRITTEN_3XX,
            Self::Feature => MANUAL_CONFIG_WRITTEN_FEATURE,
        }
    }

    const fn capability(self) -> Manual333Command {
        match self {
            Self::Part103 => Manual333Command::QueryCapability103,
            Self::Part3xx => Manual333Command::QueryCapability3xx,
            Self::Feature => Manual333Command::QueryCapabilityFeature3xx,
        }
    }

    const fn set(self) -> Manual333Command {
        match self {
            Self::Part103 => Manual333Command::SetManualConfig103,
            Self::Part3xx => Manual333Command::SetManualConfig3xx,
            Self::Feature => Manual333Command::SetManualConfigFeature3xx,
        }
    }

    const fn query(self) -> Manual333Command {
        match self {
            Self::Part103 => Manual333Command::QueryManualConfig103,
            Self::Part3xx => Manual333Command::QueryManualConfig3xx,
            Self::Feature => Manual333Command::QueryManualConfigFeature3xx,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualConfigScope {
    Device,
    Instance(u8),
}

impl ManualConfigScope {
    #[must_use]
    pub const fn of(instance_number: Option<u8>) -> Self {
        match instance_number {
            Some(number) => Self::Instance(number),
            None => Self::Device,
        }
    }

    const fn feature_address(self) -> InstanceAddress {
        match self {
            Self::Device => InstanceAddress::FeatureDevice,
            Self::Instance(number) => InstanceAddress::FeatureNumber(number),
        }
    }

    // IEC 62386-333 Table 5, Table 6
    const fn ceiling(self, part: ManualConfigPart) -> u8 {
        match (self, part) {
            (Self::Device, ManualConfigPart::Part103) => MANUAL_CONFIG_DEVICE_MAX,
            (Self::Instance(_), ManualConfigPart::Part103) => MANUAL_CONFIG_INSTANCE_103_MAX,
            _ => MANUAL_CONFIG_BYTE_MAX,
        }
    }

    // IEC 62386-333 §11.11.3, §11.12.7, §11.12.9
    const fn holds(self, part: ManualConfigPart) -> bool {
        !matches!((self, part), (Self::Device, ManualConfigPart::Part3xx))
    }

    const fn frame(
        self,
        command: Manual333Command,
        address: Device103Address,
    ) -> ForwardFrame24 {
        command.frame(address, self.feature_address())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ManualConfigBytes {
    pub part_103: Option<u8>,
    pub part_3xx: Option<u8>,
    pub feature: Option<u8>,
}

impl ManualConfigBytes {
    #[must_use]
    pub const fn get(&self, part: ManualConfigPart) -> Option<u8> {
        match part {
            ManualConfigPart::Part103 => self.part_103,
            ManualConfigPart::Part3xx => self.part_3xx,
            ManualConfigPart::Feature => self.feature,
        }
    }

    fn set(&mut self, part: ManualConfigPart, value: Option<u8>) {
        match part {
            ManualConfigPart::Part103 => self.part_103 = value,
            ManualConfigPart::Part3xx => self.part_3xx = value,
            ManualConfigPart::Feature => self.feature = value,
        }
    }
}

// IEC 62386-333 §11.12.4, §11.12.5, §11.12.6
pub(super) fn read_manual_config(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
    scope: ManualConfigScope,
    contended: &mut bool,
) -> Result<ManualConfigBytes, SemanticDaliError> {
    let mut bytes = ManualConfigBytes::default();
    for part in ManualConfigPart::ALL {
        if !scope.holds(part) {
            continue;
        }
        let answered = read_declared(controller, scope.frame(part.query(), address), contended)?;
        bytes.set(part, answered.filter(|variables| *variables <= scope.ceiling(part)));
        if bytes.part_103.is_none() {
            break;
        }
    }
    Ok(bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualConfigProof {
    pub touched: u8,
    pub seen: ManualConfigBytes,
    pub outcome: Result<(), SemanticDaliError>,
}

// IEC 62386-333 §11.11
pub fn set_manual_config_verified(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    scope: ManualConfigScope,
    wanted: ManualConfigBytes,
) -> ManualConfigProof {
    let address = Device103Address::Short(short_address);
    let mut proof = ManualConfigProof { touched: 0, seen: ManualConfigBytes::default(), outcome: Ok(()) };
    for part in ManualConfigPart::ALL {
        let Some(value) = wanted.get(part).filter(|_| scope.holds(part)) else { continue };
        let step = write_part(controller, address, scope, part, value);
        if step.pair_left {
            proof.touched |= part.bit();
            proof.seen.set(part, step.seen);
        }
        if step.outcome.is_err() {
            proof.outcome = step.outcome;
            break;
        }
        controller.step_boundary();
    }
    proof
}

struct PartProof {
    pair_left: bool,
    seen: Option<u8>,
    outcome: Result<(), SemanticDaliError>,
}

fn write_part(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
    scope: ManualConfigScope,
    part: ManualConfigPart,
    value: u8,
) -> PartProof {
    if let Err(refusal) = admit_part(controller, address, scope, part, value) {
        return PartProof { pair_left: false, seen: None, outcome: Err(refusal) };
    }
    let mut pairs_begun = 0_u32;
    let written = controller.unit(|c| {
        stage_dtr0(c, address, value)?;
        pairs_begun += 1;
        send_twice(c, scope.frame(part.set(), address))
    });
    if let Err(error) = written {
        let refused_whole = matches!(error, SemanticDaliError::Conflict(_));
        let pair_left = pairs_begun > u32::from(refused_whole);
        return PartProof { pair_left, seen: None, outcome: Err(error) };
    }
    let (seen, outcome) = match send(controller, scope.frame(part.query(), address), true) {
        Err(error) => (None, Err(error)),
        Ok(answer) => held_proof(answer, scope.ceiling(part), value),
    };
    PartProof { pair_left: true, seen, outcome }
}

fn held_proof(
    answer: DaliResponse,
    ceiling: u8,
    value: u8,
) -> (Option<u8>, Result<(), SemanticDaliError>) {
    match answer {
        DaliResponse::Answer(seen) if seen <= ceiling => {
            (Some(seen), verify_readback(answer, |held| held == value).map(|_| ()))
        }
        other => (None, verify_readback(other, |_| false).map(|_| ())),
    }
}

// IEC 62386-333 §11.11, §9.4.5.2
fn admit_part(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
    scope: ManualConfigScope,
    part: ManualConfigPart,
    value: u8,
) -> Result<(), SemanticDaliError> {
    let capability = answered_byte(controller, scope.frame(part.capability(), address), scope.ceiling(part))?;
    if value & !capability != 0 {
        return Err(SemanticDaliError::OperationFailed(MANUAL_CONFIG_NOT_SUPPORTED));
    }
    if !matches!((scope, part), (ManualConfigScope::Device, ManualConfigPart::Part103)) {
        return Ok(());
    }
    let current = answered_byte(controller, scope.frame(part.query(), address), scope.ceiling(part))?;
    short_address_stays(current, value)
}

// IEC 62386-333 §9.4.3.4, §9.4.5.2
fn short_address_stays(current: u8, value: u8) -> Result<(), SemanticDaliError> {
    let held = current & MANUAL_CONFIG_DEVICE_SHORT_ADDRESS != 0;
    let wanted = value & MANUAL_CONFIG_DEVICE_SHORT_ADDRESS != 0;
    match (held, wanted) {
        (true, false) => Err(SemanticDaliError::OperationFailed(MANUAL_CONFIG_WOULD_UNADDRESS)),
        (false, true) => Err(SemanticDaliError::OperationFailed(MANUAL_CONFIG_WOULD_READDRESS)),
        _ => Ok(()),
    }
}

fn answered_byte(
    controller: &mut impl DaliApplicationController,
    frame: ForwardFrame24,
    ceiling: u8,
) -> Result<u8, SemanticDaliError> {
    match send(controller, frame, true)? {
        DaliResponse::NoAnswer => Err(SemanticDaliError::OperationFailed(MANUAL_CONFIG_UNANSWERED)),
        answered => verify_readback(answered, |seen| seen <= ceiling),
    }
}

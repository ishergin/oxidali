use dali2rust_contracts::msg::{ColorMode, LightSetpoint, PowerState};
use dali2rust_domain::dali::commands::DaliResponse;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::pres::special::SpecialCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::types::DaliAddress;

use dali2rust_contracts::msg::ColorValue;

use crate::runtime::executor::helpers::{
    ArmedCommand, dali_short_address, kelvin_to_mirek, send_dt8_raw, send_dt8_raw_query,
    send_dtr0_backed_extended, send_extended_query, send_special, send_standard,
    send_standard_response, SemanticDaliError, DT8_ACTIVATE, DT8_QUERY_COLOUR_STATUS,
    DT8_SET_TEMPERATURE_TC,
    DT8_SET_TEMPORARY_RGB_DIMLEVEL, DT8_SET_TEMPORARY_WAF_DIMLEVEL,
    DT8_SET_TEMPORARY_X_COORDINATE, DT8_SET_TEMPORARY_Y_COORDINATE, PROGRAM_VERIFY_REPAIRS,
};
use dali2rust_domain::dali::devices::dt8_color::{
    active_colour_type, gear_features_automatic_activation, gear_features_store_operand,
    rgbwaf_control_drives, rgbwaf_control_is_target, rgbwaf_control_operand,
    srgb_channel_to_dim_level, ColorType, Dt8Command, RGBWAF_CONTROL_ALL_CHANNELS,
    RGBWAF_CONTROL_RGB_CHANNELS,
};
use dali2rust_domain::dali::pres::extended::ExtendedCommand;

use dali2rust_domain::dali::devices::dt8_color::{
    COLOUR_STATUS_TC_OUT_OF_RANGE as DT8_STATUS_TC_OUT_OF_RANGE,
    COLOUR_STATUS_XY_OUT_OF_RANGE as DT8_STATUS_XY_OUT_OF_RANGE,
};

pub fn apply_with_sequence_retry<C: DaliApplicationController, T>(
    controller: &mut C,
    sequence_retries: u8,
    mut run: impl FnMut(&mut C) -> Result<T, SemanticDaliError>,
) -> Result<T, SemanticDaliError> {
    let mut result = run(controller);
    for _ in 0..sequence_retries {
        match result {
            Err(error) if error.is_bus_contended() && controller.may_repeat() => result = run(controller),
            other => return other,
        }
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairAutoActivation {
    No,
    Yes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssertRgbwafControl {
    No,
    Yes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorWritePolicy {
    pub auto_activation: RepairAutoActivation,
    pub rgbwaf_control: AssertRgbwafControl,
}

impl ColorWritePolicy {
    pub const NONE: Self = Self {
        auto_activation: RepairAutoActivation::No,
        rgbwaf_control: AssertRgbwafControl::No,
    };
}

pub fn apply_short_target_state(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    setpoint: &LightSetpoint,
    policy: ColorWritePolicy,
) -> Result<(), SemanticDaliError> {
    if setpoint.states_color() {
        ready_for_color(controller, short_address, policy)?;
    }
    apply_target_state(controller, dali_short_address(short_address)?, setpoint, policy.rgbwaf_control)
}

pub fn ready_for_color(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    policy: ColorWritePolicy,
) -> Result<(), SemanticDaliError> {
    if policy.auto_activation == RepairAutoActivation::No {
        return Ok(());
    }
    ensure_automatic_activation(controller, dali_short_address(short_address)?)
}

pub const AUTO_ACTIVATION_UNRESTORED: SemanticDaliError = SemanticDaliError::OperationFailed("dt8_auto_activation_unrestored");

// IEC 62386-209 Table 5, Table 8
fn ensure_automatic_activation(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
) -> Result<(), SemanticDaliError> {
    controller.step_boundary();
    for _ in 0..=PROGRAM_VERIFY_REPAIRS {
        let armed = send_dtr0_backed_extended(
            controller,
            address,
            gear_features_store_operand(true),
            ExtendedCommand::Dt8(Dt8Command::StoreGearFeaturesStatus),
        )?;
        if armed == ArmedCommand::Sent {
            let answer = send_extended_query(
                controller,
                address,
                ExtendedCommand::Dt8(Dt8Command::QueryGearFeaturesStatus),
            )?;
            if answer.is_some_and(gear_features_automatic_activation) {
                return Ok(());
            }
        }
    }
    Err(AUTO_ACTIVATION_UNRESTORED)
}

pub fn apply_group_target_state(
    controller: &mut impl DaliApplicationController,
    group_id: u8,
    setpoint: &LightSetpoint,
) -> Result<(), SemanticDaliError> {
    let address = super::helpers::group_address(group_id)?;
    apply_target_state(controller, address, setpoint, AssertRgbwafControl::No)
}

pub fn apply_broadcast_target_state(
    controller: &mut impl DaliApplicationController,
    setpoint: &LightSetpoint,
) -> Result<(), SemanticDaliError> {
    apply_target_state(
        controller,
        DaliAddress::Broadcast,
        setpoint,
        AssertRgbwafControl::No,
    )
}

pub fn stage_color_on_all(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    setpoint: &LightSetpoint,
) -> Result<(), SemanticDaliError> {
    let Some(color) = setpoint.color.as_ref().filter(|_| setpoint.states_color()) else { return Ok(()) };
    controller.unit_exempt(|controller| apply_color(controller, address, color, AssertRgbwafControl::No))
}

// IEC 62386-209 §9.12.5
pub fn switch_on_staged(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    level: Option<u8>,
    is_color_staged: bool,
) -> Result<(), SemanticDaliError> {
    let address = dali_short_address(short_address)?;
    let told = level.map_or(StandardCommand::GoToLastActiveLevel, |level| StandardCommand::DirectArcPower { level });
    if level.is_some() || !is_color_staged {
        return send_standard(controller, address, told).map(drop);
    }
    controller.transaction_exempt(|controller| {
        controller.unit(|controller| send_colour_activate(controller, address))?;
        send_standard(controller, address, told).map(drop).map_err(unfinished_after_activation)
    })
}

fn apply_target_state(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    setpoint: &LightSetpoint,
    assert_control: AssertRgbwafControl,
) -> Result<(), SemanticDaliError> {
    controller.transaction_exempt(|controller| {
        let activation = controller.unit(|controller| {
            stage_and_activate(controller, address, setpoint, assert_control)
        })?;
        finish_activation(controller, address, setpoint, activation, assert_control)
            .map_err(unfinished_after_activation)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Activation {
    Nothing,
    Activated,
    SwitchOnNext,
}

const TARGET_STATE_UNFINISHED: &str = "target_state_unfinished";

fn stage_and_activate(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    setpoint: &LightSetpoint,
    assert_control: AssertRgbwafControl,
) -> Result<Activation, SemanticDaliError> {
    let color_staged = setpoint.states_color();
    if color_staged {
        if let Some(color) = setpoint.color.as_ref() {
            apply_color(controller, address, color, assert_control)?;
        }
    }
    if let Some(level) = setpoint.dapc_level() {
        send_standard(controller, address, StandardCommand::DirectArcPower { level })?;
        return Ok(Activation::Activated);
    }
    if color_staged {
        send_colour_activate(controller, address)?;
    }
    Ok(match (setpoint.power, color_staged) {
        (PowerState::On, _) => Activation::SwitchOnNext,
        (_, true) => Activation::Activated,
        (_, false) => Activation::Nothing,
    })
}

fn finish_activation(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    setpoint: &LightSetpoint,
    activation: Activation,
    assert_control: AssertRgbwafControl,
) -> Result<(), SemanticDaliError> {
    match activation {
        Activation::Nothing => return Ok(()),
        Activation::SwitchOnNext => {
            send_standard(controller, address, StandardCommand::GoToLastActiveLevel)?;
        }
        Activation::Activated => {}
    }
    if let Some(driven) = rgbwaf_driven_channels(setpoint, assert_control) {
        verify_rgbwaf_control(controller, address, driven)?;
    }
    Ok(())
}

pub fn unfinished(error: SemanticDaliError) -> SemanticDaliError {
    if error.is_held() { SemanticDaliError::OperationFailed(TARGET_STATE_UNFINISHED) } else { error }
}

fn unfinished_after_activation(error: SemanticDaliError) -> SemanticDaliError {
    if error.is_bus_contended() {
        SemanticDaliError::OperationFailed(TARGET_STATE_UNFINISHED)
    } else {
        error
    }
}

#[inline]
// IEC 62386-209 §9.12.5
fn send_colour_activate(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
) -> Result<(), SemanticDaliError> {
    send_dt8_raw(controller, address, DT8_ACTIVATE)
}

fn apply_color(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    color: &ColorValue,
    assert_control: AssertRgbwafControl,
) -> Result<(), SemanticDaliError> {
    let Some(expected) = stage_color(controller, address, color, assert_control)? else {
        return Ok(());
    };
    if matches!(address, DaliAddress::Short(_))
        && color_status_mismatch(controller, address, expected)?
    {
        stage_color(controller, address, color, assert_control)?;
    }
    Ok(())
}

const fn mode_driven_channels(mode: ColorMode) -> Option<u8> {
    match mode {
        ColorMode::Rgb => Some(RGBWAF_CONTROL_RGB_CHANNELS),
        ColorMode::Rgbwaf => Some(RGBWAF_CONTROL_ALL_CHANNELS),
        _ => None,
    }
}

fn rgbwaf_driven_channels(
    setpoint: &LightSetpoint,
    assert_control: AssertRgbwafControl,
) -> Option<u8> {
    if assert_control != AssertRgbwafControl::Yes {
        return None;
    }
    mode_driven_channels(setpoint.color.as_ref()?.mode)
}

fn ensure_rgbwaf_control(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    driven: u8,
) -> Result<(), SemanticDaliError> {
    if !matches!(address, DaliAddress::Short(_)) {
        return Ok(());
    }
    let answer = send_extended_query(
        controller,
        address,
        ExtendedCommand::Dt8(Dt8Command::QueryRgbwafControl),
    )?;
    if answer.is_none_or(|byte| rgbwaf_control_is_target(byte, driven)) {
        return Ok(());
    }
    for _ in 0..=PROGRAM_VERIFY_REPAIRS {
        let armed = send_dtr0_backed_extended(
            controller,
            address,
            rgbwaf_control_operand(),
            ExtendedCommand::Dt8(Dt8Command::SetTemporaryRgbwafControl),
        )?;
        if armed == ArmedCommand::Sent {
            return Ok(());
        }
    }
    Err(SemanticDaliError::OperationFailed("dt8_rgbwaf_control_unstaged"))
}

// IEC 62386-209 §9.1, §9.12.5
fn verify_rgbwaf_control(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    driven: u8,
) -> Result<(), SemanticDaliError> {
    if !matches!(address, DaliAddress::Short(_)) {
        return Ok(());
    }
    let answer = match send_extended_query(
        controller,
        address,
        ExtendedCommand::Dt8(Dt8Command::QueryRgbwafControl),
    ) {
        Err(error) if error.is_bus_contended() => None,
        answered => answered?,
    };
    if answer.is_none_or(|byte| rgbwaf_control_drives(byte, driven)) {
        return Ok(());
    }
    Err(SemanticDaliError::OperationFailed("dt8_rgbwaf_control_refused"))
}

#[derive(Clone, Copy)]
struct ColorVerifyBits {
    colour_type: ColorType,
    out_of_range_bit: u8,
}

impl ColorVerifyBits {
    // IEC 62386-209 §4.4.1, §11.3.4.3
    fn proven_by(self, status: u8) -> bool {
        active_colour_type(status) == Some(self.colour_type) && status & self.out_of_range_bit == 0
    }
}

fn stage_color(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    color: &ColorValue,
    assert_control: AssertRgbwafControl,
) -> Result<Option<ColorVerifyBits>, SemanticDaliError> {
    let bits = match color.mode {
        ColorMode::Cct => {
            apply_dt8_cct(controller, address, color.color_temperature_kelvin)?;
            ColorVerifyBits {
                colour_type: ColorType::ColorTemperature,
                out_of_range_bit: DT8_STATUS_TC_OUT_OF_RANGE,
            }
        }
        ColorMode::Xy => {
            apply_dt8_xy(controller, address, color.x, color.y)?;
            ColorVerifyBits {
                colour_type: ColorType::XyCoordinate,
                out_of_range_bit: DT8_STATUS_XY_OUT_OF_RANGE,
            }
        }
        ColorMode::Rgb | ColorMode::Rgbwaf => {
            stage_rgbwaf(controller, address, color, assert_control)?;
            ColorVerifyBits {
                colour_type: ColorType::Rgbwaf,
                out_of_range_bit: 0,
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(bits))
}

fn color_status_mismatch(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    expected: ColorVerifyBits,
) -> Result<bool, SemanticDaliError> {
    Ok(send_dt8_raw_query(controller, address, DT8_QUERY_COLOUR_STATUS)?
        .is_some_and(|status| !expected.proven_by(status)))
}

const DT8_STAGE_ARM_RETRIES: u8 = 2;

const DTR_WRITE: [fn(u8) -> SpecialCommand; 3] = [
    SpecialCommand::Dtr0,
    SpecialCommand::Dtr1,
    SpecialCommand::Dtr2,
];
const DTR_QUERY: [StandardCommand; 3] = [
    StandardCommand::QueryContentDtr0,
    StandardCommand::QueryContentDtr1,
    StandardCommand::QueryContentDtr2,
];

pub(crate) fn stage_dtrs_verified(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    values: &[u8],
) -> Result<(), SemanticDaliError> {
    stage_dtrs_within(controller, address, values, DT8_STAGE_ARM_RETRIES + 1)
}

pub(crate) fn stage_dtrs_within(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    values: &[u8],
    arms: u8,
) -> Result<(), SemanticDaliError> {
    let provable = matches!(address, DaliAddress::Short(_));
    let mut worst = StagingEcho::Silent;
    for _ in 0..arms {
        for (write, value) in DTR_WRITE.iter().zip(values) {
            send_special(controller, write(*value))?;
        }
        if !provable {
            return Ok(());
        }
        match unproved_staging(controller, address, values)? {
            None => return Ok(()),
            Some(echo) => worst = worst.max(echo),
        }
    }
    Err(SemanticDaliError::OperationFailed(worst.outcome()))
}

// IEC 62386-101 §8.2.5
// IEC 62386-102 §3.13
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum StagingEcho {
    Silent,
    Contended,
    Wrong,
}

impl StagingEcho {
    const fn outcome(self) -> &'static str {
        match self {
            Self::Silent => DT8_STAGING_UNANSWERED,
            Self::Contended => DT8_STAGING_CONTENDED,
            Self::Wrong => DT8_STAGING_UNCONFIRMED,
        }
    }
}

const DT8_STAGING_UNANSWERED: &str = "dt8_staging_unanswered";
const DT8_STAGING_CONTENDED: &str = "dt8_staging_contended";
const DT8_STAGING_UNCONFIRMED: &str = "dt8_staging_unconfirmed";

fn unproved_staging(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    values: &[u8],
) -> Result<Option<StagingEcho>, SemanticDaliError> {
    for (query, value) in DTR_QUERY.iter().zip(values) {
        let echo = match send_standard_response(controller, address, *query)? {
            DaliResponse::Answer(echo) if echo == *value => continue,
            DaliResponse::Answer(_) => StagingEcho::Wrong,
            DaliResponse::Violation => StagingEcho::Contended,
            DaliResponse::NoAnswer => StagingEcho::Silent,
        };
        return Ok(Some(echo));
    }
    Ok(None)
}

pub(crate) fn apply_dt8_cct(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    kelvin: u16,
) -> Result<(), SemanticDaliError> {
    let mirek = kelvin_to_mirek(kelvin)?;
    stage_dtrs_verified(
        controller,
        address,
        &[(mirek & 0x00FF) as u8, (mirek >> 8) as u8],
    )?;
    send_dt8_raw(controller, address, DT8_SET_TEMPERATURE_TC)
}

pub(crate) fn apply_dt8_xy(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    x: u16,
    y: u16,
) -> Result<(), SemanticDaliError> {
    controller.unit_exempt(|controller| {
        stage_dtrs_verified(controller, address, &[(x & 0x00FF) as u8, (x >> 8) as u8])?;
        send_dt8_raw(controller, address, DT8_SET_TEMPORARY_X_COORDINATE)?;

        stage_dtrs_verified(controller, address, &[(y & 0x00FF) as u8, (y >> 8) as u8])?;
        send_dt8_raw(controller, address, DT8_SET_TEMPORARY_Y_COORDINATE)
    })
}

fn stage_rgbwaf(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    color: &ColorValue,
    assert_control: AssertRgbwafControl,
) -> Result<(), SemanticDaliError> {
    if assert_control == AssertRgbwafControl::Yes {
        if let Some(driven) = mode_driven_channels(color.mode) {
            ensure_rgbwaf_control(controller, address, driven)?;
        }
    }
    apply_dt8_rgb(controller, address, color.r, color.g, color.b)?;
    let (w, a, f) = waf_channels(color);
    apply_dt8_waf(controller, address, w, a, f)?;
    Ok(())
}

// IEC 62386-209 §9.1
pub(crate) const fn waf_channels(color: &ColorValue) -> (u8, u8, u8) {
    match color.mode {
        ColorMode::Rgbwaf => (color.w, color.a, color.f),
        _ => (0, 0, 0),
    }
}

pub(crate) fn apply_dt8_rgb(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    r: u8,
    g: u8,
    b: u8,
) -> Result<(), SemanticDaliError> {
    let levels = [
        srgb_channel_to_dim_level(r),
        srgb_channel_to_dim_level(g),
        srgb_channel_to_dim_level(b),
    ];
    stage_dtrs_verified(controller, address, &levels)?;
    send_dt8_raw(controller, address, DT8_SET_TEMPORARY_RGB_DIMLEVEL)
}

pub(crate) fn apply_dt8_waf(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    w: u8,
    a: u8,
    f: u8,
) -> Result<(), SemanticDaliError> {
    let levels = [
        srgb_channel_to_dim_level(w),
        srgb_channel_to_dim_level(a),
        srgb_channel_to_dim_level(f),
    ];
    stage_dtrs_verified(controller, address, &levels)?;
    send_dt8_raw(controller, address, DT8_SET_TEMPORARY_WAF_DIMLEVEL)
}

#[cfg(test)]
mod tests;

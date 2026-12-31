use dali2rust_contracts::msg::FadeWrite;

use super::extended::{extended_fade_time_byte_from_ms, extended_fade_time_ms_from_byte};
use super::write::{answer_bits, send_dtr0_config_verified, ReadBack, WriteTally};
use super::*;

const FADE_RATE_BITS: u8 = 0x0F;
const FADE_TIME_SHIFT: u32 = 4;
const TIMES_ASKED: usize = 2;

// IEC 62386-102 §9.5.2, §9.5.4
pub(super) fn write_fade(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    tally: &mut WriteTally,
    fade: &FadeWrite,
) -> Result<(), SemanticDaliError> {
    match has_extended_fade_time(controller, address, fade)? {
        Some(true) if fade.fade_time_ms == Some(0) => {
            if write_extended_fade_time(controller, address, tally, fade.extended_fade_time_ms)? {
                write_fade_time(controller, address, tally, fade.fade_time_ms)?;
            } else {
                tally.hold_back_the_fade_time();
            }
        }
        Some(true) => {
            write_fade_time(controller, address, tally, fade.fade_time_ms)?;
            write_extended_fade_time(controller, address, tally, fade.extended_fade_time_ms)?;
        }
        Some(false) => write_without_the_extended_one(controller, address, tally, fade)?,
        None => {
            tally.proved(ReadBack::Unanswered);
            return Ok(());
        }
    }
    write_fade_rate(controller, address, tally, fade.fade_rate)
}

fn write_without_the_extended_one(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    tally: &mut WriteTally,
    fade: &FadeWrite,
) -> Result<(), SemanticDaliError> {
    let is_wanted = fade.extended_fade_time_ms.is_some_and(|ms| ms > 0);
    if is_wanted {
        tally.leave_out_the_extended_fade();
    }
    write_fade_time(controller, address, tally, fade.fade_time_ms.filter(|ms| *ms > 0 || !is_wanted))
}

// IEC 62386-102 §11.5.26
fn has_extended_fade_time(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    fade: &FadeWrite,
) -> Result<Option<bool>, SemanticDaliError> {
    if fade.extended_fade_time_ms.is_none() {
        return Ok(Some(false));
    }
    for _ in 0..TIMES_ASKED {
        if send_standard_response(controller, address, StandardCommand::QueryExtendedFadeTime)?.is_yes() {
            return Ok(Some(true));
        }
        if !send_standard_response(controller, address, StandardCommand::QueryFadeTimeFadeRate)?.is_yes() {
            return Ok(None);
        }
    }
    Ok(Some(false))
}

fn write_fade_time(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    tally: &mut WriteTally,
    fade_time_ms: Option<u32>,
) -> Result<(), SemanticDaliError> {
    let Some(ms) = fade_time_ms else { return Ok(()) };
    let verify = |c: &mut _| {
        let both = send_standard_response(c, address, StandardCommand::QueryFadeTimeFadeRate)?;
        Ok(answer_bits(both, |b| b >> FADE_TIME_SHIFT))
    };
    let code = fade_time_dtr0_from_ms(ms);
    let read_back = send_dtr0_config_verified(controller, address, code, StandardCommand::SetFadeTime, verify)?;
    tally.confirmed.fade_time_ms = tally.proved(read_back).map(fade_time_ms_from_dtr0);
    Ok(())
}

fn write_fade_rate(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    tally: &mut WriteTally,
    fade_rate: Option<u8>,
) -> Result<(), SemanticDaliError> {
    let Some(rate) = fade_rate else { return Ok(()) };
    let verify = |c: &mut _| {
        let both = send_standard_response(c, address, StandardCommand::QueryFadeTimeFadeRate)?;
        Ok(answer_bits(both, |b| b & FADE_RATE_BITS))
    };
    let read_back = send_dtr0_config_verified(controller, address, rate, StandardCommand::SetFadeRate, verify)?;
    tally.confirmed.fade_rate = tally.proved(read_back);
    Ok(())
}

fn write_extended_fade_time(
    controller: &mut impl DaliApplicationController,
    address: DaliAddress,
    tally: &mut WriteTally,
    extended_fade_time_ms: Option<u32>,
) -> Result<bool, SemanticDaliError> {
    let Some(ms) = extended_fade_time_ms else { return Ok(false) };
    let byte = extended_fade_time_byte_from_ms(ms);
    let verify = |c: &mut _| send_standard_response(c, address, StandardCommand::QueryExtendedFadeTime);
    let read_back = send_dtr0_config_verified(controller, address, byte, StandardCommand::SetExtendedFadeTime, verify)?;
    tally.confirmed.extended_fade_time_ms = tally.proved(read_back).and_then(extended_fade_time_ms_from_byte);
    Ok(tally.confirmed.extended_fade_time_ms.is_some())
}

#[cfg(test)]
mod tests;

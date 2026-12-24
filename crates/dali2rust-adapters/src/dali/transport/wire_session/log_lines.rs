use dali2rust_dali_codec::rx_decode::SniffedDecode;
use dali2rust_dali_phy::{RxCompletedEvent, PHY_TICK_US};
use dali2rust_domain::dali::frame::ForwardFrame;
use dali2rust_domain::dali::net::address::{decode_wire_address, DaliAddress};

use super::super::sniffer_diagnostics::SnifferDiagnostics;
use super::super::{UndecodableCause, MICROS_PER_MILLI};

const RANDOM_ADDR_DIAG_MAX_SAMPLES: usize = 32;

fn held_ms(run_ticks: u16) -> u32 {
    PHY_TICK_US.saturating_mul(u32::from(run_ticks)) / MICROS_PER_MILLI
}

pub(super) fn log_undecodable_in_window(cause: UndecodableCause, phase_ticks: i8) {
    match cause {
        UndecodableCause::ForeignForward16 { raw } => log_sniffed_forward16(raw, phase_ticks),
        UndecodableCause::ForeignForward24 { bytes } => log::info!(
            "DALI PHY RX: foreign forward24 in backward window 0x{:02x}{:02x}{:02x}",
            bytes[0],
            bytes[1],
            bytes[2]
        ),
        UndecodableCause::ForeignForward32 { bytes } => log::info!(
            "DALI PHY RX: foreign forward32 in backward window 0x{:08x}",
            u32::from_be_bytes(bytes)
        ),
        UndecodableCause::Backward8 => {
            log::warn!("DALI PHY RX: undecodable backward frame in window");
        }
        UndecodableCause::FrameSize { bits } => log::warn!(
            "DALI PHY RX: frame size violation in backward window ({bits} bits) \
             — §8.2.5 backward frame"
        ),
        UndecodableCause::BusPowerDown { run_ticks: run } => log::warn!(
            "DALI PHY RX: active {run} ticks ({} ms) through the backward window \
             — bus power down past 45 ms (101 Tables 18/19 footnote b), not an answer",
            held_ms(run)
        ),
        UndecodableCause::LineHeld { run_ticks: run } => log::warn!(
            "DALI PHY RX: line HELD through the backward window, {run} ticks \
             ({} ms), no edges — a bit-timing violation (101 Tables 18/19), \
             so a §8.2.5 backward frame",
            held_ms(run)
        ),
        UndecodableCause::BitTiming { run_ticks: run } => log::warn!(
            "DALI PHY RX: bit timing violation in backward window (longest \
             dominant run {run} ticks) — §8.2.5 backward frame"
        ),
    }
}

pub(super) fn log_sniffed_forward16(raw: u16, phase_ticks: i8) {
    let frame = ForwardFrame(raw);
    let addr = frame.address_byte();
    let data = frame.command_byte();
    let mode = if frame.is_direct_arc_power() {
        "dapc"
    } else {
        "command"
    };
    log_sniffed_forward16_address(raw, mode, addr, data, phase_ticks);
}

fn log_sniffed_forward16_address(raw: u16, mode: &str, addr: u8, data: u8, phase_ticks: i8) {
    match decode_wire_address(addr) {
        Ok(DaliAddress::Short(short)) => {
            log_sniff_forward16_short(raw, mode, short, addr, data, phase_ticks)
        }
        Ok(DaliAddress::Group(group)) => {
            log_sniff_forward16_group(raw, mode, group, addr, data, phase_ticks)
        }
        Ok(DaliAddress::Broadcast) => log_sniff_forward16_line(
            raw,
            mode,
            format_args!("broadcast"),
            addr,
            data,
            phase_ticks,
        ),
        Ok(DaliAddress::BroadcastUnaddressed) => log_sniff_forward16_line(
            raw,
            mode,
            format_args!("broadcast-unaddressed"),
            addr,
            data,
            phase_ticks,
        ),
        Err(_) => log_sniff_forward16_reserved(raw, mode, addr, data, phase_ticks),
    }
}

fn log_sniff_forward16_short(raw: u16, mode: &str, short: u8, addr: u8, data: u8, phase: i8) {
    log_sniff_forward16_line(raw, mode, format_args!("short={short}"), addr, data, phase);
}

fn log_sniff_forward16_group(raw: u16, mode: &str, group: u8, addr: u8, data: u8, phase: i8) {
    log_sniff_forward16_line(raw, mode, format_args!("group={group}"), addr, data, phase);
}

fn log_sniff_forward16_reserved(raw: u16, mode: &str, addr: u8, data: u8, phase: i8) {
    log_sniff_forward16_line(
        raw,
        mode,
        format_args!("reserved addr=0x{addr:02x}"),
        addr,
        data,
        phase,
    );
}

fn log_sniff_forward16_line(
    raw: u16,
    mode: &str,
    addr_label: core::fmt::Arguments<'_>,
    addr: u8,
    data: u8,
    phase_ticks: i8,
) {
    if phase_ticks == 0 {
        log::info!(
            "DALI sniff: foreign forward16=0x{raw:04x} ({mode}, {addr_label}, addr=0x{addr:02x}, data=0x{data:02x})"
        );
    } else {
        log::info!(
            "DALI sniff: foreign forward16=0x{raw:04x} ({mode}, {addr_label}, addr=0x{addr:02x}, data=0x{data:02x}, phase-adjusted, phase_ticks={phase_ticks})"
        );
    }
}

pub(super) fn log_random_address_rx_samples(forward_frame: u16, ev: &RxCompletedEvent, decoded: Option<u8>) {
    let byte_label = match (forward_frame & 0x00FF) as u8 {
        0xC2 => "H",
        0xC3 => "M",
        0xC4 => "L",
        _ => return,
    };
    let n = core::cmp::min(ev.sample_count as usize, RANDOM_ADDR_DIAG_MAX_SAMPLES)
        .min(ev.samples.len());
    let mut hex_buf = [0u8; RANDOM_ADDR_DIAG_MAX_SAMPLES * 3];
    let hex_len = write_hex_bytes(&ev.samples[..n], &mut hex_buf);
    let hex = core::str::from_utf8(&hex_buf[..hex_len]).unwrap_or("");
    log::info!(
        "DALI PHY RX diag: QueryRandomAddress{byte_label} forward16=0x{forward_frame:04x} decoded={decoded:?} sample_count={count} raw=[{hex}]",
        count = ev.sample_count
    );
}

pub(super) fn maybe_dump_calibration_capture(
    ev: &RxCompletedEvent,
    decoded: SniffedDecode,
    diagnostics: &mut SnifferDiagnostics,
) {
    if diagnostics.calibration_dump_due(decoded.frame) {
        log_sniff_capture(ev, &decoded, "calibration (this one DECODED)");
    }
}

pub(super) fn log_sniff_capture(
    ev: &RxCompletedEvent,
    decoded: &SniffedDecode,
    detail: impl core::fmt::Display,
) {
    let n = core::cmp::min(usize::from(ev.sample_count), RxCompletedEvent::MAX_SAMPLES);
    let mut hex_buf = [0u8; RxCompletedEvent::MAX_SAMPLES * 3];
    let hex_len = write_hex_bytes(&ev.samples[..n], &mut hex_buf);
    let hex = core::str::from_utf8(&hex_buf[..hex_len]).unwrap_or("");
    log::warn!(
        "DALI sniff: {detail}: samples={} pre_idle={} phase={} score={} capture=[{hex}]",
        ev.sample_count,
        ev.pre_idle_ticks,
        decoded.phase_ticks,
        decoded.score
    );
}

fn write_hex_bytes(bytes: &[u8], out: &mut [u8]) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut pos = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 {
            if pos >= out.len() {
                break;
            }
            out[pos] = b' ';
            pos += 1;
        }
        if pos + 2 > out.len() {
            break;
        }
        out[pos] = HEX[(b >> 4) as usize];
        out[pos + 1] = HEX[(b & 0x0F) as usize];
        pos += 2;
    }
    pos
}

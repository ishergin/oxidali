use core::arch::global_asm;
use core::mem::{offset_of, size_of};

use dali2rust_button_link::capture::CaptureRecord;
use dali2rust_button_link::service::Service;
use dali2rust_button_link::wire::Frame;

use super::wire::App;

macro_rules! publish_offsets {
    ($($name:literal: $holder:ty, $($field:tt).+;)+) => {
        $(global_asm!(
            concat!(".globl ", $name),
            concat!(".set ", $name, ", {offset}"),
            offset = const offset_of!($holder, $($field).+),
        );)+
    };
}

publish_offsets! {
    "db4b_app.written": App, written;
    "db4b_app.overwritten": App, overwritten;
    "db4b_app.overruns": App, overruns;
    "db4b_app.history": App, history;
    "db4b_app.frames": App, board.frames;
    "db4b_app.last": App, board.rx.last;
    "db4b_app.sent": App, board.tx.sent;
    "db4b_app.collisions": App, board.tx.collisions;
    "db4b_app.recovered": App, board.tx.recovered;
    "db4b_app.faults": App, board.tx.faults;
    "db4b_frame.bits": Frame, bits;
    "db4b_record.frame": CaptureRecord, frame;
    "db4b_button.writes": Service, journals.writes;
    "db4b_button.commits": Service, journals.commits;
    "db4b_button.errors": Service, journals.errors;
}

global_asm!(
    ".globl db4b_record.bytes",
    ".set db4b_record.bytes, {bytes}",
    bytes = const size_of::<CaptureRecord>(),
);

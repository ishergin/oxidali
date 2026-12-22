#!/bin/sh
set -eu
cd "$(dirname "$0")"
root="$(cd ../../../.. && pwd)"
command -v rustc >/dev/null || { echo "FAIL rustc is missing" >&2; exit 1; }
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
compile() { ${CC:-cc} -std=c11 -O2 -Wall -Wextra -Werror "$@"; }
rust() { rustc --edition 2021 -O --target "$(rustc -vV | sed -n 's/^host: //p')" "$@"; }
rust --crate-type rlib --crate-name dali2rust_button_record -o "$out/libdali2rust_button_record.rlib" \
    "$root/crates/dali2rust-button-record/src/lib.rs"
rust --crate-type rlib --crate-name dali2rust_button_core -o "$out/libdali2rust_button_core.rlib" \
    --extern dali2rust_button_record="$out/libdali2rust_button_record.rlib" \
    "$root/crates/dali2rust-button-core/src/lib.rs"
rust --crate-type staticlib --crate-name dali2rust_button_ffi -o "$out/libbutton.a" \
    -L "$out" --extern dali2rust_button_core="$out/libdali2rust_button_core.rlib" \
    "$root/crates/dali2rust-button-ffi/src/lib.rs"

compile test.c capture.c wire.c store.c app_clock.c -o "$out/test"
"$out/test"
compile -DDB4B_DEVICE_PROFILE=1 button_wire_test.c wire.c "$out/libbutton.a" -o "$out/button-wire-test"
"$out/button-wire-test"
for device in 0 1; do
    compile -DDB4B_DEVICE_PROFILE="$device" store_adc_test.c adc_replay.c store.c wire.c "$out/libbutton.a" -o "$out/store-adc-test"
    "$out/store-adc-test"
done
compile nv_test.c nv.c -o "$out/nv-test"
"$out/nv-test"
for provision in 1 0; do
    compile -DNFC_PROVISION="$provision" nfc_test.c nfc.c -o "$out/nfc-test"
    "$out/nfc-test"
    compile -DNFC_PROVISION="$provision" nfc_mmio_test.c -o "$out/nfc-mmio"
    "$out/nfc-mmio"
done

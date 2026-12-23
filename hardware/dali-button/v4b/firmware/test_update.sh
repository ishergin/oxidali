#!/bin/sh
set -eu
cd "$(dirname "$0")"
root="$(cd ../../../.. && pwd)"
for tool in python3 rustc "${CC:-cc}"; do
    command -v "$tool" >/dev/null || { echo "FAIL $tool is missing" >&2; exit 1; }
done
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
export PYTHONDONTWRITEBYTECODE=1
compile() { "${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror "$@"; }

compile boot_test.c boot.c crc.c -o "$out/boot-test"
"$out/boot-test"
compile flash_mmio_test.c boot.c crc.c -o "$out/flash-mmio"
"$out/flash-mmio"
python3 package_test.py

rust() { rustc --edition 2021 -O --target "$(rustc -vV | sed -n 's/^host: //p')" "$@"; }
rust --crate-type rlib --crate-name dali2rust_button_record -o "$out/libdali2rust_button_record.rlib" \
    "$root/crates/dali2rust-button-record/src/lib.rs"
rust --crate-type rlib --crate-name dali2rust_button_core -o "$out/libdali2rust_button_core.rlib" \
    --extern dali2rust_button_record="$out/libdali2rust_button_record.rlib" \
    "$root/crates/dali2rust-button-core/src/lib.rs"
rust --crate-type staticlib --crate-name dali2rust_button_ffi -o "$out/libbutton.a" \
    -L "$out" --extern dali2rust_button_core="$out/libdali2rust_button_core.rlib" \
    "$root/crates/dali2rust-button-ffi/src/lib.rs"
mkdir "$out/fixtures"
python3 package_test.py --fixtures "$out/fixtures"
compile image_test.c image.c boot.c crc.c "$out/libbutton.a" -o "$out/image-test"
"$out/image-test" "$out/fixtures"
echo "PASS bootloader decisions, flash driver, package and image checks"

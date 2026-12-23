#!/bin/sh
set -eu
cd "$(dirname "$0")"
root="$(cd ../../../.. && pwd)"
for tool in openssl python3 rustc "${CC:-cc}"; do
    command -v "$tool" >/dev/null || { echo "FAIL $tool is missing" >&2; exit 1; }
done
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
export PYTHONDONTWRITEBYTECODE=1
compile() { "${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror "$@"; }
./micro_ecc.sh "$out/micro-ecc"

compile boot_test.c boot.c crc.c -o "$out/boot-test"
"$out/boot-test"
compile flash_mmio_test.c boot.c crc.c -o "$out/flash-mmio"
"$out/flash-mmio"
python3 package_test.py

rust() { rustc --edition 2021 -O --target "$(rustc -vV | sed -n 's/^host: //p')" "$@"; }
rust --crate-type rlib --crate-name dali2rust_button_core -o "$out/libdali2rust_button_core.rlib" \
    "$root/crates/dali2rust-button-core/src/lib.rs"
rust --crate-type staticlib --crate-name dali2rust_button_ffi -o "$out/libbutton.a" \
    --extern dali2rust_button_core="$out/libdali2rust_button_core.rlib" \
    "$root/crates/dali2rust-button-ffi/src/lib.rs"
compile @"$out/micro-ecc/flags" -c "$out/micro-ecc/uECC.c" -o "$out/uECC.o"
mkdir "$out/fixtures"
python3 package_test.py --fixtures "$out/fixtures"
compile -I"$out/micro-ecc" image_test.c image.c boot.c crc.c "$out/uECC.o" "$out/libbutton.a" -o "$out/image-test"
"$out/image-test" "$out/fixtures"
echo "PASS bootloader decisions, flash driver, package and image checks"

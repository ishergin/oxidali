#!/bin/sh
set -eu
test "$#" -eq 1 || { echo "Usage: $0 output-directory" >&2; exit 2; }
BOOT_BYTES_MAX=4096
mkdir -p "$1"
out="$(cd "$1" && pwd)"
cd "$(dirname "$0")"
host="$(rustc -vV | sed -n 's/^host: //p')"
llvm="$(rustc --print sysroot)/lib/rustlib/$host/bin"
cargo build --quiet --locked --release --target thumbv6m-none-eabi -Zbuild-std=core \
    --target-dir target --features mcu --bin db4b-boot
cp target/thumbv6m-none-eabi/release/db4b-boot "$out/db4b-boot.elf"
sh no_panic.sh "$out/db4b-boot.elf"
"$llvm/rust-objcopy" -O binary "$out/db4b-boot.elf" "$out/db4b-boot.bin"
size="$(wc -c < "$out/db4b-boot.bin" | tr -d ' ')"
echo "bootloader: $size of $BOOT_BYTES_MAX bytes"
test "$size" -le "$BOOT_BYTES_MAX" || { echo "FAIL the bootloader does not fit" >&2; exit 1; }

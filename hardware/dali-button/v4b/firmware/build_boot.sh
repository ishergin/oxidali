#!/bin/sh
set -eu
test "$#" -eq 1 || { echo "Usage: $0 output-directory" >&2; exit 2; }
BOOT_BYTES_MAX=4096
mkdir -p "$1"
out="$(cd "$1" && pwd)"
cd "$(dirname "$0")"
host="$(rustc -vV | sed -n 's/^host: //p')"
llvm="$(rustc --print sysroot)/lib/rustlib/$host/bin"
set --
for source in boot_stm32 boot boot_store boot_app crc_stm32 flash_stm32; do
    clang --target=armv6m-none-eabi -mcpu=cortex-m0plus -mthumb -ffreestanding -fno-builtin \
        -std=c11 -Os -g -Wall -Wextra -Werror -ffunction-sections -fdata-sections \
        -c "$source.c" -o "$out/$source.o"
    set -- "$@" "$out/$source.o"
done
"$llvm/rust-lld" -flavor gnu --gc-sections -T boot.ld "$@" -o "$out/db4b-boot.elf"
"$llvm/rust-objcopy" -O binary "$out/db4b-boot.elf" "$out/db4b-boot.bin"
size="$(wc -c < "$out/db4b-boot.bin" | tr -d ' ')"
echo "bootloader: $size of $BOOT_BYTES_MAX bytes"
test "$size" -le "$BOOT_BYTES_MAX" || { echo "FAIL the bootloader does not fit" >&2; exit 1; }

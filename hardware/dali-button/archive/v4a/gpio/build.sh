#!/bin/sh
set -eu
cd "$(dirname "$0")"
bin="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin"
clang --target=armv6m-none-eabi -ffreestanding -mcpu=cortex-m0plus -mthumb -O2 -c stm32.c -o "$1/probe.o"
"$bin/rust-lld" -flavor gnu -T ram.ld "$1/probe.o" -o "$1/stm32.elf"
"$bin/rust-objcopy" -O binary "$1/stm32.elf" "$1/stm32.bin"

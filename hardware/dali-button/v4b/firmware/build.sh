#!/bin/sh
set -eu
test "$#" -ge 1 && test "$#" -le 2 || { echo "Usage: $0 output-directory [bench-short-address|listen|poll|app-test|speed]" >&2; exit 2; }
mkdir -p "$1"
out="$(cd "$1" && pwd)"
cd "$(dirname "$0")"
host="$(rustc -vV | sed -n 's/^host: //p')"
llvm="$(rustc --print sysroot)/lib/rustlib/$host/bin"
profile=${2:-0}
emulation=0
if [ "$profile" = listen ]; then
    sources="wire capture listen_stm32 memory"
    address=0
    image=db4b-listen
elif [ "$profile" = poll ]; then
    sources="wire stm32 memory"
    address=0
    image=db4b-poll
elif [ "$profile" = speed ]; then
    sources="speed_probe memory"
    address=0
    image=db4b-speed
    emulation=1
elif [ "$profile" = app-test ]; then
    sources="wire capture app_stm32 app_clock emulator_sensors store memory"
    address=0
    image=db4b-emulator
    emulation=1
else
    sources="wire capture app_stm32 app_clock app_store store memory"
    address=$profile
    image=db4b
fi
nfc=0
if [ "$image" = db4b ]; then
    sources="$sources nfc nfc_stm32"
    nfc=1
fi
set --
for source in $sources; do
    clang --target=armv6m-none-eabi -mcpu=cortex-m0plus -mthumb -ffreestanding -fno-builtin \
        -std=c11 -O2 -g -Wall -Wextra -Werror -ffunction-sections -fdata-sections \
        -DBENCH_SHORT_ADDRESS="$address" -DDB4B_EMULATION="$emulation" -DDB4B_NFC="$nfc" -DNFC_PROVISION="${NFC_PROVISION:-0}" -c "$source.c" -o "$out/$source.o"
    set -- "$@" "$out/$source.o"
done
"$llvm/rust-lld" -flavor gnu --gc-sections -T flash.ld "$@" -o "$out/$image.elf"
if [ "$emulation" = 0 ]; then
    "$llvm/rust-objcopy" -O binary "$out/$image.elf" "$out/$image.bin"
fi

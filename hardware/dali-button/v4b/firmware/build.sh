#!/bin/sh
set -eu
test "$#" -ge 1 && test "$#" -le 2 || { echo "Usage: $0 output-directory [bench-short-address|listen|poll|app-test|device|device-test|speed]" >&2; exit 2; }
mkdir -p "$1"
out="$(cd "$1" && pwd)"
cd "$(dirname "$0")"
host="$(rustc -vV | sed -n 's/^host: //p')"
llvm="$(rustc --print sysroot)/lib/rustlib/$host/bin"
profile=${2:-0}
emulation=0
device=0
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
elif [ "$profile" = device ] || [ "$profile" = device-test ]; then
    sources="wire capture button_app button_stm32 nv nv_stm32 boot boot_store boot_app crc_stm32 flash_stm32 image app_stm32 app_clock store memory"
    address=0
    device=1
    if [ "$profile" = device ]; then
        sources="$sources app_store"
        image=db4b-device
    else
        sources="$sources emulator_sensors"
        image=db4b-device-test
        emulation=1
    fi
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
[ "$image" != db4b ] || nfc=1
[ "$device" = 0 ] || nfc=${DB4B_NFC:-0}
[ "$nfc" = 0 ] || sources="$sources nfc nfc_stm32"
[ "$nfc$device" != 11 ] || sources="$sources button_nfc"
optimize=-O2
script=flash.ld
include=.
if [ "$device" = 1 ]; then
    script=device.ld
    include="$out/micro-ecc"
    sh ./micro_ecc.sh "$include"
    root="$(cd "${DB4B_CRATES:-../../../../crates}/.." && pwd)"
    (cd "$root" && cargo rustc --quiet --release -p dali2rust-button-ffi --crate-type staticlib \
        --target thumbv6m-none-eabi -Zbuild-std=core --target-dir "$out/rust")
fi
set --
for source in $sources; do
    case "$source" in image) optimize=-Os ;; *) optimize=-O2 ;; esac
    clang --target=armv6m-none-eabi -mcpu=cortex-m0plus -mthumb -ffreestanding -fno-builtin \
        -std=c11 "$optimize" -g -Wall -Wextra -Werror -ffunction-sections -fdata-sections -I"$include" \
        -DBENCH_SHORT_ADDRESS="$address" -DDB4B_DEVICE_PROFILE="$device" -DDB4B_EMULATION="$emulation" \
        -DDB4B_NFC="$nfc" -DNFC_PROVISION="${NFC_PROVISION:-0}" ${NFC_PASSWORD:+"-DNFC_PASSWORD=0x$NFC_PASSWORD"} \
        ${DB4B_PUBLIC_KEY:+"-DDB4B_PUBLIC_KEY=$DB4B_PUBLIC_KEY"} \
        -c "$source.c" -o "$out/$source.o"
    set -- "$@" "$out/$source.o"
done
if [ "$device" = 1 ]; then
    clang --target=armv6m-none-eabi -mcpu=cortex-m0plus -mthumb -ffreestanding -fno-builtin \
        -std=c11 -Os -g -Wall -Wextra -Werror -ffunction-sections -fdata-sections \
        @"$include/flags" -c "$include/uECC.c" -o "$out/uECC.o"
    set -- "$@" "$out/uECC.o" "$out/rust/thumbv6m-none-eabi/release/libdali2rust_button_ffi.a"
fi
"$llvm/rust-lld" -flavor gnu --gc-sections -T "$script" "$@" -o "$out/$image.elf"
if [ "$emulation" = 0 ] && [ "$profile" != device ]; then
    "$llvm/rust-objcopy" -O binary "$out/$image.elf" "$out/$image.bin"
fi

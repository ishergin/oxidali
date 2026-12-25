#!/bin/sh
set -eu
test "$#" -eq 2 || { echo "Usage: $0 output-directory device|device-nfc|provision|device-test|device-test-nfc|speed" >&2; exit 2; }
mkdir -p "$1"
out="$(cd "$1" && pwd)"
cd "$(dirname "$0")"
image=db4b-device
case "$2" in
    device) features=mcu ;;
    device-nfc) features=mcu,nfc ;;
    provision) features=mcu,provision ;;
    device-test) features=mcu,emulation ;;
    device-test-nfc) features=mcu,emulation,nfc ;;
    speed) features=mcu; image=db4b-speed ;;
    *) echo "FAIL unknown image $2" >&2; exit 2 ;;
esac
cargo build --quiet --locked --release --target thumbv6m-none-eabi -Zbuild-std=core \
    --target-dir target --features "$features" --bin "$image"
cp "target/thumbv6m-none-eabi/release/$image" "$out/db4b-$2.elf"
sh no_panic.sh "$out/db4b-$2.elf"

#!/bin/sh
set -eu
test "$#" -eq 2 || { echo "Usage: $0 output-directory device|device-test|speed" >&2; exit 2; }
mkdir -p "$1"
out="$(cd "$1" && pwd)"
cd "$(dirname "$0")"
features=mcu
case "$2" in
    device) image=db4b-device ;;
    device-test) image=db4b-device; features="$features,emulation" ;;
    speed) image=db4b-speed ;;
    *) echo "FAIL unknown image $2" >&2; exit 2 ;;
esac
[ "${DB4B_NFC:-0}" = 0 ] || features="$features,nfc"
[ "${NFC_PROVISION:-0}" = 0 ] || features="$features,provision"
cargo build --quiet --locked --release --target thumbv6m-none-eabi -Zbuild-std=core \
    --target-dir target --features "$features" --bin "$image"
cp "target/thumbv6m-none-eabi/release/$image" "$out/db4b-$2.elf"
sh no_panic.sh "$out/db4b-$2.elf"

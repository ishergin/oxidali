#!/bin/sh
set -eu
cd "$(dirname "$0")"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
"${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror test.c capture.c wire.c store.c app_clock.c -o "$out/test"
"$out/test"
if [ -f nfc_test.c ]; then
    "${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror nfc_test.c nfc.c -o "$out/nfc-test"
    "$out/nfc-test"
    "${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror nfc_mmio_test.c -o "$out/nfc-mmio"
    "$out/nfc-mmio"
fi

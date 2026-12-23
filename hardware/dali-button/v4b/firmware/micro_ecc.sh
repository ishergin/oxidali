#!/bin/sh
set -eu
test "$#" -eq 1 || { echo "Usage: $0 output-directory" >&2; exit 2; }
root="$(cd "${DB4B_CRATES:-$(dirname "$0")/../../../../crates}/.." && pwd)"
source="${MICRO_ECC:-$root/.embuild/espressif/esp-idf/v5.5.3/components/bootloader/subproject/components/micro-ecc/micro-ecc}"
test -f "$source/uECC.c" || { echo "FAIL micro-ecc is missing: no uECC.c in $source, set MICRO_ECC" >&2; exit 1; }
mkdir -p "$1"
for file in "$source"/uECC.c "$source"/*.h "$source"/*.inc; do
    sed 's/\.syntax divided *//' "$file" > "$1/$(basename "$file")"
done
cat > "$1/flags" <<'FLAGS'
-DuECC_SUPPORTS_secp160r1=0
-DuECC_SUPPORTS_secp192r1=0
-DuECC_SUPPORTS_secp224r1=0
-DuECC_SUPPORTS_secp256k1=0
-DuECC_SUPPORT_COMPRESSED_POINT=0
-DuECC_SQUARE_FUNC=1
-Wno-unused-parameter
FLAGS

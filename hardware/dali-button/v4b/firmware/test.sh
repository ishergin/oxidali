#!/bin/sh
set -eu
cd "$(dirname "$0")"
root="$(cd ../../../.. && pwd)"
for tool in cargo rustc python3 clang++; do
    command -v "$tool" >/dev/null || { echo "FAIL $tool is missing" >&2; exit 1; }
done
export PYTHONDONTWRITEBYTECODE=1
host="$(rustc -vV | sed -n 's/^host: //p')"
cargo test --quiet --locked --target "$host" --target-dir target
python3 package_test.py
(cd ../sim && python3 -m unittest test_cycle_budget test_load_controller test_layout_return buck_h100_test)
cd "$root"
cargo test --quiet --locked --target "$host" -p dali2rust-button-record -p dali2rust-button-core \
    -p dali2rust-button-link -p dali2rust-button-sim
echo "PASS register drivers, package tool, instruments, link layer, core and simulation"

#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

fail() {
  echo "verify_runtime_boundaries: $*" >&2
  exit 1
}

command -v rg >/dev/null 2>&1 || fail "ripgrep (rg) is required"

check_no_matches() {
  local message="$1"
  shift
  local matches
  matches=$(rg -n "$@" || true)
  if [[ -n "$matches" ]]; then
    fail "$message"$'\n'"$matches"
  fi
}

check_only_allowed_files() {
  local dir="$1"
  local allowed_pattern="$2"
  local files
  files=$(rg --files "$dir" || true)
  if [[ -z "$files" ]]; then
    return 0
  fi
  local unexpected
  unexpected=$(printf '%s\n' "$files" | rg -v "$allowed_pattern" || true)
  if [[ -n "$unexpected" ]]; then
    fail "unexpected files under $dir"$'\n'"$unexpected"
  fi
}

source "$ROOT/scripts/host_crates.sh"
read_host_crates || exit 1
PATH_ATTRIBUTE_TREES=(crates/dali2rust-firmware tests/dali2rust-bdd tools/dali-gear-sim)
for crate in "${HOST_CRATES[@]}"; do
  PATH_ATTRIBUTE_TREES+=("crates/$crate")
done
for tree in "${PATH_ATTRIBUTE_TREES[@]}"; do
  [[ -d "$tree" ]] || fail "missing $tree"
done

check_no_matches \
  "a module is found by its file name, never through #[path]" \
  -g '*.rs' '#\[path\s*=' \
  "${PATH_ATTRIBUTE_TREES[@]}"

check_only_allowed_files \
  crates/dali2rust-adapters/src/runtime \
  '^crates/dali2rust-adapters/src/runtime/(mod|app_router|bus_host|bus_stack|display_source|registry_init|time_settings|workers|http_bridges/[a-z_]+)\.rs$'

check_only_allowed_files \
  crates/dali2rust-adapters/src/display \
  '^crates/dali2rust-adapters/src/display/mod\.rs$'

if rg --files crates/dali2rust-dali-runtime/src/runtime | rg '/esp_thread\.rs$' >/dev/null 2>&1; then
  fail "shared esp_thread helper must live in dali2rust-bsp, not dali2rust-dali-runtime"
fi

echo "verify_runtime_boundaries: OK"

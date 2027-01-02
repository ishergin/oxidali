default_host := "aarch64-apple-darwin"

host_crates := `sed 's/#.*//' scripts/host_crates.txt | tr -d ' \t' | grep . | sed 's/^/-p /' | tr '\n' ' '`

[doc("Type-check every host crate, test targets included.")]
check:
    cargo check --target {{default_host}} --all-targets {{host_crates}}

[doc("Run the host tests (all targets, no doc-tests).")]
test:
    cargo test --target {{default_host}} --all-targets --no-fail-fast {{host_crates}}

[doc("Delete .o files older than DAYS from target/*/deps.")]
gc DAYS='7':
    #!/usr/bin/env bash
    set -euo pipefail
    for d in target/*/debug/deps target/*/release/deps; do
      [ -d "$d" ] || continue
      n=$(find "$d" -name '*.o' -mtime +{{DAYS}} | wc -l | tr -d ' ')
      echo "$d: sweeping $n stale .o (older than {{DAYS}} d)"
      find "$d" -name '*.o' -mtime +{{DAYS}} -delete
    done
    just gc-status

[doc("Count entries in each target/*/debug/deps; past 50k, test launches slow down.")]
gc-status:
    #!/usr/bin/env bash
    for d in target/*/debug/deps; do
      [ -d "$d" ] || continue
      n=$(ls "$d" | wc -l | tr -d ' ')
      printf '%s: %s entries, %s\n' "$d" "$n" "$(du -sh "$d" 2>/dev/null | cut -f1)"
      [ "$n" -gt 50000 ] && echo "  ^ past 50k — run \`just gc\`; launches out of this directory get slow long before the disk fills"
    done
    exit 0

[doc("Inner loop: check every host crate, test the named crates and BDD.")]
quick +CRATES:
    cargo check --target {{default_host}} --all-targets {{host_crates}}
    cargo test --target {{default_host}} --all-targets {{ prepend('-p ', CRATES) }}
    cargo test -p dali2rust-bdd --target {{default_host}} --test bdd

[doc("Verify BDD IDs and coverage, then run the scenarios.")]
bdd-check: && bdd
    @bash scripts/verify_bdd_ids.sh
    @bash scripts/verify_bdd_coverage.sh

bdd_shards := "1"

[doc("Run the BDD suite; bdd_shards=N splits it over N processes by feature.")]
bdd:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "{{bdd_shards}}" -le 1 ]; then
      exec cargo test --target {{default_host}} -p dali2rust-bdd --test bdd
    fi
    bin=$(cargo test --target {{default_host}} -p dali2rust-bdd --test bdd --no-run 2>&1 \
      | sed -n 's/.*Executable .*(\(.*\)).*/\1/p' | tail -1)
    logs=$(mktemp -d)
    trap 'rm -rf "$logs"' EXIT
    pids=()
    for ((i = 0; i < {{bdd_shards}}; i++)); do
      BDD_SHARD="$i/{{bdd_shards}}" "$bin" >"$logs/$i.log" 2>&1 &
      pids+=($!)
    done
    status=0
    for i in "${!pids[@]}"; do
      if ! wait "${pids[$i]}"; then
        status=1
        echo "BDD shard $i/{{bdd_shards}} failed:"
        tail -80 "$logs/$i.log"
      fi
    done
    grep -h -E '^[0-9]+ (scenarios|steps)' "$logs"/*.log
    exit "$status"

[doc("Run only the scenarios of one stage.")]
bdd-stage STAGE:
    ONLY_STAGE={{STAGE}} cargo test --target {{default_host}} -p dali2rust-bdd --test bdd

[doc("Fail if a stage still has @wip scenarios.")]
check-stage-clean STAGE:
    @python3 scripts/verify_bdd_stages.py --stage {{STAGE}}

[doc("Format the workspace by hand; rustfmt is not a merge gate.")]
fmt:
    cargo fmt --all

clippy:
    cargo clippy --target {{default_host}} --all-targets {{host_crates}} -p dali2rust-bdd -- -D warnings -D clippy::allow_attributes_without_reason -D clippy::undocumented_unsafe_blocks

[doc("Advisory pedantic clippy over the host crates, minus the allowlist.")]
clippy-pedantic-advisory:
    bash scripts/run_clippy_pedantic_advisory.sh

[doc("Run every merge-gate verification script.")]
verify:
    bash scripts/verify_contracts_codegen.sh
    python3 scripts/verify_docs.py
    python3 scripts/verify_issue_ids.py
    bash scripts/verify_bdd_ids.sh
    bash scripts/verify_bdd_coverage.sh
    python3 scripts/verify_room_cases.py
    bash scripts/verify_bdd_layers.sh
    bash scripts/verify_no_bdd_production_hooks.sh
    bash scripts/verify_runtime_boundaries.sh
    bash scripts/verify_test_layers.sh
    bash scripts/verify_fixed_bus_guardrails.sh
    python3 scripts/verify_comments.py
    python3 scripts/verify_imports_at_module_level.py
    python3 scripts/verify_spawn_sites.py
    python3 scripts/verify_log_targets.py
    bash scripts/verify_web_assets.sh
    python3 scripts/verify_web_classes_styled.py
    python3 scripts/verify_design_vocabulary.py
    bash scripts/verify_ui_follows_design.sh
    bash scripts/verify_fn_length.sh
    python3 scripts/verify_fn_length_esp.py
    python3 scripts/verify_counter_surface.py
    python3 scripts/verify_ts_dto_mirror.py
    python3 scripts/verify_read_surface.py
    python3 scripts/verify_rest_docs.py
    python3 scripts/verify_outcome_names.py
    python3 -m unittest discover -s scripts -p 'test_*.py'

ci: clippy test bdd verify esp-check gear-sim-check button-fw-check

[doc("Maintainer sync state: the embedded UI bundle and the pushed design cards.")]
verify-release:
    bash scripts/verify_web_mirror_fresh.sh
    bash scripts/verify_design_system_pushed.sh

contracts-check:
    bash scripts/verify_contracts_codegen.sh

[doc("Type-check the firmware for the ESP32-P4 target; every unsafe block in its crates carries SAFETY.")]
esp-check:
    cargo clippy -p dali2rust-firmware --target {{p4_target}} -- -A clippy::all -D clippy::undocumented_unsafe_blocks

[doc("Type-check the gear emulator against the crates it shares.")]
gear-sim-check:
    cd tools/dali-gear-sim && cargo check --target {{p4_target}}

[doc("Build the gear emulator and check its interrupt reaches no flash.")]
gear-sim-isr-iram-check:
    cd tools/dali-gear-sim && cargo build
    python3 scripts/verify_dali_isr_iram.py --require-tools \
        tools/dali-gear-sim/target/{{p4_target}}/debug/dali-gear-sim

button_fw := "hardware/dali-button/v4b/firmware"
button_images := button_fw / "target/images"
button_target := "thumbv6m-none-eabi"

[doc("Test the DALI button's firmware, build its images and bootloader, and run clippy on them.")]
button-fw-check:
    sh {{button_fw}}/test.sh
    sh {{button_fw}}/build.sh {{button_images}} device
    sh {{button_fw}}/build.sh {{button_images}} device-nfc
    sh {{button_fw}}/build.sh {{button_images}} provision
    sh {{button_fw}}/build_boot.sh {{button_images}}
    for features in mcu mcu,nfc mcu,provision mcu,emulation; do \
        (cd {{button_fw}} && cargo clippy --locked --release --target {{button_target}} -Zbuild-std=core \
            --target-dir target --features "$features" --bins -- \
            -D warnings -D clippy::undocumented_unsafe_blocks) || exit 1; \
    done

p4_target := "riscv32imafc-esp-espidf"

[doc("Build the firmware image for the ESP32-P4.")]
p4-fw-build:
    cargo build -p dali2rust-firmware --bin dali2rust --target {{p4_target}}

[doc("Build the firmware and check the DALI PHY interrupt reaches no flash.")]
p4-isr-iram-check: p4-fw-build
    python3 scripts/verify_dali_isr_iram.py --require-tools target/{{p4_target}}/debug/dali2rust

p4-fw-flash PORT="/dev/cu.usbmodem5B901574541": p4-fw-build
    espflash flash --port {{PORT}} \
        --bootloader target/{{p4_target}}/debug/bootloader.bin \
        --partition-table partitions-p4.csv \
        target/{{p4_target}}/debug/dali2rust

hil-preflight:
    cd tools/hil && .venv/bin/python3 -m hil.cli preflight

hil-smoke:
    cd tools/hil && .venv/bin/python3 -m pytest -m smoke

hil-default:
    cd tools/hil && .venv/bin/python3 -m pytest

hil-slow:
    cd tools/hil && .venv/bin/python3 -m pytest -m slow

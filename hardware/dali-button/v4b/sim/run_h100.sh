#!/bin/sh
set -eu
platform=${1:?absolute path to STM32L071 Renode platform}
out=${2:?new absolute output directory}
case "$platform:$out" in /*:/*) ;; *) exit 2 ;; esac
test -f "$platform"
mkdir "$out"
cd "$(dirname "$0")"
sim=$PWD
py=${PYTHON:-python3}
export DB4B_JOBS=${DB4B_JOBS:-2}
"$py" -m unittest discover -v > "$out/tests.log" 2>&1
sh ../firmware/test.sh > "$out/host.log"
"$py" release_h100.py "$out/batch"
(
    cd "$out/batch/sim"
    "$py" run.py > "$out/run.log" || { test "$?" = 1 && test -s results.csv || exit 1; }
    for item in receiver_margin rx_sweep tx_guard tx_timer hotplug_guard contact_phase; do
        "$py" "$item.py" > "$out/$item.log"
    done
    "$py" h100_contact.py
    "$py" plug.py --idle --jobs "$DB4B_JOBS"
    "$py" h100_reply.py "$sim/../firmware/device_reply_edges.csv" "$out/reply_phases.csv" --phases
    "$py" h100_device_arm.py "$platform" "$out/device-trace"
    "$py" h100_reply.py "$sim/h100/uncorrected-pa1.csv" "$out/uncompensated.csv" --pa1
    "$py" h100_reply.py "$sim/../firmware/device_reply_edges.csv" "$out/compensated.csv"
)
"$py" release_h100.py "$out" --mode starts
"$py" h100_traffic.py "$out/schedule.csv" --jobs "$DB4B_JOBS"
"$py" h100_traffic.py "$out/minute.csv" --minute --jobs "$DB4B_JOBS"
"$py" h100_reserve.py "$out/reserve.csv" --jobs "$DB4B_JOBS"
"$py" h100_discharge.py "$out/discharge.csv"
"$py" h100_boot.py "$out/boot.csv"
"$py" h100_stream.py "$out/stream.csv"
"$py" h100_load.py "$out/active.csv"
"$py" pulse_review.py loop --variant H100 --jobs "$DB4B_JOBS" --out "$out/loop"
for profile in normal low; do
    "$py" arm_h100.py "$platform" "$out/arm2" --case "$profile" > "$out/arm-$profile.log"
done
(
    cd ../firmware
    for clock in 4194304 3788800; do
        "$py" load_emulate.py "$platform" --out "$out" --name "dali-$clock" --clock "$clock" --dali-only --trace
        "$py" load_measure.py "$out/dali-$clock" --clock "$clock" --out "$out/dali-$clock"
        "$py" "$sim/h100_load.py" "$out/dali-$clock/power.csv" "$out/dali-$clock" "$clock"
    done
    "$py" emulate_device.py "$platform" --edges "$out/device.csv" > "$out/device.log"
    "$py" emulate.py "$platform" --trace "$out/traces" > "$out/app.log"
    "$py" emulate_tx.py "$platform" --trace "$out/traces" > "$out/tx.log"
    "$py" cycle_budget.py "$out/traces" > "$out/cycles.log"
    "$py" load_emulate.py "$platform" --out "$out/load" --name nominal --trace
    "$py" load_measure.py "$out/load/nominal" --out "$out/load/report"
    "$py" load_emulate.py "$platform" --out "$out/load" --name margin-dali --mips 2 --dali-only
    "$py" load_emulate.py "$platform" --out "$out/load" --name after-provision --mips 2 --after-provision
    "$py" load_emulate.py "$platform" --out "$out/load" --name min-clock --clock 3788800 --trace
    "$py" load_measure.py "$out/load/min-clock" --clock 3788800 --out "$out/load/min-report"
    "$py" load_sweep.py "$platform" --out "$out/sweep"
)
for test in fault thermal fault-surge fault-surge-inert pulse extra receiver; do
    "$py" hvcheck.py "$test" > "$out/hvcheck-$test.csv"
done
"$py" hvcheck.py fault --warm > "$out/hvcheck-fault-warm.csv"
"$py" hvcheck.py recovery --seconds 60 --timeout 7200 --stream-raw --progress "$out/progress" > "$out/hvcheck-recovery.csv"
"$py" h100_gaps.py "$out"
"$py" release_h100.py "$out" --mode audit
if [ "${DB4B_NFC_OVERLAP:-0}" = 1 ]; then
    "$py" ../firmware/load_emulate.py "$platform" --out "$out/load" --name margin --mips 2
fi

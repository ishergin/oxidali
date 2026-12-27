# H100 with C3 at 15 nF

[Initial placement changes](moved.csv) · [H100-P1 placement changes](prototype.csv) · [Silkscreen index](../../checks/legends.csv) · [BOM](../../assembly/bom.csv) · [Native checks](../../checks/easyeda.json) · [Physical spacing](../../checks/verification.txt) · [Models by reference](positions.csv)

C3 is 15 nF X7R ±10 %, [FH 0603B153K500NT](https://jlcpcb.com/partdetail/C1596). The tables use the rail of the [fitted divider](../buck_h100.md), 3.353 V. The ARM replays and the legacy directory were computed at 3.329 V. C18 stays at 1 nF on the ADC divider. The [MAX16052 delay](https://www.analog.com/media/en/technical-documentation/data-sheets/max16052-max16053.pdf#page=2) is modeled as C3 × threshold / charging current. The 36.34–99.62 ms sensitivity range includes independent initial tolerance, temperature, threshold and charge current. The nominal delay is 60 ms. The converter soft start stays at 4 ms.

## H100-P1 bench prototype

The placement aligns R38–R43 and moves R8 and R9. All six resistor references now appear on top. The 114 unique component labels split into 38 on top and 76 on the back. All 72 nets pass continuity checks. The results below apply to the unchanged circuit and component values. This layout pass included regression tests and did not repeat the full electrical sweep or extract board parasitics.

## Findings

- [105 trials with C3 at 15 nF](start.csv) in a 683-case sensitivity sweep. No supervisor trip in the first 10 ms after enable. The weakest STORE valley was 4.812 V, 0.412 V above the modeled 4.400 V falling threshold in that row. These include phase, capacitance, load and timestep variations. The deliberately independent threshold extremes may be physically correlated. A forced immediate enable can still trip the supervisor. See [paired thresholds](paired.csv) and [switching cases](../buck_h100_corners.csv).
- [14 cold ngspice cases](cold.csv) using the electrical front end, behavioral regulator and averaged buck reached 3 V without another fall below 2.9 V through 840 ms. At 9.5 V, 88 µF and 0.8 mA rail load this took 345–347 ms idle and 449–455 ms receiving P3. [Waveform samples](wave.csv) use a 100 µs display interval. The 114.6 µF cycle model has different charging assumptions and predicts 424 and 570 ms for its nominal cases. [24 storage-only runs](boot.csv) span 343–639 ms.
- The [J1 screening](j1/start.csv) covers 30 and 50 µs source ramps. The [finer integration](j1/edge.csv) includes 10 µs ramps that exceed 3 mA. Input charging peaks precede the U2 delay. These tests do not bound live contact or certify compliance.
- [50 sustained traffic runs](traffic.csv) and [four extended runs](minute.csv) use the reduced energy model with 50% conversion efficiency. Non-stress traffic sustained 0.6–1.0 mA loads at 3V3. With 1.2 mA, all eight regular profiles fell below 3 V. At 1 mA, STORE can remain under 6 V despite a stable rail. TX eligibility depends on ADC error and the separate recovery gate. In [twelve supply cases](reserve.csv) STORE dips below the 6.0 V start threshold at loads of 1.0 mA and above with 50% efficiency and at 1.4 mA with 65% efficiency.
- [Part 105 traffic](query32.csv) uses 256 pairs of 32-bit queries and 8-bit answers at 9.5 V and 50% efficiency. Across both bit timings STORE stays above 6 V at 0.8 mA, dips to 5.965 V at 1.0 mA and the rail drops below 3 V within 0.61 s at 1.2 mA. These are imposed bus waveforms. The model does not check whether a local transmitter can produce each reply.
- [22 powered analog cases](analog/electrical.csv) and [66 fitted ADC readings by case and corner](analog/availability.csv) were checked separately. Fitted rows all admitted ordinary transmissions throughout the last 150 ms of these 880 ms cases. [Ripple](ripple.csv) and [load replay](power.csv) are separate experiments. Use the legacy directory only for the former divider.
- [ARM replay](arm/result.json) of the Rust firmware at 9.5 V, −20 °C and 0.8 mA converged in four passes. The button received `01A0` and sent `828002` with [44 PA1 edges](arm/edges.csv). Minimum interval margin was 8.43 µs. The [sampled transmit gate](arm/rearm.csv) reopened 14.95 ms after the last edge, with 1 ms sampling resolution. The records name the application image by its SHA-256, `image_sha256`. The scenario has one press without a mapped action, so the button puts no question to a controller.
- The same binary also converged in four passes at [16 V, 25 °C](arm/normal.json) and [9.5 V, −20 °C](arm/low.json) with the standard ADC model. The minimum interval margins were 12.36 and 8.41 µs.
- [Eight backward replies](arm/reply_arm.csv) using the test image returned the expected instance count of four. The simulated response gap was 8.38–8.87 ms. The smallest strict interval margin was 1.25 µs at 22.5 V and −20 °C. Only the first echo delay comes from the analog probe. Measure the intervals independently on the board, including clock and capture jitter.
- All [32 forced early tests](early.csv) met their edge check. [Write bursts](write.csv) include deliberately ungated cases. [Journal tests](save.csv) show that 8 of 16 stressed fitted-divider cases can defer a 6 V start beyond the 405 ms observation. The firmware policy remains unchanged.
- [Host tests](host.txt), [108 regression tests](tests.txt) and [five switching checks](switchtests.txt) passed. These results rely on engineering models. No board parasitic extraction, physical timing validation, EMC testing or qualification for a wiring fault was performed.

## Reproduction

Run from the simulation directory in the source checkout with the existing H100 toolchain and the Renode platform in the platform variable. See the switching model document for the 65 converter cases and independent replay.

```sh
out=$(mktemp -d)
mkdir "$out/j1"
python3 -c 'from release_h100 import start_checks, Path; import sys; start_checks(Path(sys.argv[1]))' "$out/j1"
python3 c315_start.py "$out/cold.csv"
python3 h100_c3.py "$out/start.csv"
python3 h100_boot.py "$out/boot.csv"
python3 h100_traffic.py "$out/traffic.csv"
python3 h100_traffic.py "$out/query32.csv" --query32
python3 h100_traffic.py "$out/minute.csv" --minute
python3 h100_reserve.py "$out/reserve.csv"
python3 tx95.py "$out/analog"
python3 tx95.py "$out/legacy" --legacy
python3 tx95_adc.py "$out/analog"
python3 tx95_adc.py "$out/legacy"
python3 tx95_ripple.py "$out"
python3 tx95_arm.py "$platform" "$out/arm"
python3 arm_h100.py "$platform" "$out/paired" --case normal
python3 arm_h100.py "$platform" "$out/paired" --case low
python3 tx95_power.py "$out/power.csv"
python3 tx95_write.py "$out/write.csv"
python3 tx95_policy.py "$out"
python3 -c 'from release_h100 import stage, Path; import sys; stage(Path(sys.argv[1]))' "$out/staged"
python3 "$out/staged/sim/h100_device_arm.py" "$platform" "$out/device-trace"
python3 "$out/staged/sim/tx95_early.py" "$out/early.csv"
python3 -m unittest discover -v
python3 -m unittest buck_h100_test
sh ../firmware/test.sh
```

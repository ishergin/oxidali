# DALI Button V4B · TBU-CA065-500-WH feasibility study

[Waveforms](scope.svg) · [Samples](traces.csv)

**Keep this option out of the board release.** A line-side AK3-class clamp can keep the modelled TBU voltage within 650 V in the tested differential surges. The 250 mA transmit path can exceed 4.5 V at high temperature. In the fast-driver corner the TBU may open while the local comparator still reports a valid transmission. Primary protection and the 3 mA startup target remain unresolved. This study does not change the H100 schematic, layout, BOM or firmware.

## Reproduction

Run from the parent sim directory with ngspice 47, Python with NumPy 2 and a C11 compiler. Use the V4B checkout containing the H100 decks and firmware. The two ac*.cir files are also self-contained ngspice batch inputs. Each runs a 60-second, 50 Hz exposure followed by a return to DALI and a fixed test frame. The two files carry D4, Q4 and Q5 of the [fitted parts](../parts/README.md). The tables of this folder were computed with a BZT52C10 of 0.5 W and BC847B. Long runs can take tens of minutes.

```sh
python3 -m unittest test_tbu
for task in edge probe fast critical frame alternatives tuning
do
    python3 tbu_tx.py "$task" > "tbu/$task.csv"
done
for task in pulse extra powered spread start
do
    python3 tbu_pulse.py "$task" > "tbu/$task.csv"
done
for task in bounds entry decay contact envelope reserve
do
    python3 "tbu_$task.py" > "tbu/$task.csv"
done
for task in short controls locked
do
    python3 tbu_fault.py "$task" > "tbu/$task.csv"
done
python3 tbu_trace.py
python3 tbu_chart.py
python3 tbu_study.py 230 > tbu/recovery.csv
python3 tbu_study.py 253 > tbu/recovery253.csv
python3 -m unittest test_tbu
```

## Reading the measurements

- The topology field describes differential shunt placement. The down case places RV1 on the load side. The mov case moves it to the line side. The ak case substitutes the TVS proxy. The fuse field represents resistance only. No fuse opening model is present.
- The corner field indexes linked_tx.CORNERS. It uses 0 for typical, 1 for slow, 2 for fast and 3 for the heavily loaded driver. The threshold field is the 25 °C reference current. The trip_a column applies the temperature multiplier. Durations over 500, 750 and 1000 mA in edge.csv use the same multiplier. The setup peak in reference.csv precedes the TX command.
- The 24-bit tests run the firmware's transmit plan at 4,194,304 Hz. They use the first simulated local echo for timing and verify the resulting schedule against the measured echoes. The plan_agrees field covers this check only. The low_errors and high_errors fields count bad line levels at half-bit centres. The rx_errors field checks the local comparator. A missing timing margin means no valid set of external transitions or an early scheduler rejection. The rejected_first_us field records a missed 64 µs window.
- In surge data the v_tbu field measures both device terminals. The input_a and fuse_i2t fields are upstream of the shunt. The load_a field is downstream. The e_path_mj field includes parallel paths, including the optional RC. The input current and channel voltage peaks are generally asynchronous.
- Short and controls use 100 ms exposures. The latter repeats the long-run solver settings. Reserve starts with 24 V on STORE and measures the wait for the firmware voltage threshold, independently of the scheduled frame. Entry refines the first 5 µs with enforced breakpoints. Decay removes the source without connecting a fresh supply. Envelope exercises an equivalent high-voltage load for 60 seconds. Its tj_est column assumes pads at the selected temperature. The recovery results use the full board model.
- The 0.15 Ω path, the trip dynamics and the AK3 capacitance sweep are assumptions. The TBU is a behavioural approximation. Pulse survivability, fuse selectivity, high-voltage spacing and automatic recovery need independent qualification.

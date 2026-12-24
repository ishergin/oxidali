# DB4B H100-P1 at 9.5 V — 100 Ω fitted, 68 Ω candidate

**Keep R47 at 100 Ω for the first measurements.** The optional 68 Ω part buys about 65 mV at STORE and increases stress on D10. The upstream F1 issue remains. The board, BOM, fitted deck and firmware thresholds are unchanged. The engineering hold remains in force.

## How much power does U4 need?

U4 sees STORE, typically near 6 V in this experiment. The [AP63200 datasheet, pp. 5–6](https://www.diodes.com/datasheet/download/AP63200-AP63201-AP63203-AP63205.pdf#page=5) gives 22 µA typical with feedback high, and typical efficiency curves at 12 and 24 V. The [evaluation board, p. 9](https://www.diodes.com/assets/Evaluation-Boards/AP63200WU-EVM-User-Guide.pdf#page=9) also uses 6.8 µH for 3.3 V at 12 V. Neither establishes a guaranteed efficiency at 6 V and sub-mA load. No physical measurements of this board are available here.

The [switching study](../buck_h100.md) used a fitted energy cost per packet. The [new run](fixed.csv) starts with a regulated output, waits at least 4 ms and integrates 20 complete PFM packets between zero-current intervals. It accounts for the change in stored output energy. The output includes the external load, 18 µA and the feedback divider. At 12 V and 1.5/3/6 mA the model gives 76.3/77.8/78.6% at 5 ns versus about 78.5/82/85% read from the graph. The 20 ns run gives 78.8/80.4/81.2%. The old calibration is not an independent validation. The discrepancy at 12 V cannot simply be added to the prediction at 6 V.

| External load at 3V3 | Nominal, 6 V | Higher losses | Lower losses |
|---|---:|---:|---:|
| 0.6 mA | 84.1% | 69.2% | 88.4% |
| 0.8 mA | 85.3% | 69.9% | 89.6% |
| 1.0 mA | 86.0% | 70.5% | 90.4% |
| 1.1 mA | 86.2% | 70.6% | 90.6% |
| 1.2 mA | 86.4% | 70.7% | 90.9% |
| 1.4 mA | 86.8% | 71.0% | 91.3% |

These are 5 ns simulations. Varying the step from 20 to 10, 5 and 2 ns gives 86.32, 85.62, 85.32 and 85.17% at 0.8 mA. Changing STORE from 5.8 to 6.2 V gives 85.77 to 84.71% at 5 ns. The loss variations combine 5.44/6.8/8.16 µH, 25/40/53 µF, 0.35/0.45/0.55 A peak and 2/1/0.5 times the modeled pulse overhead. The extremes are sensitivity examples. They do not bound temperature, lot, PCB or model uncertainty.

The [averaged regulator](../cross_review_power.inc) charges 22 µA separately. Its coefficient corresponds to `Pout / (Pin − VIN × 22 µA)`, column `eff_excl_iq` in fixed.csv. At 0.8 mA this is 88.8% nominal and 72.3% in the high-loss example. Use the total `eff` column for comparison with input measurements. In the traffic tables `eff` retains the historical **coefficient** convention for exact reproduction of the earlier sweep.

## Firmware and bus traffic

[Replay](replay.csv) uses the four recorded [firmware profiles](../clock_h100/README.md), the same current assumptions as [tx95_power.py](../tx95_power.py), 150 ms warm settling at 9.5 V then 205 ms of activity, 88 µF STORE and 10 ns integration. The switching model takes the recorded PA1 edges and a load for each millisecond. It uses the earlier replay's 333.4 µs peer half-bit stress waveform, step changes, and the 2.2 kΩ local driver only during local LOW. The programmed frame is unconditional. This experiment predicts voltage at its start and during its transmission, without running the ADC or arbitration loop. The replay efficiencies are window averages. Use the packet-aligned fixed run for efficiency estimates.

| R47 | At TX, four profiles | Minimum during TX | At TX with +0.2 mA | High-loss low clock with +0.2 mA at TX |
|---|---:|---:|---:|---:|
| 100 Ω | 6.198–6.206 V | 5.934 V | 6.179–6.185 V | 6.155 V |
| 68 Ω | 6.264–6.270 V | 6.003 V | 6.244–6.249 V | 6.218 V |

The [gate](../../../../../crates/dali2rust-button-link/src/store.rs) starts at 6.00 V and permits an ongoing frame down to 4.95 V. The [ADC sensitivity study](../precision_h100/analog/static.csv) puts the physical start threshold between 5.814 and 6.175 V. In the high-loss replay with extra load, the current board may therefore wait. STORE below 6 V during a frame or at one instant in a long receive stream does not by itself imply a missed transmission or a reset.

[256 consecutive 24-bit frames](minimum.csv), minimum 13.5 ms gap, 100 µs maximum step, 1.988 mA minimum charging hypothesis, 45 µA leakage, 3 V other losses plus R47 × charging current. Each cell is minimum STORE in V for 100 Ω / 68 Ω. A lost rail means 3V3 went below 3 V in the averaged model.

| Coefficient | 0.6 mA | 0.8 mA | 1.0 mA | 1.1 mA | 1.2 mA | 1.4 mA |
|---|---:|---:|---:|---:|---:|---:|
| 50% | 6.102 / 6.168 | 6.047 / 6.113 | 5.991 / 6.057 | 5.945 / 6.017 | both lost rail | both lost rail |
| 65% | 6.142 / 6.207 | 6.100 / 6.166 | 6.058 / 6.124 | 6.037 / 6.103 | 6.015 / 6.081 | 5.964 / 6.034 |
| 70% | 6.152 / 6.217 | 6.113 / 6.178 | 6.074 / 6.139 | 6.054 / 6.120 | 6.034 / 6.100 | 5.994 / 6.061 |
| 75% | 6.160 / 6.225 | 6.124 / 6.189 | 6.087 / 6.153 | 6.069 / 6.135 | 6.051 / 6.116 | 6.013 / 6.080 |
| 80% | 6.167 / 6.232 | 6.133 / 6.198 | 6.099 / 6.165 | 6.082 / 6.148 | 6.065 / 6.131 | 6.030 / 6.096 |
| 85% | 6.174 / 6.238 | 6.142 / 6.207 | 6.110 / 6.175 | 6.094 / 6.159 | 6.077 / 6.143 | 6.045 / 6.111 |

The [original twelve rows](../c315/reserve.csv) are reproduced with 100 Ω. At 68 Ω three dips clear the nominal start threshold. Both collapses remain. The grid represents selected stress points without probabilities. Avoid extrapolating the averaged model below dropout.

[256 Part 105 queries and 256 replies](query32.csv) impose 32-bit frames followed by 8-bit replies at 433.3 µs per half-bit. At 0.8 mA and the 85% coefficient the two minima are 6.133 and 6.198 V. At 1.4 mA and 75% they are 5.9986 and 6.0651 V. The 1.4 mV deficit of the fitted part is too small to resolve actual TX permission against ADC uncertainty. At 50% both versions lose the rail from 1.1 mA in this grid. These are imposed bus levels. They do not prove a local answer is sent on time.

## Protection and fault screens

The H68 experiment changes only the resistance in [the H100 model](../board_h100.inc). The 3.3 Ω NFR25H, 220 pF C1, BZT52H-B24, D1, D2, Q1 and Q2 remain. The qualification target is 1 kV at both source impedances. Maxima below are independent across rows. Measure the actual board before treating any margin as established.

| ±1 kV combination wave, 2 Ω | Fitted 100 Ω | Candidate 68 Ω |
|---|---:|---:|
| Max IN − CHARGE | 29.903 V | 31.057 V |
| Peak magnitude of D10 current | 114.5 mA | 151.0 mA |
| Peak magnitude of D10 power | 3.38 W | 4.63 W |
| Peak R47 power | 1.36 W | 1.59 W |
| Peak F1 current | 51.19 A | 51.19 A |
| Largest F1 pulse ratio | 28.98 | 28.98 |

- [Fitted](../f1/surge.csv) and [candidate](surge.csv) share 24 cases with both polarities, −20/25/85 °C, 387/473 V MOV values, 2/42 Ω, Q1 inert and 10 ns maximum step. For 42 Ω the branch peak goes from 29.425 to 30.434 V. The worst F1 ratio is 0.962 with nominal F1. Another 12 candidate cases use the older generator with 5 ns steps. Including that generator, peak IN − CHARGE is 31.60 V, Q2 VDS 828.5 V, D1 current 5.93 A and bridge current 6.03 A.
- [32 variations](corners.csv) at 85 °C include 67.32 Ω with the low and soft D10 models, 68 Ω and 68.68 Ω, both signs and generators. At 1 kV / 2 Ω peak IN − CHARGE is 34.17 V. Peak D10 current is 0.215 A, power 6.10 W and energy 0.537 µJ. R47 reaches 3.17 W and 0.157 µJ. D2 reaches 0.217 A in these rows. The nonlinear D10 behavior at such currents is extrapolated from low-current data. These are selected corners, not a statistical confidence interval.
- [24 extreme 4 kV runs](extremes.csv) include both Q1 states at −20/27/85 °C, through 42 Ω. The worst Q2 VDS reaches 941.7 V, over the 885 V project screen. At −20 °C the avalanche approximation reaches 4.63 mJ. D10 energy reaches 23.42 µJ. The separate component variations reach 35.48 V on IN − CHARGE at 4 kV. This overtest cannot establish immunity.
- [Six line connections](line.csv) use both polarities at 253 V, 85 °C, cold, idle and transmitting. In the first 120 µs the largest input current is 7.66 A, the largest IN − CHARGE is 12.57 V and D2 sees up to 12.64 V in reverse.

### Interpreting the component limits

- The [Vishay NFR25H chart, p. 6](https://www.vishay.com/docs/28737/nfr25.pdf#page=6) is a repetitive pulse chart. The project compares peak power at equivalent width (integrated energy divided by peak power) to its upper curve. A ratio above one is a reason to hold qualification. It does not predict an exact single-pulse opening time. R47 sits after the MOV path and cannot address this risk.
- The [BZT52H-B24 limits, pp. 4, 6 and 8](https://assets.nexperia.com/documents/data-sheet/BZT52H_SER.pdf#page=4) specify 1.25 A and 40 W for a single 100 µs square pulse starting at 25 °C. This is a reference only for the 85 °C and repetitive tests. The [CRCW1206-HP chart](https://www.vishay.com/docs/20043/crcwhpe3.pdf#page=5) separates single pulses and trains. Do not extrapolate a pulse curve below its time axis. The [D2 reverse limit](https://assets.nexperia.com/documents/data-sheet/PMEG4010CEH.pdf#page=2) is 40 V.
- The [LT3092 limits](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=2) apply to IN−OUT and IN−SET (±40 V), SET−OUT (±10 V) and SET current (±15 mA). IN−CHARGE is only a branch measurement. The [probe model](../r47_faults.py) splits simulated regulator current in the nominal 10 µA / Iset ratio into replicated 24.9 kΩ SET and 120 Ω OUT networks referenced to CHARGE. It independently sweeps assumed coupling from IN to each pin at 0, 1 and 5 pF on isolated copies. The probe cannot establish the actual internal clamp characteristic, dynamic regulation or SET pin current. R1 current does not certify the SET limit.

### Fault isolation

The [single-fault runs](faults.csv) change one element per row. A short is 20 mΩ and an open is 1 GΩ. The 230/253 V crest tests cover the first 10 µs only. With Q2 short at 253 V the input reaches about 68 A and F1 absorbs about 135 mJ within that window for either R47. The D10 peak magnitude changes from 6.10 to 8.55 W. Do not infer interruption, self-recovery or sustained fault survival.

With +1 kV through 2 Ω at +85 °C and 2 ns maximum step, opening D10 raises IN − CHARGE from 29.87 to 41.34 V for 100 Ω and from 31.01 to 41.44 V for 68 Ω. Shorting R47 gives 40.72 V. With D10 short the input can bypass the current regulator and R47 reaches 16.6 or 24.1 W in the transient. An open R47 removes normal charging. At F1 +5% and MOV 387 V, F1 pulse ratios reach 29.15 at 2 Ω and 1.004 at 42 Ω for both versions. The latter is too close to call a pass given graph and circuit uncertainty.

The raw 1 and 5 pF columns in faults.csv deliberately omit the internal transient path. They illustrate the error of treating SET as an isolated high-impedance node. Use [the focused runs](pins.csv) for a sensitivity check including the protection described in [LT3092 note 6 and p. 15](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=4). They approximate the two polarities by a 0.65 V knee followed by 1 kΩ, record cross-pin current and refine the first 3 µs of surge or 1.8 µs of the EFT edge to 0.2 and 0.05 ns. This is a probe of the leading edge. The full-duration branch and energy runs are separate.

At 0.05 ns the following maxima are taken over both polarities on the prebiased EFT edge with an intact clamp. The coupling is hypothetical. The 0 pF column reports the larger of IN−SET and IN−OUT, the coupled columns report the peak absolute SET−OUT.

| Branch | No coupling, V | 1 pF, V | 5 pF, V | 5 pF cross-current, mA |
|---|---:|---:|---:|---:|
| 100 Ω | 30.87 | 6.23 | 15.21 | 14.56 |
| 68 Ω | 32.38 | 6.48 | 15.62 | 14.97 |
| 67.32 Ω, soft D10 | 35.54 | 6.36 | 16.62 | 15.97 |

At 5 pF both nominal variants cross the 10 V differential limit on the fast edge. The soft D10 example also crosses the 15 mA reference for cross-pin current. Refining 0.2 ns to 0.05 ns shifts the largest 5 pF differential from 16.59 to 16.62 V. For the combination surge, the largest 5 pF differential across the intact rows at 0.05 ns is only 7.02 V. Neither the assumed coupling nor the diode response has been measured. Verify pin-to-pin voltages and current with characterized probe loading and an extracted or supplier model. A branch measurement alone cannot clear this risk.

The [Q2 slope check](slope.csv) uses the Infineon P7 L1 library, 200/50/25 ps maximum step, Gear and trapezoidal solvers. At +25 °C and 25 ps, package rises peak at 75.3 V/ns averaged over 1 ns, while adjacent samples give 127.7 and 104.0 V/ns. The [Infineon limit](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf#page=3) is 100 V/ns for the 0–400 V range. The two solver results differ and the raw slopes cross that level. Verify on hardware. The fitted circuit already has [similar sensitivity](../pulses/slope.csv).

### Extended protection matrix

The 68 Ω comparison repeats the case keys in the [H100 high-voltage review](../hvcheck.md). The 164 rows cover [cold faults](hv-cold.csv), [warm faults](hv-warm.csv), [additional failures](hv-extra.csv), prebiased surges with the Q1 channel [active](hv-surge.csv) or [inert](hv-inert.csv), [thermal estimates](hv-thermal.csv), [receiver clamp current](hv-receiver.csv) and [pulse sensitivity](hv-pulse.csv). These are electrical and thermal screening results. The fault models do not remove parts as they fail. Later peaks and integrated energy cannot predict what would survive on a physical board.

| 253 V crest, 85 °C, Q2 shorted, first 120 µs | 100 Ω | 68 Ω |
|---|---:|---:|
| Nominal D10, peak IN − CHARGE | 35.846 V | 38.865 V |
| Nominal D10, peak current | 0.302 A | 0.400 A |
| Nominal D10, integrated absolute power | 1.197 mJ | 1.714 mJ |
| Nominal R47, dissipated energy | 1.006 mJ | 1.194 mJ |
| Softer D10, IN − CHARGE | 41.490 V | 45.249 V |
| Softer D10, estimated IN − OUT at 0 pF | 41.241 V | 45.000 V |
| Softer D10, time IN − CHARGE exceeds 40 V | 106.16 µs | 108.70 µs |

The [42 Q2 short-circuit runs](shorted.csv) use both signs at −20/25/85 °C and a 10 ns step, with 2 ns repeats at the positive 85 °C crest. The soft model uses R47 at −1%, a 24.5 V knee at 5 mA and a 60 Ω slope, twice the low-current datasheet limit as a sensitivity assumption. The low model uses 23.5 V and 12 Ω at −1%. High-current behavior is unknown. The fault screen does not support reducing R47 on the basis of the intact branch voltage alone. Even the fitted version needs independent fault protection.

The worst D5-open thermal estimate is beyond the Q2 junction limit. With RV1 open the Q2 voltage reaches about 992 V in the cold fault screen. With RV1 short the estimated F1 current reaches 93.73 A. The receiver exercise with an assumed clamp reaches 2.96 mA under R10 short and the prebiased 4 kV pulse. The upstream failure paths and the other holds in the H100 review remain open.

### Fast burst, J1 and TX

All 30 peaks and half-amplitude points now follow the selected EFT polarity. The earlier negative waveform crossed to +500 V after each −1000 V peak. The recomputed negative rows in [narrow](../pulses/narrow.csv), [corners](../pulses/corners.csv), [extra](../pulses/extra.csv) and [light](../pulses/light.csv) use the signed generator. In the 85 °C, 50 Ω, 1 ns run, correcting the negative tail changes nominal IN − CHARGE from 30.42 to 30.91 V at 100 Ω and from 31.68 to 32.33 V at 68 Ω. The positive peaks remain 31.04 and 32.52 V. The [68 Ω run](eft.csv) with a softer D10 model peaks at 35.63 V. The largest D10 and R47 energies over these bursts are 0.119 and 0.039 µJ. The model does not establish a repetitive thermal limit.

The [fine-step J1 runs](fine.csv) with nominal 68 Ω yield up to 5.224, 2.936 and 2.458 mA for 10, 30 and 50 µs supply ramps at 22.5 V. At the lower resistance and low D10 corner the 10 µs peak is 5.225 mA. The design budget is 3 mA. The [nine TX cases](tx.csv) span 9.5/16/22.5 V and −20/25/85 °C. Maximum settled LOW is 3.045 V both here and in the [100 Ω reference](../f1/tx.csv) for 3.3 Ω F1. R47 sits outside the TX pull-down path.

The [72 start cases](start.csv) with 30/50 µs ramps cover cold and warm states, both polarities, three temperatures and 9.5/16/22.5 V at 30 µs. The 50 µs and low-D10 variations use 22.5 V. The largest J1 current is 2.946 mA. Keep the faster edge above as a separate open issue.

### Line exposure and return to DALI

The [temperature and timestep cross-check](exposure.csv) uses the same supply and device models for both resistances. In the cold 230 V run the 1 s peak STORE is 6.045 V at both 60 and 30 µs maximum step for either part. At 3 s the peaks are 6.381 and 6.394 V. Additional 1 s exposures use 253 V with 387 V MOV at +85 °C and 230 V with 473 V MOV at −20 °C. The room-temperature comparison below uses the nominal MOV and the original recovery deck with 0.6 mA additional 3V3 load.

| Line connection, then DALI | Exposure | Peak STORE, 100 Ω | Peak STORE, 68 Ω |
|---|---:|---:|---:|
| Cold, 230 V → 16 V | 1 s | 6.04546 V | 6.04535 V |
| Cold, 230 V → 16 V | 60 s | 23.3132 V | 23.3133 V |
| Warm, 253 V → 10 V | 1 s | 17.0163 V | 17.0177 V |
| Warm, 253 V → 10 V | 60 s | 23.3643 V | 23.3644 V |

The paired [cold reference](reference-cold.csv), [warm reference](reference-warm.csv), [short exposures](recovery1.csv) and [minute exposures](recovery.csv) all reach 3.313 V and 4.816 V after return, with zero incorrect samples in the forced frame. The [archived 100 Ω result](../pulses/h60.csv) of 5.719 V peak STORE at 230 V did not reproduce. The current paired runs show essentially equal peaks. Do not attribute the historical difference to R47. The frame at +0.95 s is injected into the analog model regardless of the firmware interlock.

[Residual-charge checks](residual.csv) separately initialize an already powered device with 23.3133 V on STORE, then restore 16 V DALI at 27 °C. With either part the nominal 21 V threshold is crossed after 0.746 s at 88 µF or 1.085 s at 128 µF. At 0.95 s the two voltages are 20.403 and 21.270 V. Capacitance and ADC error can therefore delay a real frame beyond the forced test. The −20 and +85 °C examples use initial levels from [historical fitted-board cases](../hvcheck-recovery.csv) to isolate the discharge path. They do not assert that the 68 Ω board attains those same peaks during a minute at those temperatures.

## Prototype measurements

1. With the debugger disconnected, log STORE, 3V3 and the two corresponding currents over the same interval at the converter terminals. Include the whole switching cycle and sample fast enough to capture PFM current peaks. Use equal initial and final capacitor energy or account for its change. Compute the ratio of integrated output and input power. The J1 current includes the charger and unrelated paths.
2. Characterize 5.8, 6.0 and 6.2 V at U4, for the six loads in the table. At 9.5 V on the bus, repeat with captured key activity, 24-bit traffic and 32-bit requests. Log ADC codes, the decision to start, actual delay, minimum rail and any reset. A nominal 6.0 V threshold and the minimum of a long waveform alone are insufficient to predict admission.
3. Resolve the F1 pulse issue before qualification. Have an appropriately equipped lab characterize the actual LT3092 pin pairs, D10 current, Q2 edge and recovery. The model is neither a safety certification nor authorization for a live mains test.

## Reproduction

Run from `hardware/dali-button/v4b/sim` with Python 3, NumPy 2, clang++ with C++17 and ngspice 47. The Q2 slope runs require the [Infineon library](https://www.infineon.com/assets/row/public/documents/24/50/infineon-power-coolmos-p7-mosfet-950v-spice-simulationmodels-en.zip) in the ignored vendor directory. The fetcher verifies the archive digest. Use a separate output directory for new runs. The full line exposure is slow.

```sh
export OPENBLAS_NUM_THREADS=1
dest=$(mktemp -d)
python3 vendor.py ipd95r1k2p7
python3 r47_power.py "$dest" fixed replay minimum query32
python3 r47_protection.py "$dest" surge corners extremes eft line
python3 r47_protection.py "$dest" faults shorted pins slope tx start fine
python3 r47_protection.py "$dest" hv-cold hv-warm hv-extra hv-receiver hv-thermal
python3 r47_protection.py "$dest" hv-surge hv-inert hv-pulse residual exposure
python3 r47_protection.py "$dest" recovery1 recovery reference-cold reference-warm
python3 -m unittest test_r47 test_pulse_review test_h100_reserve buck_h100_test
```

Tests read the checked-in tables. Compare regenerated files by their case keys and numeric fields. The original comparison tables can be rebuilt from the [F1 commands](../f1/report.md) and [pulse commands](../pulses/README.md).

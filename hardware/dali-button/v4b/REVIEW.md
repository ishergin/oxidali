# DB4B review: proposals and open points

This file lists what the independent reviews of the schematic, the board, the simulations and the firmware settled and what they leave open. Each entry names its evidence.

## Decided

- **Surge level.** The board is to be qualified at 1 kV, through 42 Ω and 2 Ω as distinct tests. 4 kV is not a requirement: its rows in the simulation tables show only where the parts reach their limits. The [F1 pulse curve](https://www.vishay.com/docs/28737/nfr25.pdf) and resistor string pulse ratings require separate review. RV1 is downstream of F1.
- **LDO variant.** U3, C4 and C5 are gone on purpose; the board has one supply variant.
- **R37.** 47 kΩ reduces the sensitivity of Q4 and Q5 to hot leakage. Verify false trips at 22.5 V.
- **Q3–Q5.** All three are the onsemi MMBT2222ALT1G. Its data sheet guarantees a collector–base leakage of 10 nA at 25 °C and 10 µA at 125 °C, both at 60 V, and a gain of 35 at 0.1 mA, and shows about 0.64 V of VBE at 1 mA. A replacement needs all three: with a lower VBE or more leakage the detector can open Q2 on a hot board at a 22.5 V bus. Compare Q3 channel interruption at the installed R28 value in [the protection study](sim/protection_study.md).
- **R29–R31.** 3 × 220 kΩ, HV05W8F2203T5E (LCSC C50670358), each stays inside 400 V. At a 9.5 V bus and 85 °C about 2.4 V is left across the string. In TX at 9.5 V, 85 °C and 250 mA, with STORE at the 7.42 V it settles to on that bus, [devices.csv](sim/devices.csv) gives Q2 VGS 5.82 V with typical Q3–Q5 leakage, 5.65 V with D4, the Q2 gate and IDSS at their limits, 4.83 V with Q3–Q5 at the 10 nA limit and 4.67 V with every leakage at its limit, RDS(on) 1.30–1.35 Ω and a bus low of 2.90–2.92 V against 4.5 V. Collector–base leakage of Q3–Q5 above 23.5 nA at 25 °C (1.50 µA at 85 °C) holds the gate off and TX stops. The model doubles the leakage every 10 K, so its 10 nA limit is 0.64 µA at 85 °C, 2.3 times below that; the 125 °C limit scaled back the same way gives 0.63 µA. On a copy of the model that is not in the tables, with the weak Q2 of run.py (threshold 3.5 V, RDS(on) factor 1.92, `isat` 5.2) and every other leakage at its limit, TX stops between 17 and 19 nA (1.09–1.22 µA at 85 °C), 1.7 times above the limit. The string buys this leakage margin and almost nothing during a frame: on copies of the model that are not in the tables and use a BC847B in Q4 and Q5 the frame `vgs_min` of run.py is 4.78–5.35 V with 990 kΩ and 4.88–5.37 V with 660 kΩ, both with 2.2 nF at DETB. It charges the gate faster, and that has four costs. The peak J1 current between 1 and 70 ms after a start rises by about 0.16 mA, and in the [current budget](sim/current_budget.csv) the two 50 µs cases at 22.5 V and 85 °C reach 3.05 mA. A charged board connected to 253 V peaks at 3.59 A and 356 V in Q2 ([residual.csv](sim/residual.csv)), above the 3 A that run.py holds Q2 to, where the 990 kΩ copy gives 1.19 A; the average Q2 power in that table is below 0.1 mW. A cold board connected to 230 V at the crest at 85 °C conducts 0.70 A, where the 990 kΩ copy conducts nothing. A cold board brings up its 3.3 V rail during a 1 s mains misconnection ([fault_review.md](sim/fault_review.md)). On starved feeders, four more 8-bit cases of [plug_reserve.csv](sim/plug_reserve.csv) lose the frame at the 6.5 V threshold, and the sparse-feeder margin of [plug_frames.csv](sim/plug_frames.csv) is 0.24 µs; the cause of these two is not isolated.
- **U2 thresholds.** Nominal STORE thresholds are 5.67 V up and 4.27 V down. The [switching model](sim/buck_h100.md) supersedes the averaged startup reserve. C3 now holds enable for about 60 ms. [All 105 fitted C3 startup trials](sim/c315/README.md) sustained RUN. Forcing early enable still triggers a restart with weak storage and pessimistic switching losses. Check C3 under bias and partial discharge on hardware.
- **STORE ADC.** R14 and R15 are now 470 kΩ and 47 kΩ. The source resistance is 42.7 kΩ. See the [9.5 V replay and C3 study](sim/precision_h100/README.md) for residual error, startup limits and assembly choices.
- **C36.** 2.2 nF C0G between DETB and BRM. It shunts D5 edge coupling, but also delays an overvoltage trip. Check both ordinary traffic and crest connection.
- **Y1, C39, C40.** Epson Q13FC13500002 (C48615), 7 pF load and 70 kΩ, with 10 pF load capacitors. Its critical transconductance is 0.76 µA/V, and the firmware drives the LSE at the medium-high level (1.7 µA/V), a margin above 2. The 12.5 pF crystal needs 2.16 µA/V and starts only at the highest level (2.7 µA/V). Recompute the load capacitors for the measured stray capacitance.
- **D1 stays SMAJ28CA.** SMAJ24CA clamps lower (38.9 V at 10.3 A against 45.4 V at 8.8 A), but its 26.7–29.5 V breakdown overlaps the 26.81–30.58 V slow trip window of the detector, so a slow over-voltage reaches D1 before Q2 opens. On copies of the model that are not in the tables, SMAJ24CA at 26.7 V with the detector at its high tolerance conducts 0.50 A and 13.8 W on the slow ramp and 49 mA and 1.3 W with the bus held at 29 V; with the typical detector, 73 mA and 2.0 W. SMAJ28CA breaks down at 31.1 V or more at 25 °C, and at about 29.7 V at −20 °C. It sees the rectified voltage, at most 29.64 V in the slow over-voltage cases of [run.py](sim/parts/results.csv), and carries under 0.06 mA there. The [trip over temperature](sim/parts/README.md#slow-over-voltage-trip) keeps the same order except in stacked corners at −20 °C, where D1 conducts milliamperes before the trip. A lower D5 leaves no room above the 22.5 V bus with hot leakage. The limit of U1 stays open below.
- **TX start level.** The firmware starts a frame at a STORE of 6.0 V or more and stops below 4.95 V ([store.rs](../../../crates/dali2rust-button-link/src/store.rs)), so the 4.9 V rows of [linked_tx](sim/linked_tx.csv) are below every level at which it transmits; one of them, the heavy corner at 85 °C, loses RUN during the frame.

## Open points that need a measurement

- **U1 input.** H100 is now fitted. R47 feeds pins 7 and 8 and D10 returns to CHARGE. See [simulation and limitations](sim/f1/report.md). Confirm LT3092 terminal voltages, pulse energy and recovery on the assembled prototype.
- **Q2 cutoff.** With R28 = 1 Ω, −20 °C, precharged STORE and Q1 driven at the positive crest, the fitted model gives about 6.64 A peak channel current and 627 V peak VDS. The vendor model gives 7.79 A through the channel, 9.46 A at the port and 654 V peak VDS. These peaks need not coincide. Exclude any rows explicitly labelled legacy. The difference between channel and port matters for pulse energy.
- **Over-voltage detector at a 22.5 V bus.** The leakage of D5 follows a fitted temperature law that is an assumption, because the BZT52 datasheet gives no hot limit (0.14 µA at 20 V and 25 °C, 4.1 µA at 85 °C). With R37 = 47 kΩ it does not hold Q2 off: the gate stays at 8.76 V or more in [devices.csv](sim/devices.csv), and at 8.16 V with Q3–Q5 at their leakage limit. With 80 mV less VBE as well, a copy of the model that is not in the tables gives 7.38 V, where 5.5 V is the screening limit. The model leaks less than ordinary doubling every 10 K would: at twice its D5 leakage and Q3–Q5 at 10 nA the gate falls to 5.67 V, or to 0.57 V with VBE as low as the figures of the data sheet, and [Q2 opens](sim/parts/README.md#false-trip). Measure DETB at 22.5 V from −20 to 85 °C.
- **LT3092 stability.** The earlier sensitivity study assumed 2.2 nF on C1. With 220 pF, D1, Q1, BR1 and board parasitics can still dominate the effective capacitance. Repeat the input stability measurement with cable inductance and realistic source impedance.
- **Q2 gate in TX.** Five open-loop cases give 4.87–5.43 V against the 5.5 V screening target. They are among the [23 failed checks](sim/parts/holds.csv) of the fitted board. The model does not establish hot on-resistance at these gate levels.
- **J1 current.** The [fitted ramp study](sim/current_budget.csv) has 48 controlled starts below 3 mA, but a 10 µs edge can exceed it. C1 is now 220 pF. See the [step-size study](sim/ramp_profile.csv) and the [faster contact model](sim/contact_current.csv).
- **TX timing.** Retain a 6.0 V start gate. The [filter sweep](sim/tx_guard.csv) passes all 52 allowed starts with a minimum 1.807 µs margin, 1.808 µs [on the fitted deck](sim/parts/tx_guard.csv). Two of eight forced starts below the gate miss the limit. Check actual supply sag, timer jitter and interrupt delays.
- **STORE at 9.5 V.** In the [twelve stress cases](sim/c315/reserve.csv), three dips can delay a start and two collapse 3V3. The [AP63200 and R47 comparison](sim/r47/README.md) keeps 100 Ω fitted. Measure input and output power and check the ADC at actual TX starts. In the prior low_bus sweep, 24 of 36 initial STORE levels clear 7.2 V and 12 of the lower ADC estimates do. Firmware can leave recharge after a fresh admissible sample. 250 ms is a timeout.
- **L1.** [Sunlord SWPA3015S6R8MT, p. 5](https://datasheet.lcsc.com/datasheet/pdf/dc27f0913034a1bfb18554ababd47a88.pdf#page=5) lists 0.85 A for both saturation and RMS current. Check inrush and light-load switching on the assembled board.

## Board

- The project file carries no net class and no high-voltage rule. After an edit in the editor only `checks/verify.py` and `checks/copper.py` show a lost spacing; the native DRC stays green.
- The pads of J2 are 0.22 mm from C9, 0.29 mm from C6 and 0.35 mm from C34, and STORE is next to NRST. Solder the header only if needed and from the bottom, or use probes.
- The library footprint of Q2 puts tab and leads further apart than the package drawing. A nominal lead has 0.19 mm of land behind its heel; the shortest package can end 0.65 mm past it. Check a sample and the placement preview, because the footprint origin is not the centre of the package.
- The copper checks measure copper against pads. Of the through-hole bodies they cover F1 and RV1, the height of F1 over foreign pads, and the room of C2 at the largest can its data sheet allows, 6.8 mm. That can passes 0.09 mm from the largest D7, 0.29 mm from the pads of R42 and 1.82 mm in plan from F1, so its insulation is left to the [assembly instructions](assembly/README.md#mechanical-review).
- The narrowest solder mask web between different nets is 0.1035 mm, at C38.2 and C37.2 next to D9. JLCPCB lists 0.10 mm.
- The 1.0 mm spacing inside the dividers has no reserve: the pads of each HV0805 resistor are 1.00 mm apart, as its manufacturer recommends, and etching can take a few hundredths of that.

## Firmware

The [firmware tests](firmware/README.md) exercise reference expiry across wrap, a silently lost edge, quantized receive windows and master recovery. Read the [coupled timing and power results](sim/loopback.csv) separately from the Renode runs. The timer model has no physical analog jitter. Neither replay establishes IEC conformance.

### Button and controller on one line

| Failure mode | Behaviour exercised by the regression tests |
| --- | --- |
| Two queued presses share a controller decision | [Each press gets its own decision](../../../crates/dali2rust-button-core/src/replacement.rs). A hold or turn keeps one decision across repeats. |
| One lost reply makes the controller and the button both act | [Two clear answer windows in a row](../../../crates/dali2rust-button-sim/tests/transactions.rs) start the local action. A window taken by a foreign 16-, 24- or 32-bit frame is asked again. Two replies lost one after the other still make both act. |
| A Part 105 query leaves a configuration pair open, or an old restart command pairs after timer wrap | [The core](../../../crates/dali2rust-button-core/src/core.rs) interrupts the pair even on a query it answers. Timer ticks expire the first frame of a pair. |
| A different button inherits the address and settings generation | [The controller](../../../crates/dali2rust-dali-runtime/tests/db4b_settings_write.rs) checks the known serial on every reading a person asks for, when a background reading finds a changed record, and before a settings or key write. In a background reading an unchanged header costs eight reads and does not prove identity. A mismatch triggers identification and rejects the edit. |
| Simulated power loss leaves the watchdog running or the caller waiting forever | [Transactions](../../../crates/dali2rust-button-sim/tests/transactions.rs) cover cold plug, watchdog shutdown and a stuck line. The [monitor](../../../crates/dali2rust-button-sim/src/line.rs) discards oversized captures without decoding them. |

The [controller scenarios](../../../tests/dali2rust-bdd/features/button/controller.feature) use the button firmware logic and the controller through its API. The [analog replay](sim/c315/README.md) separately couples the compiled ARM image to the simulated transceiver and supply.

## Second review

Four independent passes over the schematic, the board, the simulations and the firmware found no wrong connection, value or pin that stops a bench prototype.

### Settled

| Part | Finding | Settled by |
| --- | --- | --- |
| F1 | Its live end cap stands beside pad R41.1 of the other DA wire, and only height separates them | Underside at least 3.3 mm above the board, in the [assembly instructions](assembly/README.md#mechanical-review). `standoff()` in `checks/verify.py` derives the height from the layout and fails when 3.3 mm is not enough |
| `checks/deck.py` | A bridged divider, swapped digital pins or a wrong peripheral value could pass | It compares 92 positions against the models and the remaining 35 against interface pin assignments and population values. `checks/test_deck.py` injects wiring and value errors |
| `sim/h100_traffic.py` | An unknown profile silently produced 24-bit traffic | `--query32` exercises the Part 105 feature query and its 8-bit reply. Unknown profiles fail |
| C26, C27 | With 100 nF an encoder stops counting at 1.45–3.5 turns per second | 10 nF (C15195) in the [encoder variant](assembly/README.md#encoder-variant) |
| Brownout | Without `BOR_LEV` the controller runs below its minimum supply on every bus loss | A [production step](assembly/README.md#programming). The firmware reports the level and does not set it |
| 9.5 V supply | No check compared STORE with the start level of the firmware | `sim/h100_reserve.py` and its [table](sim/c315/reserve.csv) |
| Q2 lands | A nominal package had no heel fillet | Lead lands 2.4 mm long, 0.19 mm of land behind a nominal heel, 2.79 mm to the tab |
| J1 | 1.30 mm holes did not take solid 1.5 mm² wire | 1.6 mm holes, ring 0.325 mm |
| Copper | A STORE stub, narrow entries at U6.1 and U9.8, a double SW segment, 2.51 mm from R36.2 to RUN | Corrected. The [export audit](checks/fabrication.txt) reports no finding |
| C2, J2, outline | The can beside the RXB divider, a header that can be reversed, copper 0.32 mm from the edge | [Assembly instructions](assembly/README.md#mechanical-review) |
| Emulator | No input filter, no EEPROM locks, no program time | The capture follows the pad by the filter time, and the EEPROM has its locks, times and errors ([firmware](firmware/README.md)) |

`sim/run.py` keeps its limits on RECT and its 1.2 and 2.7 V corners of Q1. They are stricter than the fitted parts, and the [simulation report](sim/README.md) says by how much.

### Open

| Part | Finding | Closed by |
| --- | --- | --- |
| Key inputs | A DA wire connected to a KEY terminal by mistake puts the bus voltage, about 22 V, through 1 kΩ on a pin rated for 7.3 V. The DA terminals take that voltage by design | A low-leakage 5 V clamp behind the resistors in the next board revision. Until then a warning in the assembly instructions |
| 9.5 V supply | Three potential TX delays and two rail collapses in twelve stress cases | A measurement of the load and of the light-load efficiency |

The fitted parts fail [the same 23 checks](sim/parts/holds.csv) as the earlier H100 run. In that run all 23 reproduce within 0.1 %, and none changes its verdict at a five times smaller step. Two of them are the voltage of Q2 at 4 kV, which is not a requirement. The others are project limits or open-loop cases that the firmware corrects.

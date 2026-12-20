# DALI Button V4B · 38 × 38 mm simulation

[Offline viewer](scope.html) · [Eight coupled runs](loopback.csv) · [Project and assembly](../README.md)

The main population uses AP63200, R2 = 120 Ω ±1%, R28 = 1 Ω, C2 = 100 µF / 35 V and MDD ABS10. The 3 mA target applies to whole-board consumption at J1. Q1 also sinks line current during a dominant transmission. Budget this separately from powering the electronics.

**Engineering hold.** Of 48 controlled-ramp cases, six at 30 µs and 22.5 V and two at 50 µs, 22.5 V and 85 °C exceed the target, and fast connection exceeds it. The intact circuit recovers in the 230 V model. Thermal survival, insulation, single-fault safety and IEC compliance require independent evidence.

## Viewing results on macOS

Open [scope.html](scope.html) in a modern browser. It works offline. Drag across the plot to zoom, double-click to reset, and hover for values. Each analog trace scales to the visible interval. The display is simplified and measurements use the original time series.

- **Two masters → TX + retry** shows PA1 releasing the line while the other master finishes. The local event follows on the right. Select a marker below the plot to jump to a state change or decoded frame.
- **Power → Startup** shows STORE, U5, RUN, the regulated rail and the ADC. **Button** shows bounce and K1 filtering.
- **Transceiver → First edge** follows PA1 through U6 and Q1, the bus and the PA0 echo.
- **Live connection → Contact** is a separate nanosecond simulation on an energized line.

[BeSpice Wave](https://www.analogflavor.com/en/bespice/bespice-wave/) supports RAW viewing. [Qucs-S](https://ra3xdh.github.io/) provides a graphical schematic editor with a [separately installed ngspice backend on macOS](https://qucs-s-help.readthedocs.io/en/latest/installation/installing-sim-backends.html). The replay deck was tested with ngspice 47. A Qucs-S schematic conversion is outside this experiment.

## Feedback path

~~~mermaid
flowchart LR
  BUS["J1 and peer"] --> HV["F1, RV1, BR1 and Q2 cutoff"]
  HV --> I["LT3092 and D2"]
  I --> S["C2 / STORE"]
  S --> P["U2 and U4 → 3V3"]
  S --> D["U5 → VDRV"]
  S --> ADC["R14, R15, C18 → PA2"]
  BUS --> R["Dividers, D8 and U7 → PA0"]
  K["K1 contact, R17 and C26"] --> C["Host firmware"]
  ADC --> C
  R --> C
  P --> C
  C --> T["PA1 → U6 → Q1"]
  D --> T
  T --> BUS
  C --> L["RX and TX load"]
  L --> P
~~~

[The harness](loopback.py) starts from discharged capacitors. The line uses 250 mA limiting, 2 Ω, 100 nF and a 50 µs ramp. For the 9.5 V endpoint the upstream voltage is 9.506 V, allowing 3 mA through 2 Ω. An external 01A0 starts at 391 ms. K1 closes with bounce at 430 ms and opens at 466 ms.

[The host adapter](../firmware/loopback.c) links production [wire.c](../firmware/wire.c) and [store.c](../firmware/store.c). It samples every 1 µs with 24 µs filtering, polls the button every 4 ms and converts PA2 and the rail reference every 12 ms. It assumes boot at 3 V and clock readiness 25 ms later. Extra rail load increases from 0.30 to 1.50 mA during active TX.

Firmware returns PA1 edges and the load schedule to ngspice. Early passes predict echo after the first disagreement. Within 3–6 passes both schedules match the previous pass. The entire accepted 620 ms uses the circuit feedback with prediction disabled. A separate instance of the decoder observes the line at 8 V. A Python check independently reads the final 50 Manchester half-bit midpoints and validates their voltage levels.

| Event log | Result | Minimum STORE during TX activity |
|---|---|---:|
| [16 V, 25 °C](loopback/normal.csv) | Received 01A0 and sent 008002 | 9.496 V |
| [Simultaneous start](loopback/master.csv) | Yielded, received A1A0, then sent 008002 | 9.721 V |
| [Invalid pulse](loopback/clash.csv) | Error, 1.296 ms break, successful retry | 9.496 V |
| [12 µs interruption](loopback/short.csv) | Accepted incoming frame | 9.497 V |
| [64 µs interruption](loopback/long.csv) | Rejected damaged frame, sent own event | 9.498 V |
| [9.5 V, −20 °C, reversed](loopback/low.csv) | Boot at 285.599 ms, TX admitted | 6.375 V |
| [22.5 V, 85 °C, reversed](loopback/hot.csv) | Yielded, received A1A0, then sent 008002 | 9.724 V |
| [9.5 V, 85 °C, collision](loopback/droop.csv) | Took the immediate retry from 7.72 V STORE | 7.172 V |

All eight runs deliver exactly one local 008002 to the observer with no reset after boot. `loopback.py --check` fails on the droop case, which starts TX above the 7.2 V immediate-retry level and so retries at once instead of deferring. At 16 V with simultaneous requests, the first local attempt begins at 491.595 ms and retry at 522.687 ms. At 9.5 V the minimum high midpoint is 9.502 V. Extra cable drop can consume this 2 mV margin. In the event logs, time is in µs, ADC readings in mV, state numbers follow TxState in [wire.h](../firmware/wire.h), and frame values give bit counts followed by hexadecimal data.

## Current and startup

- The [LT3092 setpoint](current_traffic.csv) increased from 1.393 to 2.085 mA. The [expanded stress estimate](current_budget.py) spans 1.954–2.221 mA including R1/R2 drift, 9.8–10.2 µA SET and an engineering offset allowance of ±6.4 mV. This describes the charging branch.
- Across [48 selected 120 Ω cases](current_budget.csv) with 30 or 50 µs ramps, peak J1 draw through 70 ms reached 3.268 mA at 22.5 V, 85 °C, reversed, 0.268 mA over the target; six 30 µs cases at 22.5 V exceed 3 mA, and of the 50 µs cases the two cold ones at 22.5 V and 85 °C exceed it with a 3.050 mA charging peak after the edge, the others staying at 2.947 mA or below. The 9.5 and 16 V cases use 30 µs. A 1 µs, 22.5 V [upper sensitivity case](inrush_review.md) reaches 74.3 mA. An instantaneous limit cannot be assumed for arbitrary sources.
- In the 16 V, 10 m, 10 nF line model with a 50 ns contact, [J1 10–90% rise](plug_edges.csv) is 40.5 ns. The [initial peak](contact_current.csv) is about 736 mA, 47.7 ns wide at half height, with about 42 nC of positive charge over 15 µs. Input capacitances charge during this transient. Pulse duration alone cannot establish a compliance exemption.
- At 16 V and 25 °C, [cold startup](plug_start.csv) with 88 µF effective STORE reaches 4.5 V VDRV at 211 ms, 3 V rail at 272 ms and 6 V STORE at 301 ms. With a low ADC estimate, voltage permission is expected around 315 ms.
- An existing receiver saw zero losses in 78 typical [connection](plug_frames.csv) and [reserve tests](plug_reserve.csv) and 42 typical [reconnects](plug_reconnect.csv). A 2.25 mA source already supplying 2 mA lost 78/78 and 13/42 respectively. Counts use single and bouncing contacts at the main 2 µs step. The newly connected board cannot receive before boot.

## TX guard and power

[STORE thresholds](../firmware/store.h) use ADC estimates. Start at 6.00 V, continue at 4.95 V and permit an immediate retry from 7.20 V. Recharge waits up to 250 ms for a new reading. Inhibit start from 21 V and stop from 21.5 V. In [the 240-case sweep](store_budget.csv), immediate retry at 6 V fails 14/48 histories, all in the heavy corner. All 48 pass at 7.2 V. An ordinary start passes all 48 at 6.0, 6.1 and 6.5 V.

In [211 frames with eight local events](traffic.csv) at 9.5 V, the lowest estimated pre-event and in-frame ADC values were 6.101 and 5.674 V. The [AP63200 energy run](event_power.csv) uses 1.50 mA for 45 ms and 88 µF. STORE stays above 5.879 V during traffic and 5.260 V during a subsequent 100 ms outage. Continuous local transmission would require a different energy budget.

The [driver sweep](linked.md) passes 2,000 of 2,004 cases with initial STORE ≥5.25 V and additional load ≤3 mA. The 4 failures transmit and fail timing at −20 °C and 22.5 V in the heavy and slow corners. The narrowest timing margin among the passing cases is 0.598 µs. Two of the twelve 5 mA cases fail. [Receiver margin](receiver_margin.csv) is at least 10.50 mV in 144 cases. Verify U7 delays, supply, layout and cable noise on hardware.

## Device models

[board.inc](board.inc) carries fitted models written for this board from the manufacturers' datasheets, and every circuit check in this folder runs on them; [event_power.py](event_power.py) and the U6/U5 driver blocks of [linked_tx.py](linked_tx.py) keep their own behavioural models. The zeners default to their leakage limit and the transistors to typical leakage. No vendor model text is in the repository. Two vendor models serve as cross-checks only: [vendor.py](vendor.py) downloads the Infineon IPD95R1K2P7 library into `out/vendor/` (URL and SHA-256 in the script) and runs it in ngspice's PSpice mode, and [ltspice.py](ltspice.py) runs the encrypted ADI LT3092 model of a local LTspice installation. A number from either is labelled with its source.

| Part | Model in board.inc | Basis |
|---|---|---|
| BR1 ABS10 | Junction diode with high-injection knee, recombination and tunnelling leakage, soft 1.1 kV breakdown, 34 pF | ABS10 characteristic curves |
| D1 SMAJ28CA | Breakdown 31.1–34.4 V (`bvt`), 0.583 Ω slope, 490 pF, leakage at the 5 µA limit | SMAJ electrical table |
| RV1 07D431K | Two-region power law, 745 V at 10 A at the 473 V corner, 115 pF, −0.05 %/K | 07D electrical table |
| D2, D3, D6, D8, D9 | Forward, leakage and junction capacitance with temperature | Nexperia, MDD and JSCJ curves |
| D4, D5, D7 BZT52 | Knee at 5 mA with its temperature coefficient; reverse leakage at the 25 °C limit (`zleak` = 1) rising with temperature by a fitted tunnelling law, an assumption because the datasheet gives no hot limit | BZT52 electrical table |
| Q1 SSM3K341R | Charge-sheet channel with threshold and mobility temperature terms, voltage-dependent Cgd and Cds, body diode | Toshiba figures |
| Q2 IPD95R1K2P7 | Channel, drift-region saturation, voltage-dependent Cgd and Coss, body diode, avalanche and leakage; Cgd scaled by `q2gd` = 0.5 to the small-signal Crss, which the Infineon model confirms | Infineon Rev 2.1 diagrams 4–15 |
| Q3 MMBT2222A | Gummel-Poon `qlim`, the BC847B fit with gain 0.52 × `bfq` (about 150 in the base decks and 52 in the cutoff decks that set `bfq` = 100, against the 50 minimum at 1 mA), 0.53 ns transit time for the 300 MHz minimum transition frequency, junction capacitances scaled to the 8 pF output and 25 pF input maxima, saturation current 1.5 times the BC847B value as an assumption because the datasheet has no VBE(on) row; the same `icb` leakage | Table values of the onsemi MMBT2222LT1/D datasheet, Rev. 13 |
| Q4, Q5 BC847B | Gummel-Poon fit: VBE 660 mV at 2 mA, gain 290 (`bfq`, 450 as the high corner), 1.59 ns transit time for the 100 MHz minimum transition frequency, a slow corner; collector–base leakage `icb` (50 pA at 25 °C) doubling every 10 K | BC847B table values of the onsemi BC846ALT1-D datasheet and the JLCPCB listing of C57668; the Nexperia datasheet was not read |
| U1 LT3092 | Headroom curve of the ADI model at 25 °C, shifted by the datasheet dropout drift; 138 kΩ reverse; no internal clamp | LTspice with the ADI model |
| U7 TLV7011 | Offset, 3.4–7.4 mV hysteresis over temperature, delay | TI tables |
| C2 ZLJ 100 µF | ESR 0.17 Ω from 20 °C, 0.51 Ω at −10 °C, 0.73 Ω at −20 °C | Rubycon impedance table |
| J1–F1 and D1 loop | 15 nH and 8 nH | layout estimate |

The models carry temperature through `.temp`. Decks without `.temp` ([run.py](run.py), [cross_review.py](cross_review.py), [fault_screen.py](fault_screen.py), [inrush_screen.py](inrush_screen.py), [power_sweep.py](power_sweep.py), [mains.py](mains.py)) run at the ngspice default of 27 °C, and their "hot" and "cold" corners are parameter corners. The bridge junction uses a 0.6 V grading potential and the solver a 1e-12 S minimum conductance to converge at 85 °C; these are numerical choices, not datasheet fits. A run that aborts is repeated with a reltol from `netlist.RELTOL_STEPS`; a result that needed this carries a `reltol_m` entry or a `retried` line on stderr, and the published outputs of run.py, cutoff.py and fault_screen.py needed none. LT3092 stability on a long input line is answered in LTspice with the ADI model only ([lt3092_ltspice.csv](lt3092_ltspice.csv)); the ngspice decks keep the fitted headroom curve.

## Review questions

[devices.py](devices.py) answers the open points of [REVIEW.md](../REVIEW.md) into [devices.csv](devices.csv); every row names its model set. Fitted means board.inc in ngspice, Infineon the vendor library in ngspice's PSpice mode.

- **Q2 cutoff on mains.** At 358 V peak through 0.5 Ω and 1 µH, a warm board with Q1 driven, connected at the crest at −20 °C, drives Q2 to 10.1 A at 658 V for about 25 ns (fitted), 0.59 of the 1 µs safe operating area of Rev 2.1 Diagrams 2–3; the Infineon run of that case, its worst, gives 12.5 A at 674 V and 0.78. The fitted idle board at the crest at −20 °C reaches 0.60. Over the crest cases of a powered board the energy reaches 8.7 µJ (fitted) and 30 µJ (Infineon) and the Zth rise 2.0 and 5.6 K. A cold board connected at the crest at 85 °C conducts 0.70 A in Q2 for about 1.1 µs, 0.25 mJ, a Zth rise of 7.2 K and 0.115 of the safe operating area at an 85 °C case (fitted); the Infineon run gives 0.42 A, 31 µJ and 0.9 K. The Infineon run of the idle board at the crest at 85 °C converges at no tolerance step and has no rows. At the zero crossing Q2 carries 1.3 A at 7–8 V for 30–38 µs, 0.24 mJ, ratio 0.10, in both models. VDS is the RV1 clamp level, and the peak current follows the source inductance. RECT–GND stays at 26 V (fitted, with SMAJ28CA or SMAJ24CA) and 28 V (Infineon, with SMAJ28CA). [cutoff.csv](cutoff.csv) gives 10.1 A and 653 V over 156 fitted cases from −20 to 85 °C with R28 at 0.56 and 1 Ω, and 7.4 A and 621 V with the 1 Ω of the board.
- **Q2 gate bias at 9.5 V and 85 °C.** With R29–R31 = 3 × 220 kΩ, in TX at 250 mA: VGS 6.90 V, RDS(on) 1.28 Ω, bus low 2.90 V; 6.68 V with D4, the Q2 gate and IDSS at their limits; 8.56 V, 0.73 Ω and 3.02 V at −20 °C. With R37 = 47 kΩ, collector–base leakage of Q3–Q5 above 30.2 nA at 25 °C (1.93 µA at 85 °C with the 10 K doubling) holds the gate off and stops TX. At the 15 nA BC847 limit on Q3–Q5, TX runs with VGS 5.28 V and a bus low of 2.91 V; with every leakage at its limit 5.08 V.
- **Over-voltage detector at 22.5 V.** With R37 = 47 kΩ there is no trip at −20, 25 or 85 °C for any BZT52C24 or BZT52C27 tolerance when D5 leaks at its 25 °C limit scaled by the fitted law (4.1 µA at 20 V and 85 °C); the Q2 gate stays at 9.32 V or more. Every file in this folder is from 47 kΩ.
- **Start-up dip.** Calculation only: 53 µC soft-start charge from 114.6 µF gives 0.46 V; from the 5.44 V lower estimate of the MAX16052 rising threshold STORE falls to 4.98 V; with C2 20 % low 0.56 V, 4.88 V. The margin to the 4.40 V upper estimate of the falling threshold, which has no datasheet tolerance, is 0.58 V and 0.48 V.
- **LT3092 stability.** LTspice with the ADI model only. U1 oscillates only with at most 2 Ω and at least 4.7 µH in series with its input and no more than 3 nF at the pin, never with 3 Ω, an RC damper or the cable models; the board path has about 5 Ω. The fitted headroom curve takes the ADI points 50 % of the set current at 1.305 V, 90 % at 1.425 V and 99 % at 1.45 V, 0.119 mA at 0.5 V and 0.184 mA at 1 V; the ADI model has no temperature dependence, so the drift comes from the datasheet.
- **RX threshold and TX timing.** The receive threshold is 7.33–7.38 V typical, 6.75–6.91 V low and 7.73–7.77 V high against 6.5–9.5 V ([results.csv](results.csv)). TX timing fails only at the 2.7 V Q1 threshold corner at 22.5 V and in [linked_tx.csv](linked_tx.csv) with STORE starting at 4.9 V and in the heavy corner at 5.25 V, −20 °C and 22.5 V; from 5.25 V the passing cases keep 0.67 µs.
- **1 kV surge.** 42 Ω: F1 129–186 W against about 320 W, RV1 7.5 A, Q2 708 V at 0.19 of its safe operating area, U1 8.8 V. 2 Ω: F1 2.9–5.0 kW, about 15 times its pulse curve; RV1 39 A and 0.46 J; BR1 39 A; D1 about 1.2 W; Q2 834 V at 0.36; U1 9.3 V; each divider string up to 833 V. With Q1 inert, the run.py screen gives RECT 44.5 V with SMAJ28CA and 38.2 V with SMAJ24CA.

## Misconnection and model limits

Four [60-second runs](mains.csv) cover both bucks with 230 V cold and 253 V powered. After reconnection, supply and a forced analog echo recovered. A 24 V initial STORE can inhibit TX for [1.16–1.19 s](residual.csv) at 88 µF. These runs are separate from the software feedback cases.

[Shorted Q2](fault_review.md) is a separate internal failure that overstresses U1. No physical short is required. The separate 4 kV / 42 Ω surge screen reaches 303 V per [150 V divider resistor](https://jlcpcb.com/partdetail/18110-0805W8F1103T5E/C17422). Check pulse ratings and voltage distribution. [BR1 and Q2 copper](../checks/verification.txt) meets the selected design rules. There is no galvanic isolation.

AP63200 is averaged. LT3092 and the drivers use approximations. Switching ripple, crystal startup, exact interrupt delays, thermal failure, full PCB parasitics, NFC coupling and power in an RF field remain outside this model. The [NFC protocol](../firmware/NFC.md) has separate tests. Release requires hardware measurements, applicable [IEC 62386-101](https://webstore.iec.ch/en/publication/67777) testing and qualified safety evaluation.

## Reproduction

Run here with Python 3.12, NumPy 2.x, C11 and ngspice 47. The standalone deck contains frozen commands from the accepted pass. Re-run loopback.py after changing circuit parameters or firmware. It refreshes the CSVs, event logs, CIR and viewer.

~~~sh
ngspice -n -b -r /tmp/V4B-master.raw loopback/master.cir
python3 loopback.py --jobs 3
python3 loopback.py --check
python3 check_linked.py
python3 ../checks/deck.py
sh ../firmware/test.sh
~~~

For power and service checks, run the following and the commands in [driver and live connection](linked.md), [recovery](service.md) and [single faults](fault_review.md). Matplotlib is required for figure generation. `loopback.py --check` fails on the droop case, `check_linked.py` stops at the first linked_tx case that does not pass; called one by one, its driver, sense, budget, reconnect, storage and frame tests pass, and the TX, receiver (10.5 mV margin and the run.py reds) and edge tests (the 16 V contact peak is 736 mA against its 650–670 mA reference window) fail. service_check.py exits 1 at its bit-feedback control count; its budget and startup screens report violations (3.268 mA at a 30 µs ramp, 74.3 mA at 1 µs).

~~~sh
python3 current_budget.py
python3 event_power.py > event_power.csv
python3 traffic.py
~~~

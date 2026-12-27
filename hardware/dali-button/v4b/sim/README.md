# DALI Button V4B · 38 × 38 mm simulation

See the [current 15 nF C3 board and simulation results](c315/README.md). Earlier startup data and placement proposals below predate this change.

[H100 timing and STORE margins](tx95/README.md) · [Switching AP63200](buck_h100.md) · [VOS2 clock traces](clock_h100/README.md)

**[System verification and reproduction](h100/README.md)** · [CPU and NFC stress](load_h100/README.md) · [Protection and fault evidence](hvcheck.md)

**Fitted board H100** · [Current deck](board_h100.inc) · [F1 review and commands](f1/report.md). Scripts reading board.inc directly still use the pre-H100 reference.

Run `python3 pulse_review.py loop --variant H100 --out /tmp/db4b-h100 --jobs 3` from this directory for the [nine fitted-board cases](pulses/H100_loop.csv). Both 9.5 V collision cases wait for a fresh STORE sample. In the warm case the reading at recovery is 7.145 V, below the 7.200 V fast retry threshold. A new 7.137 V reading permits ordinary transmission. [The comparison](pulses/retry.csv) retains the difference from the original PCB. The original board regression below still requires the warm fast retry.

[Pulse qualification and U1 alternatives](pulses/README.md) · [Surge scope](pulses/scope.html)

[Offline viewer](scope.html) · [Coupled runs](loopback.csv) · [Project and assembly](../README.md)

The main population uses AP63200, R2 = 120 Ω ±1%, R28 = 1 Ω, C2 = 100 µF / 35 V and MDD ABS10. The 3 mA target applies to whole-board consumption at J1. Q1 also sinks line current during a dominant transmission. Budget this separately from powering the electronics.

**Engineering hold.** [62 electrical simulations](results.csv) of the original-board deck produced 26 failed limits in 415 checks. The same checks on the fitted H100 deck fail [23](parts/holds.csv). High-voltage stress, Q2 gate bias and uncontrolled connection current remain open. The fitted board uses 220 pF on C1, three 300 kΩ strings and 43 kΩ at R11.

Two limits of [run.py](run.py) are stricter than the parts and stay as screens. RECT is held to 40 V although it now carries only Q1 (60 V) and C1 (100 V): its highest value is 55.4 V, in the EFT burst with Q1 inert, 8 % below the rating of Q1. The 40 V limit of U1 applies across the regulator, which reaches at most 29.7 V. Q1 is run with a 1.2 V and a 2.7 V threshold: that is the 1.5–2.5 V of its data sheet widened by its drift over −20 to 85 °C and a reserve.

The [9.5 V sweep](c315/reserve.csv) has three dips below the nominal start threshold with 3V3 stable and two rail collapses. The [AP63200 study](r47/README.md) compares 100 Ω and 68 Ω for R47. At 50 % efficiency 1.0 mA leaves 5.987 V, below the 6.0 V start level of the [firmware](../../../../crates/dali2rust-button-link/src/store.rs), and 1.2 mA collapses the rail. The load and the light-load efficiency of the real board are not measured.

The pre-H100 circuit was rerun for startup, receiver margin, the corrected transmitter, typical live connection, contact phase, analog service recovery, the coupled controller and the base stress suite. The wider linked matrices, LTspice stability sweep, alternative clamps, standalone SPICE firmware replays, bus-traffic sweeps and single-failure studies are earlier design evidence. Their numerical bounds do not qualify this revision.

The [fitted D4, Q4 and Q5](parts/README.md) are in both decks and in these tables: [results.csv](results.csv), [parts](parts/README.md), [devices.csv](devices.csv) and the `hvcheck-*.csv` files. The rail and the receiver reference are constants of [run.py](run.py) derived from R45, R46, R12 and R13, and [deck.py](../checks/deck.py) compares them with the netlist: 3.353 V and 0.7514 V. The tables that carry both the parts and these constants are results.csv, parts, devices.csv, [receiver_margin.csv](receiver_margin.csv), [rx_sweep.csv](rx_sweep.csv), [tx_guard.csv](tx_guard.csv), [tx_timer.csv](tx_timer.csv), the traffic tables of the [R47 study](r47/README.md) and the [C3 study](c315/README.md) apart from its ARM replays. The `buck_h100_*.csv` files carry the rail alone, the `hvcheck-*.csv` files the parts with a rail of 3.329 V. The other tables were computed with a BZT52C10 of 0.5 W in D4, BC847B in Q4 and Q5 and a rail of 3.300 or 3.329 V, so their receiver threshold lies up to 1.6% below that of the board.

## Viewing results on macOS

Open [scope.html](scope.html) in a modern browser. It works offline. Power includes the held STORE estimate used by the controller. Transceiver includes the TIM2 filtered RX level. Drag across the plot to zoom, double-click to reset, and hover for values. Each analog trace scales to the visible interval. The display is simplified and measurements use the original time series.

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

The [host adapter](../firmware/host/loopback.rs) uses 1 µs signal intervals and a TIM2/16 sampling grid starting at each power-up. Six consecutive samples qualify an edge. [The converter](../firmware/host/converter.rs) runs the firmware's STORE sampling with a simplified register model. The first result arrives 3.6 ms after boot and subsequent readings every 11 ms with no scheduler delay. STORE and VREFINT are sampled separately. A 25 ms clock reference start is assumed. A separate test delays the reference to 2 s. [ARM and host checks](../checks/controller.txt) exercise receive, collision, retry, ADC and scheduler assumptions separately.

Firmware returns PA1 edges and the load schedule to ngspice. Early passes predict echo after the first disagreement. The accepted drive and load schedules must reproduce themselves. The clock-aware rerun starts from the earlier edge schedules and repeats the entire analog startup. Iterations count the new passes. A fresh run may need more passes. The entire accepted 620 ms uses the circuit feedback with prediction disabled. A separate instance of the decoder observes the line at 8 V. A Python check independently reads the final 50 Manchester half-bit midpoints and validates their voltage levels.

[Per-case measurements](loopback.csv) include ADC history, single and double TX intervals measured at the 8 V line crossing and the minimum timing margin. The cold collision must enter the recharge wait and the warm collision must retry immediately. Both checks use the most recent ADC conversion before recovery.

## Current and startup

- The [LT3092 setpoint](current_traffic.csv) increased from 1.393 to 2.085 mA. The [expanded stress estimate](current_budget.py) spans 1.954–2.221 mA including R1/R2 drift, 9.8–10.2 µA SET and an engineering offset allowance of ±6.4 mV. This describes the charging branch.
- All 48 [30 or 50 µs trials](current_budget.csv) stayed within 3 mA at R2 = 120 Ω. The 70 ms runs use a 2 µs maximum step. [Independent smaller steps](ramp_profile.csv) resolve the two local peaks. The [edge sweep](ramp_edges.csv) adds 20 and 50 ns markers. This is an engineering target, without an IEC compliance claim.
- With 16 V, 10 m, 10 nF and 50 ns contact closure, [J1 rise](plug_edges.csv) from 10 to 90% takes 33.2 ns. [Current](contact_current.csv) peaks at 571 mA with 54.2 ns first-pulse FWHM and 41.2 nC over 15 µs. Local line capacitance supplies much of this pulse.
- Earlier study. At 16 V and 25 °C, [cold startup](plug_start.csv) with 88 µF effective STORE reaches 4.5 V VDRV at 211 ms, 3 V rail at 272 ms and 6 V STORE at 301 ms. With a low ADC estimate, voltage permission is expected around 315 ms.
- Earlier study. An existing receiver saw zero losses in 78 typical [connection](plug_frames.csv) and [reserve tests](plug_reserve.csv) and 42 typical [reconnects](plug_reconnect.csv). A 2.25 mA source already supplying 2 mA lost 78/78 and 13/42 respectively. Counts use single and bouncing contacts at the main 2 µs step. The newly connected board cannot receive before boot.

[156 live insertions](hotplug_guard.csv) on a 16 V, 250 mA source with 10 m cable and 10 nF local capacitance preserved all 8-, 16- and 24-bit frames. All six forced shorts broke reception. The [phase sweep](contact_phase.csv) evaluates 16 sampling phases per case. These results concern a listening node already powered on the bus.

## TX guard and power

[STORE thresholds](../../../../crates/dali2rust-button-link/src/store.rs) use ADC estimates. Start at 6.00 V, continue at 4.95 V and permit an immediate retry from 7.20 V. Recharge waits up to 250 ms for a new reading. Inhibit start from 21 V and stop from 21.5 V. In [the 240-case sweep](store_budget.csv), immediate retry at 6 V fails 14/48 histories, all in the heavy corner. All 48 pass at 7.2 V. An ordinary start passes all 48 at 6.0, 6.1 and 6.5 V.

The calibrated echo reference is 88 timer ticks plus 8 µs. The engineering sweep uses an equivalent delay with a fixed 32 µs reference. [Physical timer phases](tx_timer.csv) are separately replayed through [the firmware's transmit plan](../firmware/host/plan.rs) with integer timer ticks. All 52 [allowed starts](tx_guard.csv) passed with a minimum timing margin of 1.807 µs. Two forced starts at 5.25 V failed. [Fixed-reference results](tx_uncalibrated.csv) remain as historical controls.

Earlier study. The [0.60 mA background sweep](traffic_msi.csv) models 211 frames of 24 bits separated by 14 ms, eight locally generated frames, 9.5 V and 50% efficiency. For AP63200 and 88 µF, the minimum estimated STORE before a local event is 6.023 V and the in-frame estimate is 5.630 V. The minimum 3V3 voltage is 3.291 V. The 23 mV admission margin needs measurement. This simplified energy calculation omits arbitration.

Earlier study. With 0.30 mA background load in [211 frames with eight local events](traffic.csv) at 9.5 V, the lowest estimated pre-event and in-frame ADC values were 6.101 and 5.674 V. The [AP63200 energy run](event_power.csv) uses 1.50 mA for 45 ms and 88 µF. STORE stays above 5.879 V during traffic and 5.260 V during a subsequent 100 ms outage. Continuous local transmission would require a different energy budget.

Earlier study. The [driver sweep](linked.md) passes 2,000 of 2,004 cases with initial STORE ≥5.25 V and additional load ≤3 mA. The 4 failures transmit and fail timing at −20 °C and 22.5 V in the heavy and slow corners. The narrowest timing margin among the passing cases is 0.598 µs. Two of the twelve 5 mA cases fail. [Receiver margin](receiver_margin.csv) is at least 46.82 mV in 144 cases. Verify U7 delays, supply, layout and cable noise on hardware.

## Device models

[board.inc](board.inc) carries fitted models written for this board from the manufacturers' datasheets, and every circuit check in this folder runs on them; [event_power.py](event_power.py) and the U6/U5 driver blocks of [linked_tx.py](linked_tx.py) keep their own behavioural models. The zeners default to their leakage limit and the transistors to typical leakage. No vendor model text is in the repository. Two vendor models serve as cross-checks only: [vendor.py](vendor.py) downloads the Infineon IPD95R1K2P7 library into `out/vendor/` (URL and SHA-256 in the script) and runs it in ngspice's PSpice mode, and [ltspice.py](ltspice.py) runs the encrypted ADI LT3092 model of a local LTspice installation. A number from either is labelled with its source.

| Part | Model in board.inc | Basis |
|---|---|---|
| BR1 ABS10 | Junction diode with high-injection knee, recombination and tunnelling leakage, soft 1.1 kV breakdown, 34 pF | ABS10 characteristic curves |
| D1 SMAJ28CA | Breakdown 31.1–34.4 V (`bvt`), 0.583 Ω slope, 490 pF, leakage at the 1 µA limit | Electrical table and pulse curve of [C19077546](https://jlcpcb.com/partdetail/C19077546) |
| RV1 07D431K | Two-region power law, 745 V at 10 A at the 473 V corner, 115 pF, −0.05 %/K | 07D electrical table |
| D2, D3, D6, D8, D9 | Forward, leakage and junction capacitance with temperature | Nexperia, MDD and JSCJ curves |
| D4, D5, D7 BZT52 | Knee at 5 mA with the differential resistance limit and a temperature coefficient of 5.4 mV/K for 10 V and 14.8 mV/K for 24 V, where the [BZT52 table](https://jlcpcb.com/partdetail/C19077408) lists 4.5–8.0 and 18.4–22.0 mV/K; reverse leakage at the 25 °C limit (`zleak` = 1) rising with temperature by a fitted tunnelling law, an assumption because the datasheets give no hot limit | Electrical tables of the parts, [C19077408](https://jlcpcb.com/partdetail/C19077408) and [C173422](https://jlcpcb.com/partdetail/C173422) |
| Q1 SSM3K341R | Charge-sheet channel with threshold and mobility temperature terms, voltage-dependent Cgd and Cds, body diode | Toshiba figures |
| Q2 IPD95R1K2P7 | Channel, drift-region saturation, voltage-dependent Cgd and Coss, body diode, avalanche and leakage; Cgd scaled by `q2gd` = 0.5 to the small-signal Crss, which the Infineon model confirms | Infineon Rev 2.1 diagrams 4–15 |
| Q3–Q5 MMBT2222ALT1G | Gummel-Poon `qlim`, a BC847B fit with gain 0.52 × `bfq` (about 150 in the base decks and 52 in the cutoff decks that set `bfq` = 100, against the 50 minimum at 1 mA), 0.53 ns transit time for the 300 MHz minimum transition frequency, junction capacitances scaled to the 8 pF output and 25 pF input maxima, saturation current 1.5 times the BC847B value, 632 mV of VBE at 1 mA and 25 °C and −1.4 mV/K against about 0.645 V and −2 mV/K in Figures 13 and 14, compared in [parts](parts/README.md#slow-over-voltage-trip); collector–base leakage `icb` (50 pA at 25 °C, 10 nA limit at 60 V) doubling every 10 K | Table values of the onsemi MMBT2222LT1/D datasheet, Rev. 13 |
| U1 LT3092 | Headroom curve of the ADI model at 25 °C, shifted by the datasheet dropout drift; 138 kΩ reverse; no internal clamp | LTspice with the ADI model |
| U7 TLV7011 | Offset, 3.4–7.4 mV hysteresis over temperature, delay | TI tables |
| C2 ZLJ 100 µF | ESR 0.17 Ω from 20 °C, 0.51 Ω at −10 °C, 0.73 Ω at −20 °C | Rubycon impedance table |
| J1–F1 and D1 loop | 15 nH and 8 nH | layout estimate |

The models carry temperature through `.temp`. Decks without `.temp` ([run.py](run.py), [cross_review.py](cross_review.py), [fault_screen.py](fault_screen.py), [inrush_screen.py](inrush_screen.py), [power_sweep.py](power_sweep.py), [mains.py](mains.py)) run at the ngspice default of 27 °C, and their "hot" and "cold" corners are parameter corners. The bridge junction uses a 0.6 V grading potential and the solver a 1e-12 S minimum conductance to converge at 85 °C; these are numerical choices, not datasheet fits. A run that aborts is repeated with a reltol from `netlist.RELTOL_STEPS`; a result that needed this carries a `reltol_m` entry or a `retried` line on stderr, and the published outputs of run.py, cutoff.py and fault_screen.py needed none. LT3092 stability on a long input line is answered in LTspice with the ADI model only ([lt3092_ltspice.csv](lt3092_ltspice.csv)); the ngspice decks keep the fitted headroom curve.

## Review questions

[devices.py](devices.py) answers the open points of [REVIEW.md](../REVIEW.md) into [devices.csv](devices.csv); every row names its model set. Fitted means [board_h100.inc](board_h100.inc) in ngspice, with R47 and D10 at the U1 input, Infineon the vendor library in ngspice's PSpice mode.

- For Q2 cutoff with R28 at 1 Ω see [the device comparison](../REVIEW.md#open-points-that-need-a-measurement). The two models separate channel current from total port current. Exclude rows marked legacy when evaluating channel energy.
- **Q2 gate bias at 9.5 V and 85 °C.** With R29–R31 = 3 × 220 kΩ and STORE settled at 7.42 V, in TX at 250 mA: VGS 5.82 V, RDS(on) 1.30 Ω, bus low 2.90 V; 5.65 V with D4, the Q2 gate and IDSS at their limits; 8.25 V, 0.73 Ω and 3.02 V at −20 °C, where STORE settles at 6.58 V. With R37 = 47 kΩ, collector–base leakage of Q3–Q5 above 23.5 nA at 25 °C (1.50 µA at 85 °C with the 10 K doubling) holds the gate off and stops TX. At the 10 nA limit on Q3–Q5, TX runs with VGS 4.83 V and a bus low of 2.91 V; with every leakage at its limit 4.67 V.
- **Over-voltage detector at 22.5 V.** With R37 = 47 kΩ there is no trip at −20, 25 or 85 °C for any BZT52C24 or BZT52C27 tolerance when D5 leaks at its 25 °C limit scaled by the fitted law (4.1 µA at 20 V and 85 °C); the Q2 gate stays at 8.76 V or more, and at 8.16 V with Q3–Q5 at their leakage limit. Twice that D5 leakage can [open Q2](parts/README.md#false-trip). Every file in this folder is from 47 kΩ.
- **Start-up dip.** Calculation only: 53 µC soft-start charge from 114.6 µF gives 0.46 V; from the 5.44 V lower estimate of the MAX16052 rising threshold STORE falls to 4.98 V; with C2 20 % low 0.56 V, 4.88 V. The margin to the 4.40 V upper estimate of the falling threshold, which has no datasheet tolerance, is 0.58 V and 0.48 V.
- **LT3092 stability.** The prior LTspice sweep predates the change to 220 pF on C1. Verify the effective input capacitance on the assembled board.
- **RX threshold.** All [144 selected cases](receiver_margin.csv) passed at 6.5 V and 9.5 V in both directions. The minimum modeled decision margin is 46.82 mV, 46.63 mV [on the fitted deck](parts/receiver_margin.csv). See [alternative dividers](rx_sweep.csv).
- Earlier study. **1 kV surge.** The [bridge study](devices.csv) records the worst individual forward diode current independently of F1. See [protection options](protection_study.md) and [startup options](startup_options.csv). None of the extra clamp parts are in the production BOM.

## Misconnection and model limits

At 0.60 mA additional load, AP63200 passed the [one second](mains_msi.csv) and [60 second](mains_msi_60s.csv) analog recovery cases. The 230 V and 253 V runs ended at 1.51927 V and 3.31323 V on U4, respectively. After return to DALI the output reached 3.31323 V and 3.31323 V. This test uses an imposed frame and TX stimulus. There is no destructive failure model or firmware in these runs.

A separate [residual test](residual_msi.csv) with 0.60 mA load, 24 V initial STORE and 100 ms at 253 V gives 0.833–0.835 s to fall through 21 V for 88 µF and 1.087–1.089 s for 114.6 µF. Estimated ADC uncertainty widens the TX permission range to 0.491–1.494 s.

The earlier [local clamp study](clamp_msi_60s.csv) is an alternative simulation only. For the fitted R47 and D10 use the H100 deck.

Four baseline [60-second runs](mains.csv) cover both bucks with 230 V cold and 253 V powered at 0.30 mA additional load. These reference results were reproduced byte for byte with the earlier R13 and load assumption. After reconnection, supply and a forced analog echo recovered. A 24 V initial STORE can inhibit TX for [1.16–1.19 s](residual.csv) at 88 µF. These runs are separate from the software feedback cases.

[Shorted Q2](fault_review.md) describes an internal failure. With Q1 inert and without the clamp D10 the stress screen gives 42.66 V across the modeled U1 path at 1 kV and 2 Ω, 43.51 V under EFT and 45.08 V at 4 kV and 42 Ω. [With R47 and D10](parts/results.csv), as fitted, it gives 29.02, 29.23 and 29.65 V. [LT3092 ratings](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=2) limit IN relative to SET or OUT to 40 V. RECT minus CHARGE is an approximation.

AP63200 is averaged. LT3092 and the drivers use approximations. Switching ripple, crystal startup, exact interrupt delays, thermal failure, full PCB parasitics, NFC coupling and power in an RF field remain outside this model. The [NFC protocol](../firmware/NFC.md) has separate tests. Release requires hardware measurements, applicable [IEC 62386-101](https://webstore.iec.ch/en/publication/67777) testing and qualified safety evaluation.

## Reproduction

Run here with Python 3.12, NumPy 2.x, C11 and ngspice 47. The viewer uses accepted traces. The master deck has frozen control signals. Run the host harness for closed feedback. The bulk linked and plug matrices are reference regressions from before the R13 update. Repeat them before release. A nonzero service or linked status reports electrical limits even after consistency checks pass.

~~~sh
ngspice -n -b -r /tmp/V4B-master.raw loopback/master.cir
python3 -m unittest test_harness test_controller
python3 ramp_profile.py
python3 ramp_edges.py
python3 rx_sweep.py
python3 receiver_margin.py
python3 loopback.py --jobs 3
python3 loopback.py --check
python3 tx_guard.py
python3 tx_timer.py
python3 hotplug_guard.py
python3 contact_phase.py
python3 mains_msi.py
python3 mains_msi.py --seconds 60
python3 mains_msi.py --seconds 60 --clamp
python3 mains_msi.py --residual
python3 check_linked.py
python3 ../checks/deck.py
sh ../firmware/test.sh
~~~

Also see [driver and live connection](linked.md), [recovery](service.md) and [single faults](fault_review.md). The legacy timing sweep is a negative control. The electrical checks retain their nonzero status when timing, stress or startup limits are exceeded.

~~~sh
python3 startup_options.py
python3 current_budget.py
python3 event_power.py > event_power.csv
python3 traffic.py
~~~

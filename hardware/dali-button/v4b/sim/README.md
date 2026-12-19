# DALI Button V4B · 38 × 38 mm simulation

[Offline viewer](scope.html) · [Eight coupled runs](loopback.csv) · [Project and assembly](../README.md) · [Русский отчёт](README.RU.md)

The main population uses AP63200, R2 = 120 Ω ±1%, R28 = 1 Ω, C2 = 100 µF / 35 V and MDD ABS10. The 3 mA target applies to whole-board consumption at J1. Q1 also sinks line current during a dominant transmission. Budget this separately from powering the electronics.

**Engineering hold.** The selected controlled ramps meet the target. Fast connection exceeds it. The intact circuit recovers in the 230 V model. Thermal survival, insulation, single-fault safety and IEC compliance require independent evidence.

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
| [16 V, 25 °C](loopback/normal.csv) | Received 01A0 and sent 008002 | 9.308 V |
| [Simultaneous start](loopback/master.csv) | Yielded, received A1A0, then sent 008002 | 9.534 V |
| [Invalid pulse](loopback/clash.csv) | Error, 1.296 ms break, successful retry | 9.306 V |
| [12 µs interruption](loopback/short.csv) | Accepted incoming frame | 9.308 V |
| [64 µs interruption](loopback/long.csv) | Rejected damaged frame, sent own event | 9.309 V |
| [9.5 V, −20 °C, reversed](loopback/low.csv) | Boot at 269.905 ms, TX admitted | 5.986 V |
| [22.5 V, 85 °C, reversed](loopback/hot.csv) | Received peer, retried event | 9.537 V |
| [9.5 V, 85 °C, collision](loopback/droop.csv) | Deferred immediate retry, resumed after fresh ADC and bus access | 6.552 V |

All eight runs deliver exactly one local 008002 to the observer with no reset after boot. At 16 V with simultaneous requests, the first local attempt begins at 492.628 ms and retry at 523.719 ms. At 9.5 V the minimum high midpoint is 9.502 V. Extra cable drop can consume this 2 mV margin. In the event logs, time is in µs, ADC readings in mV, state numbers follow TxState in [wire.h](../firmware/wire.h), and frame values give bit counts followed by hexadecimal data.

## Current and startup

- The [LT3092 setpoint](current_traffic.csv) increased from 1.393 to 2.085 mA. The [expanded stress estimate](current_budget.py) spans 1.954–2.221 mA including R1/R2 drift, 9.8–10.2 µA SET and an engineering offset allowance of ±6.4 mV. This describes the charging branch.
- Across [48 selected 120 Ω cases](current_budget.csv) with 30 or 50 µs ramps, peak J1 draw through 70 ms reached 2.666 mA at 22.5 V, 85 °C, reversed. Headroom is 0.334 mA. The 9.5 and 16 V cases use 30 µs. A 1 µs, 22.5 V [upper sensitivity case](inrush_review.md) reaches 60.9 mA. An instantaneous limit cannot be assumed for arbitrary sources.
- In the 16 V, 10 m, 10 nF line model with a 50 ns contact, [J1 10–90% rise](plug_edges.csv) is 34.3 ns. The [initial peak](contact_current.csv) is about 660 mA, 39.7 ns wide at half height, with about 29 nC of positive charge over 15 µs. Input capacitances charge during this transient. Pulse duration alone cannot establish a compliance exemption.
- At 16 V and 25 °C, [cold startup](plug_start.csv) with 88 µF effective STORE reaches 4.5 V VDRV at 214 ms, 3 V rail at 253 ms and 6 V STORE at 311 ms. With a low ADC estimate, voltage permission is expected around 325 ms.
- An existing receiver saw zero losses in 78 typical [connection](plug_frames.csv) and [reserve tests](plug_reserve.csv) and 42 typical [reconnects](plug_reconnect.csv). A 2.25 mA source already supplying 2 mA lost 64/78 and 12/42 respectively. Counts use single and bouncing contacts at the main 2 µs step. The newly connected board cannot receive before boot.

## TX guard and power

[STORE thresholds](../firmware/store.h) use ADC estimates. Start at 6.00 V, continue at 4.95 V and permit an immediate retry from 7.20 V. Recharge waits up to 250 ms for a new reading. Inhibit start from 21 V and stop from 21.5 V. In [the 240-case sweep](store_budget.csv), immediate retry at 6 V fails 17/48 histories. All 48 pass at 7.2 V.

In [211 frames with eight local events](traffic.csv) at 9.5 V, the lowest estimated pre-event and in-frame ADC values were 6.101 and 5.674 V. The [AP63200 energy run](event_power.csv) uses 1.50 mA for 45 ms and 88 µF. STORE stays above 5.879 V during traffic and 5.260 V during a subsequent 100 ms outage. Continuous local transmission would require a different energy budget.

The [driver sweep](linked.md) passed 2,004 cases with initial STORE ≥5.25 V and additional load ≤3 mA. The narrowest timing margin in the extended set is 0.984 µs. There is a 5 mA failure. [Receiver margin](receiver_margin.csv) is at least 31.55 mV in 144 cases. Verify U7 delays, supply, layout and cable noise on hardware.

## Misconnection and model limits

Four [60-second runs](mains.csv) cover both bucks with 230 V cold and 253 V powered. After reconnection, supply and a forced analog echo recovered. A 24 V initial STORE can inhibit TX for [1.65–1.68 s](residual.csv) at 88 µF. These runs are separate from the software feedback cases.

[Shorted Q2](fault_review.md) is a separate internal failure that overstresses U1. No physical short is required. The separate 4 kV / 42 Ω surge screen reaches 249 V per [150 V divider resistor](https://jlcpcb.com/partdetail/18110-0805W8F1103T5E/C17422). Check pulse ratings and voltage distribution. [BR1 and Q2 copper](../checks/verification.txt) meets the selected design rules. There is no galvanic isolation.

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

For power and service checks, run the following and the commands in [driver and live connection](linked.md), [recovery](service.md) and [single faults](fault_review.md). Matplotlib is required for figure generation. The final service_check.py exit code remains 1 for fast terminal inrush.

~~~sh
python3 current_budget.py
python3 event_power.py > event_power.csv
python3 traffic.py
~~~

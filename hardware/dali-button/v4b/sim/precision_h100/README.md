# H100 · fitted STORE divider and startup delay

See the [current 15 nF C3 board and simulation results](../c315/README.md). Earlier startup data and placement proposals below predate this change.

[Parts](parts.csv) · [Assembly BOM](../../assembly/bom.csv) · [CAD checks](../../checks/easyeda.json)

R14 and R15 are now [AR02BTC4703](https://www.lcsc.com/de/product-detail/C319591.html) and [ARG02BTC4702](https://www.lcsc.com/product-detail/C5122071.html), 0402, 0.1%, 25 ppm/K. FH C5152005 had zero LCSC stock and 12 at JLCPCB with a 20 piece placement minimum. The fitted divider retains the 1/11 scale. At 6 V it draws 11.61 µA instead of 5.45 µA. Source resistance drops from 90.91 to 42.73 kΩ with C18 still 1 nF. See the [STM32L071 ADC limits](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=98). Both new parts are Extended. They are hand placed on Basic and Selected and machine placed on Economic Top.

## Admission at 9.5 V

The [static 6 V threshold](analog/static.csv) spans 5.814–6.175 V over −20, 25 and 85 °C in the composite ADC model. All 66 fitted rows in [availability](analog/availability.csv) admitted fresh ordinary TX samples over the last 150 ms of [22 powered cases](analog/electrical.csv). The 0.88 s histories use an averaged regulator. See [the baseline model](../tx95/README.md) for the ADC error terms. The analog and legacy directories contain separate physical loads. Use the fitted rows with analog and the legacy rows with legacy. Other rows change the meter on the same voltage trace. The [ripple replay](ripple.csv) sweeps five channel delays using a switched rail. The lower 1 mA estimate rose from 5.969 to 6.136 V. The 7.2 V recovery gate is separate. Neither phase coverage nor admission establishes medium access.

The [coupled firmware run](arm/result.json) comes from the C build of the firmware. It converged after three passes at −20 °C with 0.8 mA background, 46 transmitted edges and a minimum 3V3 of 3.290 V. [Post-frame samples](arm/rearm.csv) report a block then ordinary permission 12.85 ms after the last edge. The [EEPROM replay](save.csv) retains both the 6 V and 5.7 V hypotheses. A held 6 V gate can still postpone persistence in the adverse case. Firmware thresholds were unchanged.

## C3 options

[Raw data for 683 cases](start.csv) use the [MAX16052 timing parameters](https://www.analog.com/media/en/technical-documentation/data-sheets/max16052-max16053.pdf#page=2). Delay equals C3 times the CDELAY threshold divided by charge current. The three delay factors in ms/nF are 2.4225, 4 and 6.64125, including independent ±10% initial tolerance, ±15% temperature, 0.95–1.05 V and 200–300 nA. Leakage, aging and partial discharge of C3 require measurement.

| C3, nF | Typical delay, ms | Time to 3 V at 9.5 V, idle / busy, ms | Dropouts in 37 adverse starts | Minimum STORE for passing sets, V |
|---:|---:|---:|---:|---:|
| 1 fitted | 4 | 368 / 514 | 37 | — |
| 2.2 | 8.8 | 373 / 519 | 37 | — |
| 4.7 | 18.8 | 383 / 529 | 17 | — |
| 6.8 | 27.2 | 391 / 537 | 0 | 4.412 |
| 10 | 40 | 404 / 550 | 0 | 4.592 |
| 15 | 60 | 424 / 570 | 0 | 4.857 |
| 22 | 88 | 452 / 598 | 0 | 5.010 |

Time to 3 V uses typical paired thresholds, nominal delay, cold start, weak=0, idle or 9 ms initial traffic phase. Firmware boot follows. The adverse columns select gate=independent, cold=1, heavy=0 and step_ns=10. These use 5.44453 V rising and 4.40011 V falling, weak storage (87.3 µF), 53 µF output, doubled modeled losses, 0.8 mA load and earliest delay. One idle run and 36 phases of repeated 24-bit A55A80 frames with 17 ms gaps cover each part. These independent threshold limits may never coexist on a device. At 1 nF all 12 weak cases with three paired thresholds passed. Cold means discharged STORE. The precharge step is at most 5 µs. The switched [AP63200 model](../buck_h100.md) runs for 10 ms after enable or to first dropout. A dropout is a supervisor trip. No repetitive restart rate is inferred.

The heavy=1 subset uses 1 mA and a 14.9 ms gap. Its 10 and 15 nF minima were 4.589 and 4.828 V. Additional runs at 5 and 20 ns include initially charged controls. For a design target of 4.6 V, try [15 nF FH C501821](https://jlcpcb.com/partdetail/514580-0402B153K500NT/C501821). The [Basic 10 nF option](https://jlcpcb.com/partdetail/C15195) saves 20 ms and a feeder, with less reserve. Only C3 would change. Probe STORE, CDELAY, RUN and 3V3 on a prototype during cold starts and short interruptions. The timing capacitor adds no sustained power and does not limit the input edge. The model does not qualify mains protection.

## Placement follow-up

[Candidate coordinates](alignment.csv) move 12 parts in seven groups by at most 0.20 mm. A combined projection onto the existing copper retained 72 connected nets and passed the geometry checker with 0.15 mm envelope clearance. The existing layout is unchanged. Recenter tracks and rerun silk, mask and native DRC before adopting these moves. Simply aligning R14 to R15 would place the mask over a via. Shifting only R41 to R42 reduces the R38 gap to 2.45 mm against the project rule of 2.50 mm.

## Reproduction

Use the [H100 environment](../h100/README.md) and set platform to the Renode platform path. Run from sim.

```sh
out="$(mktemp -d)"
python3 tx95.py "$out/analog"
python3 tx95.py "$out/legacy" --legacy
python3 tx95_adc.py "$out/analog"
python3 tx95_adc.py "$out/legacy"
python3 tx95_ripple.py "$out"
python3 tx95_arm.py "$platform" "$out/arm"
python3 tx95_policy.py "$out"
python3 h100_c3.py "$out/start.csv"
python3 -m unittest discover -v
python3 -m unittest buck_h100_test
```

# Driver supply and live connection

> Earlier design study. Numerical tables here predate C1 = 220 pF and the 300 kΩ strings. Use the [current simulation summary](README.md) for the fitted circuit.

The board is a non-isolated engineering sample. This is a DALI-voltage transient study. The scripts model one unit connecting across an energized pair, with no wire short except in the explicit positive controls. They do not qualify the unit for mains exposure or certify DALI compliance.

The large sweeps below use the earlier R13 and microsecond timing model. Current [timer-driven feedback](loopback.csv), [phase stress](tx_guard.csv), [contact replay](hotplug_guard.csv) and [filter tests](contact_phase.csv) are described in the [simulation report](README.md).

## Reproduction

Run from this directory with ngspice 47, Python 3.12, NumPy 2.x, Matplotlib and a C11 compiler. Use `--jobs 2` on smaller hosts. The scripts replace their own tables. Each transient runs in a temporary directory. An incomplete trace or a nonfinite sample fails the run.

```sh
python3 -B ../checks/deck.py
python3 -B linked_tx.py
python3 -B linked_limits.py
python3 -B linked_echo.py
python3 -B store_budget.py
python3 -B bit_feedback.py
python3 -B clamp.py
python3 -B receiver_margin.py
python3 -B low_bus.py
python3 -B traffic.py
python3 -B run.py
python3 -B contact_current.py
python3 -B plug.py --idle
python3 -B plug_start.py
python3 -B plug.py
python3 -B plug.py --reserve
python3 -B plug.py --reconnect
python3 -B linked_figures.py
python3 -B check_linked.py
sh ../firmware/test.sh
```

The [regressions](check_linked.py) require positive controls and known sensitivity cases to remain distinguishable. A passing test suite can include failed electrical cases. [Native netlist](../checks/netlist.json) · [project verification](../checks/easyeda.json) · [base deck](board.inc).

## Transmit path

[TX results](linked_tx.csv) · [sensitivity](linked_limits.csv) · [firmware feedback](linked_echo.csv) · [waveforms](linked.svg), drawn with the earlier behavioural models; linked_figures.py redraws them and needs Matplotlib

In [the linked deck](linked_tx.py), U5 sources its output capacitor directly from STORE. The U6 high-side element draws from VDRV. Its low-side element discharges DRV. R44 and the C37/C38, D9, R8, R9 and Q1 network determine the actual output current. The old parallel dummy drive load is removed. VCC and direction come from 3V3. Q1 pulls RECT down through the bridge, R28 and Q2 return path. The LT3092 source, averaged buck, supervisor, gate reservoir and RX path remain in the circuit. The powered TX sweep, the hot-plug and the cold-start studies use the fitted Q1 and Q2 subcircuits of board.inc. The U6 channel model excludes translator shoot-through and propagation delay. MCU current is a load parameter.

The ngspice temperature is swept from −20 to +85 °C. Deterministic runs use −20, 0, 25, 70 and 85 °C. The table below contains sensitivity values at 25 °C. The heavy case adds engineering stress beyond the component test points.

| Quantity | Typical | Slow | Fast | Heavy |
| --- | ---: | ---: | ---: | ---: |
| U5 setpoint, V | 5.00 | 4.90 | 5.10 | 4.85 |
| U5 dropout slope, Ω | 5 | 10 | 3 | 12 |
| Effective VDRV capacitor, µF | 6 | 3 | 9 | 2 |
| U6 high-side resistance, Ω | 12 | 22 | 8 | 40 |
| Q1 threshold, V | 2 | 2.5 | 1.5 | 2.5 |
| Q1 on resistance at 4.5 V, mΩ | 43 | 51 | 36 | 51 |
| Q1 intrinsic capacitance factor | 1 | 1.15 | 0.85 | 1.20 |
| Effective coupling, nF | 180 | 100 | 210 | 100 |
| Effective STORE, µF | 110 | 88 | 128 | 72 |
| Buck efficiency | 65% | 50% | 75% | 50% |

- [TI TPS709](https://www.ti.com/lit/ds/symlink/tps709.pdf#page=5) specifies typical/max dropout of 245/500 mV at 50 mA for the 5 V version. The deck uses a 2 Ω regulation slope, a dropout branch, 150 mA current ceiling and 1 µA bias. These approximate DC behavior. Stability, ESR, transient response and loop compensation need bench testing.
- [TI SN74LVC1T45](https://www.ti.com/lit/ds/symlink/sn74lvc1t45.pdf#page=6) gives 3.8 V high and 0.55 V low limits at 32 mA for a 4.5 V test condition. The equivalent 22/17 Ω slopes motivate the sweep. Actual 3.3 V to 5 V dynamic characteristics can differ.
- [Toshiba SSM3K341R](https://toshiba.semicon-storage.com/info/docget.jsp?did=35714&prodName=SSM3K341R) gives 1.5–2.5 V threshold, 36/51 mΩ typical/max at 4.5 V and typical Ciss/Crss/Coss of 550/35/300 pF. The fitted charge-sheet channel has threshold and mobility temperature terms and voltage-dependent Cgd and Cds, plus the fitted external capacitors. Self-heating and package inductance are unresolved.
- The fitted MOSFET, diode and BJT models carry their own temperature dependence; U6 and dropout slopes use an assumed +0.3%/°C. The spread sweep uses 128 bounded draws with seed 0xDB4B. Some tolerances share one bias variable. The draws test sensitivity and have no statistical yield interpretation.
- D9 retains [BAT54C](https://www.lcsc.com/product-detail/C2135.html). The fitted model has 0.0444 µA saturation current, Eg 0.62 eV and XTI 0.22; the leakage sweep spans 0.05–2 µA. D8 uses [BAV170,215](https://assets.nexperia.com/documents/data-sheet/BAV170.pdf#page=3). The pair is modeled as one fitted junction with 1.9 pF zero-bias capacitance and a 1.12 µs transit time. The data sheet gives 5 nA per diode at 25 °C and 80 nA at 150 °C at 75 V. An added 160 nA reverse branch stresses the pair. Values of 10 and 320 nA bracket it in the TX sweep. This is a sensitivity model. Reverse recovery and actual leakage at sub-volt bias need measurement.
- The [receiver sweep](receiver_margin.csv) drives J1 at exactly 6.5 and 9.5 V with both polarities. It combines ±1% on each 330 kΩ chain with adverse 1% R10–R13 tolerances, 3% rail variation and a separate 10.1 mV threshold allowance. Leakage injection spans 0–320 nA. R12 and R13 define the DC reference. This test does not model noise on the reference or propagation delay.
- The silicon clamp permits VIN_N to go below the previous −0.45 V Schottky screen in all 12 cases where it was enforced. The complete table contains 30 excursions including extra diagnostics. That node is upstream of R10. Raw minima remain in [results](results.csv). The revised test bounds reverse drive through R10 at 99% of 10 kΩ, assuming a clamp at 0 V. The engineering target is 100 µA. [TLV7011 note 2](https://www.ti.com/lit/ds/symlink/tlv7011.pdf#page=5) requires a limit of 10 mA for inputs below VEE − 0.3 V. The [separate AC sweep](clamp.csv) shows the unclamped input estimate and available current for a −0.3 V clamp over the first 40 ms of 230/253 V exposure. Neither estimate is a model of internal ESD junctions, damage or immunity.

For 24 bits plus start the microsecond replay schedules 417 µs halves. One filtered first echo shifts all releases by clamp(elapsed − 32, −3, 26) µs and leaves subsequent assertion times unchanged. The default 24 µs filter is also tested at 17 and 27 µs. At the 9.5 V endpoint the TX source is 9.506 V before 2 Ω to allow for up to 3 mA of load. The terminal midpoint check remains 9.5 V. The cold plug study sets the source to 9.5 V.

The first millisecond settles the initialized line. The timing test interpolates 8 V crossings, checks edge count and sign, then checks all intervals against the project's 400–433.3 and 800–866.7 µs windows. [Published timing example](https://hosted-files.sched.co/osselceu2026/f6/2026_10_06_OSS_DALI_Sven_2.pdf#page=11) · [IEC 62386-101](https://webstore.iec.ch/en/publication/67777). The columns short_us and long_us are the minimum and maximum single interval. The margin includes double intervals. The 4.5–11.5 V slope columns are separate diagnostics where both levels exist.

The pass field checks timing, midpoint levels, rail and 50 echo samples. STORE permission is evaluated separately. Charge balance integrates U5 output minus U6 input, supervisor pull-up and the net VDRV capacitor charge. The separate [echo replay](linked_echo.py) checks the command schedule against the compiled transmitter, then feeds U7 back and compares commands and observer data. A mismatch invalidates the assumed waveform beyond divergence. The simulation uses a 1 µs host replay grid. Analog timing can fail while a tolerant receiver accepts a frame.

## STORE interlock

[Energy cases](store_budget.csv) · [policy and thresholds](../../../../crates/dali2rust-button-link/src/store.rs)

The [sweep](store_budget.py) tests two bucks, two capacitance corners, 9.5, 10 and 22.5 V, −20 and 85 °C and both measurement gain extremes. Assume a constant ±4% gain error over a burst, with 30 mV error in opposite directions at the initial and final readings. This is an engineering allocation for the 1 MΩ/100 kΩ divider, VDDA estimate and ADC. Check the high source impedance, leakage, VREFINT and settling against the [STM32L071 data sheet](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf). The error bound needs physical verification.

An ordinary start follows 20 ms of 0.30 mA RX load with harvesting disabled. A fast retry follows a partial transmission, a 1.296 ms break and a release interval with a 1.50 mA load. The tested boundary age is just outside firmware permission. The new frame draws 1.50 mA additional 3V3 load through the end of stop. The test assumes the worst indicated STORE value can be sampled anywhere in the frame. This bounds voltage headroom for those histories. It does not reproduce all ADC interrupts or prove the supply survives sustained TX.

The energy stress uses the maximum +26 µs release correction for every pulse. [Low bus](low_bus.csv) starts with zero stored charge, asserts an event after 1.2 s, and watches the next 250 ms after STOP for recharge. The 20 µs maximum time step is for energy analysis. Use the independent fine-step timing tables for interval limits. The [traffic study](traffic.csv) uses the separate averaged model from event_power.py. It imposes 211 frames, eight of them local, including a load step from 0.30 to 1.50 mA for 24 or 45 ms. It takes the lowest reading in the 20 ms preceding each event and checks the pessimistic ADC value during TX. It does not implement arbitration or generate the local schedule from actual button presses.

## Live connection

[Edge measurements](plug_edges.csv) · [cold start](plug_start.csv) · [16/24-bit frames](plug_frames.csv) · [8-bit and capacity sweep](plug_reserve.csv) · [charged reconnect](plug_reconnect.csv) · [waveforms](plug.svg), drawn with the earlier behavioural models; linked_figures.py redraws them and needs Matplotlib

The [line model](plug.py) starts charged. A current-limited source has 2 Ω incremental resistance and a background load of 2 mA above 5 V. The source rating is total current, so a 2.25 mA case has only 0.25 mA available before connection. The [DALI Alliance](https://www.dali-alliance.org/dali/systems.html) gives a typical 16 V supply and a maximum 250 mA. The 1–300 m cable uses illustrative 25.6 mΩ/m loop resistance, 0.60 µH/m and 69 pF/m, with 500 Ω damping across each section inductance. [Cable example](https://www.nexans.no/no/dam/jcr%3A0bd26b22-bc67-4ab4-8530-59cf658e5250/2019_Shiplink.pdf#page=84). The 6-section approximation with selected 12/24-section checks does not resolve all traveling waves.

The tap has 0.1–100 nF local capacitance. The branch adds 200 nH with 200 Ω damping and 2 pF across an open contact. A cubic conductance transition reaches 0.35 Ω over 5, 50 or 1000 ns. This describes one possible contact waveform. The J1 voltage is solved, including cold input capacitances and the fitted Q2 capacitances. Rise means the first 10% to first 90% of idle voltage at J1. Settling means the last entry into ±10% during the 15 µs observation window. Positive current includes discharge from precharged line capacitors. The peak can exceed the source limit. Contact geometry, actual supply output network, transient clamps and branch placement can change these numbers substantially. Very small tap capacitances can produce particularly uncertain ringing.

[Current durations](contact_current.csv) measure the first peak at half amplitude and integrate time above 2 and 3 mA separately. Interpolated crossings include the ringing during the 15 µs recording. The 16 V, 50 ns example gives 47.7 ns at half height and about 384 ns total above 2 mA and 304 ns above 3 mA. The [2018 amendment, §5.5](https://cdn.standards.iteh.ai/samples/23718/c36907f38d584010bb859aebd9217fd7/IEC-62386-101-2014-AMD1-2018.pdf#page=8) applies the declared maximum of a bus-powered unit to power cycling. Verify the current test method, waveform and bandwidth for [edition 3](https://webstore.iec.ch/en/publication/67777) before drawing any compliance conclusion about these live-contact simulations.

The [startup study](plug_start.py) adds U5, U6 and the averaged supply chain from zero initial charge. It uses 0.30 mA additional 3V3 load, a 1.3 s observation and a 40 µs maximum step with 10 µs checks. Use the dedicated fine edge study for peak current. Rail and STORE crossings do not include oscillator lock, ADC qualification or bus access.

The foreign transmitter sinks current toward a 2 V target with 2 Ω resistance and a 1 V/µs ramp. A separate observer at the tap has a 38 kΩ/22 pF equivalent filter. Sample at 6.5, 8 and 9.5 V with 1 µs resolution and the 24 µs replay filter in [decoder.rs](../firmware/host/decoder.rs) driving [the link layer](../../../../crates/dali2rust-button-link/src/wire/mod.rs). A correct result requires exactly one expected word and no decoder errors. Compare with a disconnected control at each threshold. Negative margins, extra crossings and count mismatches remain visible independently. Short controls inject an unrelated 80 µs shunt. Bounce opens 16 and 220 µs after first contact and closes again at 50 and 760 µs.

The cold DUT presents a high-impedance driver. Charged reconnects instead start with 14 V STORE, 9 V on the Q2 reservoir and an idle driven-low DRV. Only the existing receiver is expected to capture a frame already in progress. Validate with an independent receiver and differential measurements of J1, the tap and branch current. The receiver model does not cover all commercial filter implementations, common-mode disturbances or simultaneous mechanical shorts.

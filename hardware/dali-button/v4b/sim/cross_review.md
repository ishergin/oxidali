# Historical V4B analog comparison at 150–180 Ω

> Earlier design study. Numerical tables here predate C1 = 220 pF and the 300 kΩ strings. Use the [current simulation summary](README.md) for the fitted circuit.

**Archived operating points.** The 38 mm design uses R2 = 120 Ω and an ABS10. Use the [current simulation report](README.md) for power, the [J1 charge model](inrush_review.md) for live connection, and the [recovery study](service.md) for mains exposure. The variants and recommended values below belong to the earlier circuit. The old constant-capacitance model understates fast inrush. The updated event tables supersede the historical event examples below.

## Both buck options at 180 Ω

The updated comparison includes the `fixed_180r` and `adj_180r` cases. With 88 µF effective storage and the 10 V, 1 ms ramp, first 3 V occurs at 408 ms on both variants. The simulated 20–21 ms charging current is 1.423 mA at 10 V and 1.471 mA at 22.5 V. The 22.5 V nominal startup peak is 1.976 mA. The wider sweep below includes setpoint tolerance, parallel load and faster edges.

With the 210 ms 50%-duty foreign burst, 1 mA extra 3V3 load and 40 ms interruption, STORE stays above 6.97 V fixed and 6.94 V adjustable. At 2 mA extra load both keep RUN, with STORE down to 4.77 V fixed and 4.66 V adjustable. Modeling the burst as local TX instead, with 1 mA extra, the fixed population keeps RUN with VDRV down to 4.44 V and the adjustable population loses RUN. Increasing C2 to 120 or 150 µF effective maintains RUN on both in this specific test with little remaining VDRV margin. 176 µF loses RUN because the stress starts 850 ms after a cold start, leaving little charging time. Compare the eight-second mixed case below before choosing a larger capacitor.

The separate baseline recovery test uses 25 ms at mains crest excitation, a simplified 120 µF STORE and 1 mA direct STORE load. The run observes 1.25 s against the 1.2 s limit for STORE to cross 5.67 V. The crossings occur 449 and 447 ms after bus restoration at 10 and 16 V respectively. The longer misconnection cases in [fault_review.md](fault_review.md) use a different load, precharge and rail crossing. The baseline retains intentional stress overrides of 1.79, 2.67 and 4.03 mA.

## Historical 150 Ω comparison

### Buck variants and current

| Population | Feedback and power stage | LT3092 setting |
| --- | --- | --- |
| Fixed AP63203 | R45 0 Ω, R46 and C41 DNP. 1.1 MHz switching in PWM. Manufacturer reference uses 3.9 µH. | R2 150 Ω, 1% |
| Adjustable AP63200 | R45 196 kΩ, R46 62 kΩ, C41 100 pF across R45. Use the reference 6.8 µH inductor. 500 kHz in PWM. | R2 150 Ω, 1% |

Both regulators use PFM at light load. The quoted 22 µA is typical at no load with switching halted. The adjustable reference parts, 196 kΩ and 62 kΩ, give about 3.329 V with the nominal 0.8 V feedback threshold. Use separate population records for L1, U4, R45, R46 and C41. The reviewed 4.7 µH Sunlord part is rated for 1.10 A minimum saturation, below the converter's 2.5–3.1 A high-side current limit. Check actual startup and short-circuit inductor current with the charged STORE reservoir. Manufacturer references specify 2 × 22 µF output ceramics and require checking effective capacitance. [Diodes AP6320x datasheet, tables 1 and 2](https://www.diodes.com/datasheet/download/AP63200-AP63201-AP63203-AP63205.pdf#page=13), [Sunlord inductor characterization](https://www.sunlordinc.com/uploads/files/20221122/SWPA%20series%20of%20SMD%20Power%20Inductor.pdf#page=5).

R1 at 24.9 kΩ and the original R2 at 61.9 Ω set about 4.03 mA for the charging branch. With R2 at 150 Ω, nominal charging is about 1.670 mA. The specified set-current and offset corner gives a conservative bound of `10.2 µA + (10.2 µA × 24.9 kΩ × 1.001 + 4 mV)/(150 Ω × 0.99) = 1.749 mA`. That leaves up to 251 µA for all parallel bus paths within a 2.000 mA current budget. PCB leakage, protection and RX branches, and current drawn during transients require measurement. The DALI Alliance budgets bus-powered devices by their declared current and limits total bus-supply output to 250 mA. [LT3092 datasheet, electrical characteristics](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=4), [DALI Alliance Quick Start Guide](https://www.dali-alliance.org/data/downloadables/3/4/8/dali-quick-start-guide_public-v1_1_april-2023.pdf#page=5), [IEC 62386-101](https://webstore.iec.ch/en/publication/67777).

In the nominal model, both buck populations drew 1.700 mA at 10 V and 1.747 mA at 22.5 V during the 20–21 ms charging interval. Their highest current in the first 20 ms was 1.717 mA at 10 V and 2.278 mA at 22.5 V for a 1 ms ramp. Those peaks depend on supply rise time, device tolerances and stray capacitance. The model supports proceeding to measurement for a 2 mA declared bus load. A guaranteed 2.000 mA instantaneous power-input peak remains open and needs an explicit transient definition and margin. The intentional DALI transmit sink current follows a separate signaling requirement.

### Hold-up and startup

The added power model charges from zero, allows 850 ms at light load, then applies 210 ms at 50% high bus duty and a 40 ms continuous low. It uses 88 µF effective STORE capacitance, 25 µF effective buck output capacitance, fixed 65% conversion efficiency for both low-current buck populations and the MAX16052 threshold and delay network. `rail_first` measures the first 3.0 V crossing. The load cases include nominal modeled circuit draw in addition to the named 3V3 load. [MAX16052 datasheet](https://www.analog.com/media/en/technical-documentation/data-sheets/MAX16052-MAX16053.pdf), [TPS709 datasheet](https://www.ti.com/lit/ds/symlink/tps709.pdf).

| Stimulus | Fixed AP63203 at 2 mA target | Adjustable AP63200 at 2 mA target |
| --- | --- | --- |
| 10 V cold start | 341 ms to 3.0 V | 341 ms to 3.0 V |
| 10 V, 1 mA rail load, receive | RUN stays high, STORE ≥7.04 V, 3V3 ≥3.27 V | RUN stays high, STORE ≥7.02 V, 3V3 ≥3.30 V |
| 10 V, 2 mA rail load, receive | RUN stays high, STORE falls to 5.20 V and 5 V drive stays in regulation | RUN stays high, STORE falls to 5.10 V and 5 V drive stays in regulation |
| 10 V, 4 mA rail load, receive | RUN deasserts | RUN deasserts |
| 10 V, 1 mA rail load plus modeled local TX pull-down load | RUN stays high, STORE falls to 4.53 V, VDRV to 4.76 V, 3V3 ≥3.27 V | RUN stays high, STORE falls to 4.46 V, VDRV to 4.71 V, 3V3 ≥3.30 V |

During TX, R44 draws about 2.27 mA from VDRV while DRV is high, or about 1.14 mA across the model's near-continuous 50% local TX stimulus. Short individual frames can draw from STORE. The combined stress pattern is an endurance screen. Use measured firmware activity and LED/NFC/flash load profiles to size STORE for the actual traffic. Increasing STORE preserves the gate network. Changing R44 also changes the standby pull-down during unpowered foreign edges and needs a new TX/RX validation. At 1 mA load, the 9.5 V sensitivity case also held at 80 µF with 1.59 mA charging, elevated bridge leakage and increased D2 diode saturation current. This sensitivity sweep uses behavioral assumptions for the rail and diode. [PMEG4010CEH reverse-current data](https://assets.nexperia.com/documents/data-sheet/PMEG4010CEH.pdf#page=3), [SN74LVC1T45 supply and power-down behavior](https://www.ti.com/lit/ds/symlink/sn74lvc1t45.pdf).

For the 10 V local TX endurance screen, 88 µF effective STORE kept RUN high with STORE at 4.46–4.53 V, and 120 µF left STORE at 5.44–5.49 V. At 150 µF both populations kept RUN high, STORE at 5.85–5.89 V, and VDRV above 4.85 V. The first 3.0 V crossing moved from 341 ms at 88 µF to 558 ms at 150 µF and 648 ms at 176 µF. A 220 µF nominal C2 selected to deliver at least 150 µF effective capacitance at the worst installation temperature is a candidate if it fits the PCB and charge-time budget. Verify leakage, ESR, mounting and cold capacitance. The current-set estimate reflects specified part tolerances. These hold-up and startup figures are conditional on the stated test assumptions and need bench confirmation.

## Communication and noise

- The original threshold screen gave 7.37–8.56 V. The additional receiver model includes typical TLV7011 hysteresis and the reference divider filter. It produced one falling and one rising edge for 16 V with ±150 mV at 350 kHz and for 10 V with ±500 mV at 350 kHz with the modeled 9 µs and 15 µs source ramps, respectively. The noise cases also apply ±50 mV ripple at 7 kHz on 3V3. A 100 µs source ramp with ±500 mV bus noise and ±20 mV modeled comparator-input coupling at 250 kHz produced an extra approximately 0.31 µs pulse on return high. Check input coupling from both buck switch nodes and edge qualification on the routed PCB. The injected amplitudes are sensitivity trials. [TLV7011 datasheet](https://www.ti.com/lit/ds/symlink/tlv7011.pdf), [IEC threshold table amendment](https://www.theiteh.com/catalog/standards/iec/3dc32f65-c067-4f32-ae63-303dab80e3fd/iec-62386-101-2014-amd1-2018).
- At 20.5 V, 100 nF line capacitance, 250 mA source limit and a 4.25 V driver, the selected TX variations measured approximately 2.96–3.03 V low, 9.20–29.59 µs falling and 4.17–5.39 µs rising for the modeled threshold windows. The hot weak-gate case takes 29.59 µs to fall, above the 15 µs fall limit of the baseline TX checks. The original 64-device aggregate unpowered foreign-edge scenario takes 15.66 µs to rise and grades only Q1 energy. Verify a populated multi-device bus and each current profile. Q1 is a fitted charge-sheet subcircuit; the Toshiba Q1 model, loaded translator headroom and cable distribution remain open. [Toshiba SSM3K341R output ratings and simulation models](https://toshiba.semicon-storage.com/ap-en/semiconductor/product/mosfets/12v-300v-mosfets/detail.SSM3K341R.html), [TI SN74LVC1T45 output characteristics](https://www.ti.com/lit/ds/symlink/sn74lvc1t45.pdf).

## Fault protection and access

- With Q1 channel conduction disabled, the bipolar 1 kV and 4 kV selected source-impedance pulses, high TVS knee and 1.0 Ω slope give 41.95 V (1 kV, 42 Ω), 47.22 V (1 kV, 2 Ω) and 51.86 V (4 kV, 42 Ω) input-to-CHARGE on U1. U1 is rated to ±40 V from IN to SET or OUT, so every selected pulse exceeds it in the model. The screen's proxy uses CHARGE and omits internal pin dynamics and layout overshoot. The specified SMAJ28CA clamping endpoint is 45.4 V. The circuit depends on limiting current before D1. Scope the actual differential across U1, and check the high-voltage MOSFET's simultaneous VDS, current and pulse width against transient SOA at temperature. Avalanche energy rating alone does not establish survivability in linear mode. [LT3092 ratings](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=2), [fitted MDD SMAJ28CA](https://www.lcsc.com/product-detail/C113964.html), [Infineon Q2 SOA](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf#page=7).
- With Q2 shorted, the initial ±358 V step screen gives 66.7 V RECT, 66.5 V across the U1 proxy, 20.6 V Q1 gate and 15.7 A peak TVS current. The Q1 gate exceeds its ±20 V rating. The F1 and TVS models are isothermal and fault clearing remains unmodeled. Validate single-fault protective coordination, fuse interruption, MOV degradation and post-fault insulation for the installation's prospective current. The fast initial step and the 500 µs observation window are illustrative. [Vishay NFR25H fusing characteristics](https://www.vishay.com/doc?28737=), [fitted COV varistor](https://www.lcsc.com/product-detail/C317764.html), [Toshiba Q1 ratings](https://toshiba.semicon-storage.com/ap-en/semiconductor/product/mosfets/12v-300v-mosfets/detail.SSM3K341R.html).
- J2–J5 and test points share the bus-referenced circuit. The bridge and Q2 form a conductive path from the terminals to local circuitry. Keep contacts, indicators, external coil, debug and any accessible conductors within the product's verified insulation or behind an appropriate isolation barrier. Use an isolated setup for debug and validation. [ABB DALI wiring and insulation guidance](https://library.e.abb.com/public/a8eb46eacbf44916b333e45221ff7018/2CDC500043B0202_en_B_ABB%20i-bus%C2%AE%20KNX%20Flash%20%28.PDF%29%20_EN_.pdf#page=26).

## Reproduction and model limits

Run from this directory with Python 3 and ngspice-47.

```sh
python3 -B cross_review.py > cross_review_results.csv
baseline=$(mktemp -d)
cp run.py board.inc "$baseline"
python3 -B "$baseline/run.py"
cmp results.csv "$baseline/results.csv"
```

The [baseline](results.csv) runs 62 cases and 415 checks, and 26 checks fail: Q2 gate-source voltage below 5.5 V in five 16 and 22.5 V TX cases; half-bit and pattern timing at 22.5 V with the 2.7 V threshold; Q2 and Q1 peak current above 3 A in the mains-idle cases; Q2 drain voltage above 885 V in the 4 kV surge; and RECT and the U1 proxy above 40 V and TVS current above 8.8 A in the Q1-inert mains-idle, surge and EFT cases. [The 75 additional cases record 860 measurements](cross_review_results.csv) and reuse the baseline front-end models. Missing optional crossing measurements indicate the corresponding crossing was absent. The buck populations use behavioral averaged power conversion and a fixed 4 ms soft-start time. PFM bursts, inductor saturation, electrothermal effects, parasitic coupling and physical inrush waveforms still need measurement. IEC compliance, mains safety and fabrication readiness remain open.

## Sustained receive, rare transmit and power budget

The [extended sweep](power_sweep_results.csv) replaces the continuous 50%-low approximation with a Manchester start bit and 24 payload bits at 416.667 µs per half-bit. The repeated frame period is 34.833 ms, including 14 ms of settling after the bit cells, and the simulated bus is high for about 70.1% of the time. The receive-dominant case runs 230 frames over eight seconds and substitutes a local frame for every 28th frame. It then applies a 40 ms interruption at 10 V or a 100 ms interruption at the 9.5 V sensitivity corner. The energy model uses the original regulator/enable equations with a simplified charger, 65% and 50% conversion-efficiency assumptions, and 12 µA and 45 µA added STORE leakage. Corner runs reduce LT3092 current to its tolerance minimum and increase bridge/charge-path voltage loss. Traffic spacing and duty are stress inputs. [IEC 62386-101:2022 scope](https://webstore.iec.ch/en/publication/67777), [Renesas DALI application note on frame and settling timing](https://www.renesas.com/en/document/apn/rl78i1a-lighting-communications-using-rl78i1a-reception-rev300).

![V4B power sweep showing minimum STORE during receive and transmit and peak startup current by R2](power_operating_margin.svg)

| Repeated traffic and interruption with R44 2.2 kΩ | 150 Ω R2 | 174 Ω R2 | 180 Ω R2 |
| --- | --- | --- | --- |
| 10 V, 65% efficiency, 0.6 mA additional 3V3 load, 88 µF effective | STORE ≥7.04 V | STORE ≥7.02 V | STORE ≥7.01 V |
| 10 V, 65% efficiency, 1.2 mA additional 3V3 load, 88 µF effective | STORE ≥6.74 V | STORE ≥6.70 V | RUN deasserts |
| 9.5 V, 50% efficiency, 0.6 mA additional 3V3 load, 88 µF effective | STORE ≥5.39 V | STORE ≥5.35 V | STORE ≥5.34 V |
| Same 9.5 V/0.6 mA case, 176 µF effective | STORE ≥5.85 V | STORE ≥5.82 V | STORE ≥5.81 V |
| 9.5 V, 50% efficiency, 0.8 mA additional 3V3 load, 176 µF effective | STORE ≥5.67 V | RUN deasserts | RUN deasserts |
| 10 V or 9.5 V, 5 mA additional 3V3 load, 176 µF effective | RUN deasserts | RUN deasserts | RUN deasserts |

The table uses the lower modeled STORE minimum of both buck populations, rounded down to the hundredth of a volt. Aim for **≤0.60 mA average MCU and switched digital load during dense receive**, about 0.63 mA with modeled 3V3 housekeeping. Budget LED, NFC and flash writes separately and qualify event bursts and recovery. Select a C2 and parallel capacitors that provide at least 150 µF effective over temperature and bias for added interruption margin. With 180 Ω, the 9.5 V cold-start screen with the 0.6 mA load enables at 2.7 V and reaches 3.0 V in about 434 ms at 88 µF and 835 ms at 176 µF. The independent cold-start case with 5 mA load reaches 3.0 V briefly and then resets repeatedly. Larger storage adds hold-up and charge time. Sustained operation still depends on average harvested energy.

An image on the 24 MHz HSI/PLL in Range 1 that busy-polls TIM2 is the upper bound. ST's nearby Flash Run characterization is 3.55 mA typical at 16 MHz and 6.65 mA typical at 32 MHz before peripheral currents. The 5 mA scenario is a sensitivity point for it. At 4.2 MHz MSI/Range 3, ST lists 0.70 mA typical and 0.77 mA characterized maximum in Flash Run, and 0.15/0.24 mA in Sleep with Flash on before enabled peripheral currents. The [firmware](../firmware/README.md) runs from MSI in Range 2, captures comparator edges with a timer and sleeps between them. Measure effective current with active capture and busy bus traffic, and revalidate TX timing, wake latency and collision handling. [ST STM32L071 datasheet tables 29 and 33](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=65).

The all-local four-second TX endurance test at 10 V with a 1 mA additional load deasserts RUN at R44 = 2.2 kΩ with either 88 or 150 µF effective and R2 = 150 Ω. At the same nominal stress, 4.7 kΩ improves hold-up but lengthens the modeled unpowered foreign rise at 64 devices from 14.85 µs to 16.12 µs. The 6.8 kΩ candidate gives 18.29 µs. At 3.3 kΩ the modeled 64-device rise is 15.15 µs, but the all-local power profile still deasserts RUN at 150 µF. With 20.5 V, 100 nF and 4.25 V weak VDRV, none of the four values meets the 15 µs fall limit of the baseline TX checks: the local TX falls in 29.59, 25.89, 24.05 and 22.86 µs at 2.2, 3.3, 4.7 and 6.8 kΩ, against 6.42–6.60 µs with nominal drive. Keep 2.2 kΩ for receive-dominant evaluation and measure the aggregate unpowered network. In a separate all-local paced case, 174 Ω with 176 µF and 1 mA additional load sustains one local frame per 200 ms or 500 ms at 9.5 V/50% conversion efficiency, with STORE above 5.18 V at both intervals. The 100 ms interval fails that case. Apply power-aware pacing only to traffic whose release can be delayed under the protocol.

| R2 | LT3092 min/nominal/max (mA) | 22.5 V peak on 1 ms ramp, nominal / current maximum plus 80 µA parasitic input path (mA) |
| --- | --- | --- |
| 150 Ω | 1.592 / 1.670 / 1.749 | 2.281 / 2.447 |
| 160 Ω | 1.494 / 1.566 / 1.640 | 2.168 / 2.329 |
| 165 Ω | 1.449 / 1.519 / 1.591 | 2.116 / 2.275 |
| 174 Ω | 1.374 / 1.441 / 1.509 | 2.030 / 2.185 |
| 180 Ω | 1.329 / 1.393 / 1.459 | 1.977 / 2.130 |

No value in the table keeps the current maximum below 2 mA for the simulated 0.1 to 5 ms ramps: 180 Ω 1%, the lowest, exceeds it by about 130 µA, so it is not a recommendation for a 2 mA limit. It retains essentially the same 0.6 mA low-line hold-up as 174 Ω for continuous receive with rare local TX and the modeled low-power budget. At 1.2 mA and 10 V, 174 Ω retains more power margin, while the 180 Ω adjustable population loses RUN even at 176 µF in the modeled eight-second profile. From input capacitances, all five values show roughly 5.3–5.5 mA at a 10 µs applied ramp and 62 mA at 1 µs. Establish the required measurement window and actual hot-plug slew at J1. A fast-step instantaneous limit needs input transient engineering and validation beyond changing R2. Evaluate C2 fit and 3V3 current on both buck populations before locking component values. [UNI-ROYAL 180 Ω 1% 0603 listing](https://jlcpcb.com/partdetail/C22828).

Reproduce the 542 added cases and plot with `python3 -B power_sweep.py > power_sweep_results.csv` and `python3 -B power_plot.py` from `sim/`. The cases use simplified switch and charge-current models. The synthetic aggregate scales one load branch to represent identical units. Actual PFM power, cold-start MCU demand, contact/LED/NFC load, inrush, RX capture current and aggregate rising-edge margin require independent measurements.

## Current steps during local events

[64 added runs](event_power.csv) vary the digital current during the local event as well as its duration. Run `python3 -B event_power.py > event_power.csv` in this directory. The weak 9.5 V, 50% efficiency corner uses the minimum 180 Ω charge current and R44 at 2.2 kΩ. The load changes from 0.2 mA during boot to 0.30 or 0.60 mA as 3V3 rises. There are 211 frames with 8 local events every 28 frames. The last event is followed by a bus outage of 100 ms after that frame's settling interval. Each CPU current step begins 1 ms before local TX. The width is the total active duration including this lead time. The 45 and 100 ms steps extend into the following bus activity or outage. The zero-width case keeps the receive load during transmission. All cases include the driver load independently. These are assumed currents, pending hardware data.

**Prefer 0.30 mA RX and 1.5 mA total digital load during bursts of up to 45 ms for evaluation.** Both buck variants retained RUN with 88 µF effective storage, VSTORE ≥5.014 V and 3V3 ≥3.262 V. At 0.60 mA RX and a 5 mA active window of 24 ms both lost RUN even with 176 µF. An active step of 3 mA for 24 ms with 0.60 mA RX lost RUN at 88 µF but held at 176 µF. Always check RUN along with rail droop and TX drive. A larger reservoir delays cold boot. The RX-only image cannot send these events. A combined low-current interrupt-driven transmitter is still needed.

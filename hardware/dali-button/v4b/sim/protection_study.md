# LT3092 protection options

> Earlier design study. Numerical tables here predate C1 = 220 pF and the 300 kΩ strings. Use the [current simulation summary](README.md) for the fitted circuit.

The [study deck](protection_study.py) retains D1 and tests a 47 Ω resistor in series with U1 IN, between RECT and a new input node, with a BZT52C24-type Zener in reverse across that node and CHG. CHG is the junction downstream of the LT3092's R1 and R2 current-setting resistors and upstream of D2. The Zener bypasses the current-setting resistors and reverse conduction from STORE is limited by D2. The proxy IN−CHG includes approximately another 0.25 V over the positive IN−OUT differential under current regulation. The model does not resolve the SET and OUT pins separately.

The Zener approximation uses a 25.2 V upper knee at 5 mA, a 15 Ω series term, an assumed 50 pF junction capacitance and the temperature law of the board's fitted Zener. The listed MDD BZT52C24 part has a 60 Ω maximum dynamic impedance at the test current and 500 mW dissipation rating. This is a circuit-level sensitivity estimate. The pulse behavior and temperature coefficient need confirmation for the chosen part. [C173422 part data](https://www.lcsc.com/product-detail/C173422.html) and [SMCJ series datasheet](https://www.littelfuse.com/assetdocs/tvs-diodes-smcj-datasheet?assetguid=37388813-0d6d-4329-969b-1aa8b7614ac1).

## Differential surge, Q1 channel inert

Fitted worst-knee D1, empty STORE with initially biased Q2, 1 kV source. The original D1 fails the U1 absolute maximum at 42 Ω on the hot corner. A larger 28 V TVS with the same breakdown knee still has insufficient margin. The added local clamp leaves the D1 rating and voltage detector independent.

| Model | Temp. °C | Source Ω | Sign | U1 peak proxy V |
|---|---:|---:|---:|---:|
| SMAJ28CA | 25 | 2 | + | 44.30 |
| SMAJ28CA | 85 | 42 | + | 41.86 |
| SMAJ28CA | 85 | 2 | + | 45.60 |
| SMCJ28CA (fitted series term 0.155 Ω per leg) | 85 | 42 | + | 40.59 |
| SMCJ28CA | 85 | 2 | + | 43.73 |
| SMAJ28CA + local 24 V/47 Ω | −20 | 42 | − | 28.42 |
| SMAJ28CA + local 24 V/47 Ω | −20 | 2 | − | 29.35 |
| SMAJ28CA + local 24 V/47 Ω | 85 | 42 | + | 30.48 |
| SMAJ28CA + local 24 V/47 Ω | 85 | 2 | + | 31.41 |

For the local-clamp 2 Ω hot case the peak pulse current is 0.286 A, pulse energy in the Zener is 0.7 µJ, and the added resistor sees 3.9 W and 0.12 µJ. The measured modeled forward peak in D2 is 0.288 A. Use a rated pulse-capable resistor and verify the actual Zener pulse characteristic. The existing F1 2 Ω surge overload remains independent of the improvement to U1.

With the series resistor at −5% and the Zener series term increased to 30 or 60 Ω while preserving the 25.2 V knee at 5 mA, the 85 °C/2 Ω peaks are 34.21 and 37.31 V. The modeled clamp currents are 0.240 and 0.176 A.

A 33 V Zener from U1 IN to GND with 30 Ω modeled dynamic resistance and a 34.5 V worst knee gave 40.12 V with 47 Ω series and 38.62 V with 100 Ω at 85 °C/2 Ω. The differential clamp has greater modeled margin and avoids DC clamp current on a slow high bus below the overvoltage detector's maximum trip level.

## Normal operation comparison

At R2 = 120 Ω, 22.5 V, cold startup and 85 °C, the upper-parasitic current model gives 3.268 mA versus 3.249 mA with the local clamp at a 30 µs contact ramp, and 3.050 mA versus 3.047 mA at 50 µs. The 3 mA startup target remains a separate open point.
Including the fitted BZT52C24 tunneling leakage parameters in the new clamp model changes the latter results by less than 0.1 µA.

At 9.5 V, 50 mA source, the adjustable buck, 80 µF STORE and the slow driver corner, pre-frame voltages are 6.908/6.890 V at −20 °C and 7.810/7.794 V at 85 °C (original/local). The modeled regulated rail is 3.291 V in both. During a separate 16 V test with initial STORE = 13 V and 30 times the nominal D2 reverse leakage, IN−CHG reaches −1.33 V at −20 °C and −1.21 V at 85 °C with the local clamp. The 3 ms test ends with STORE above 12.969 V.

When the 230 V cold and 253 V powered misconnection lasts 1 s and the 10 V DALI bus is then restored, the added local clamp gives a recovered rail of 3.321 V and a TX low of 2.959 V with zero RX errors in the 16-bit forced analog frame in both cases. The U1 proxy peaks at 8.61 V and 11.91 V during the two runs. [Candidate mains measurements](protection_mains.csv).

For the [60 s comparison](clamp_msi_60s.csv) the additional load is 0.60 mA, R13 is 95.3 kΩ and the DALI return voltage is 16 V after cold 230 V and 10 V after powered 253 V. Both cases give a recovered 3.313 V rail, TX low below 2.959 V, and zero half-bit sample errors with imposed TX. Peak IN−CHG is 9.111 and 11.918 V respectively, versus 9.209 and 12.454 V for the [board without the clamp](mains_msi_60s.csv). The primary benefit is in the surge cases above. The 60 µs maximum step in this test targets long-term recovery. Use the separate cutoff and surge studies for short transients.

## Cutoff and surge metering

The [devices.py](devices.py) study uses R28 = 1 Ω, measures bridge forward current individually in all four legs, and reads the fitted and manufacturer MOSFET channel currents for SOA and thermal calculations. The terminal current includes displacement through device capacitances and is recorded separately. The `cold_prebiased` case applies 16 V DALI for 3 ms before mains while the storage capacitor initially starts empty. The new `cold` case starts unpowered. At 85 °C, the latter gives 7.44 µA channel current in the fitted model and 53.4 µA with Infineon's model during the 120 µs observation, versus 1.56 A of external port current for the Infineon model. The corrected 1 kV surge data covers both polarities with Q1 inert as well as the original cases.

All 35 cutoff cases in [devices.csv](devices.csv) were rerun at the original 20 ns maximum timestep, and all 12 surge cases were rerun. The B–D studies retain their previous data because their circuit parameters are unchanged. The largest fitted SMAJ28CA warm crest channel peak is 6.504 A, while the Infineon model gives 7.691 A. Their highest case-25 SOA ratios are 0.405 and 0.479. The maximum VDS is 623 V in the fitted model and 651 V in the Infineon model.

The Q3/C36 comparison with R28 = 1 Ω, immediate initial warm TX conditions and a −20 °C mains crest gives these fitted Q2 channel stresses.

| Q3 approximation | C36 | Peak A | Peak VDS V | Energy µJ |
|---|---:|---:|---:|---:|
| BC847B | 220 pF | 7.412 | 631.60 | 1.243 |
| BC847B | 2.2 nF | 7.405 | 631.59 | 1.243 |
| MMBT2222A | 220 pF | 6.538 | 621.35 | 0.976 |
| MMBT2222A | 2.2 nF | 6.529 | 621.28 | 0.975 |

Changing Q3 reduces peak stress in this case; the C36 change has little effect on the warm crest. The prebiased cold case represents a separate startup sequence.

A qualified mains and calibrated surge test is still required. This model keeps F1, RV1, bridge and semiconductors intact at fixed temperature, assumes the selected Zener curve and excludes parts' destructive failure or insulation breakdown.

## Available 100 kΩ high-voltage strings

[HV05W8F1003T5E, C414833](https://jlcpcb.com/partdetail/C414833) for R34–R36 and R38–R43 with [43 kΩ C8329](https://jlcpcb.com/partdetail/C8329) for R11 is an experimental set. R37 remains 47 kΩ. The [144 static RX corners](hv_sense.csv) give at least 35.43 mV at 6.5 V and 64.20 mV at 9.5 V. Five [slow trip cases](hv_trip.csv) shift from 27.19–30.52 V to 26.85–30.13 V. The [cold startup cases](hv_start.csv) at 22.5 V reach 3.268 mA at 30 µs and 3.050 mA at 50 µs, or 3.249 and 3.048 mA with the local Zener.

At equal terminal voltage a 300 kΩ chain dissipates 10% more than 330 kΩ. With the full 253 V RMS across the chain and equal sharing this is about 71 mW per 100 kΩ resistor. Check temperature derating, pulse energy, actual transient voltage sharing and detector leakage before changing the schematic. A higher limiting voltage alone does not qualify the parts. Run `python3 hv_option.py` from this directory.

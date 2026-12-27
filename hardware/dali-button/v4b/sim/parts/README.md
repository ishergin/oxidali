# Fitted D4, Q4, Q5 and rail divider

[results.csv](results.csv) repeats the 62 cases and 415 checks of [run.py](../run.py) with the parts of the [assembly list](../../assembly/bom.csv). It is run.py with [board_h100.inc](../board_h100.inc) in place of board.inc and the U1 voltage measured from `uin`, the substitution that [release_h100.py](../release_h100.py) makes. [holds.csv](holds.csv) lists the 23 failed checks. The [evidence set of the board](../h100/README.md) fails the same 23. [receiver_margin.csv](receiver_margin.csv), [tx_guard.csv](tx_guard.csv) and [tx_timer.csv](tx_timer.csv) come from the same substitution: 144 of 144 receive cases pass with at least 46.63 mV, and all 52 allowed starts pass with at least 1.808 µs.

| Position | Evidence set | Fitted |
| --- | --- | --- |
| D4 | BZT52C10, 9.5–10.5 V, 30 Ω, 0.1 µA at 7 V, 500 mW | BZT52C10, 9.5–10.5 V, 20 Ω, 0.2 µA at 7 V, 350 mW |
| Q4, Q5 | BC847B, 15 nA, gain 200–450 at 2 mA | MMBT2222ALT1G as Q3, 10 nA, gain at least 35 at 0.1 mA |
| R45, R46 | 196 kΩ, 62 kΩ, 3.329 V | 150 kΩ, 47 kΩ, 3.353 V |

## Slow over-voltage trip

DALI voltage at which the detector opens Q2, in volts. The 27 °C row of the fitted parts is in results.csv. The others come from copies of the model that are not in the tables.

| Temperature | Evidence set, lowest / typical / highest | Fitted, lowest / typical / highest |
| --- | --- | --- |
| −20 °C | 27.33 / 28.51 / 30.59 | 27.30 / 28.50 / 31.11 |
| 27 °C | 26.85 / 28.06 / 30.13 | 26.81 / 28.03 / 30.58 |
| 85 °C | 25.89 / 26.90 / 28.14 | 25.75 / 26.74 / 28.36 |

The lowest corner takes a 22.8 V zener and the high gain of the model. The highest takes a 25.6 V zener, 0.4 V above the data sheet, and a gain factor of 20. That factor is multiplied by 0.52 in the MMBT2222A model, so the fitted parts are tried at a gain of 10, below the guaranteed 35. At the data sheet limits, 25.2 V, 35 and 21 mV/K, the highest trip is 29.68 V at −20 °C.

D1 sees the voltage behind the bridge. At the highest corner that is 29.87 V at −20 °C and 29.64 V at 27 °C, against a lowest breakdown of 31.1 V at 25 °C. D1 carries less than 0.06 mA in every row. With 0.1%/K its breakdown falls to about 29.7 V at −20 °C, and the highest corner then draws 3.3 mA and 0.1 W from D1 before the trip.

The knee of the zener model follows the resistance limit at 5 mA, while the detector works at about 10 µA. At −20 °C and the data sheet limits a sharper knee moves the highest trip from 29.68 V to 30.74 V and a softer one to 29.26 V. Measure the trip on the prototype.

The model gives 632 mV of VBE at 1 mA and 25 °C and lets it fall by about 1.4 mV/K. Figures 13 and 14 of the [onsemi data sheet](https://www.onsemi.com/pdf/datasheet/mmbt2222lt1-d.pdf) show about 0.645 V and 2 mV/K. With a saturation current and an energy gap fitted to those figures the trip is 27.68 / 28.87 / 31.85 V at −20 °C, 26.90 / 28.12 / 30.67 V at 27 °C and 25.41 / 26.32 / 27.82 V at 85 °C. The 31.85 V corner stacks a zener above its data sheet, a gain of 10 and the cold breakdown of D1, which then takes 42 mA, 1.25 W and 3 mJ before Q2 opens. At 25.2 V and a gain of 18, about what Figure 3 leaves at −20 °C, the trip is 30.36 V and D1 stays below 0.06 mA. The effects add: with the sharp knee as well it is 31.70 V, and D1 takes 29 mA, 0.88 W and 1.7 mJ. D1 is rated for 400 W pulses, so a slow ramp does not endanger it, but at −20 °C it can conduct before Q2 opens.

## False trip

At a 22.5 V bus the Q2 gate must stay above 5.5 V. [devices.csv](../devices.csv) gives 8.76 V or more with typical Q3–Q5 leakage and 8.16 V or more with Q3–Q5 at the 10 nA limit, from −20 to 85 °C. With 80 mV less VBE on top, a copy of the model gives 7.38 V. The parts of the evidence set give 7.36 V in the same corner.

The weak point is the hot leakage of D5, for which the data sheet gives no limit. Ordinary doubling every 10 K from the 25 °C limit is 2.0–2.1 times the model at 85 °C. The gate at 85 °C and 22.5 V is then:

| D5 leakage | Q3–Q5 at 50 pA, model VBE / VBE of the figures | Q3–Q5 at 10 nA, model VBE / VBE of the figures |
| --- | --- | --- |
| 1.0 × model | 8.76 / 8.75 V | 8.16 / 8.08 V |
| 2.03 × model | 7.52 / 7.03 V | 5.67 / 0.57 V |
| 2.14 × model | 7.35 / 6.67 V | 5.01 / 0.43 V |

So a detector with both leakages at their limits can open Q2 at 85 °C on a 22.5 V bus, and the button stays off until it cools. At 75 °C the same corner leaves 8.28 V. The evidence set has the same weakness: 5.04 V and 3.73 V with 15 nA in Q4 and Q5 and the model VBE. Measure DETB at 22.5 V and 85 °C before relying on the detector on a hot board.

## Other effects

- Gate bias in TX at 9.5 V and 85 °C is 5.82 V with typical transistor leakage and 4.67 V with every leakage at its limit, see [devices.csv](../devices.csv). RDS(on) stays at 1.30–1.35 Ω and the bus low at 2.90–2.92 V against 4.5 V.
- D4 carries at most the current of R29–R31, tens of microamperes on the bus. That is under 6 mW of its 350 mW.
- The rail stays within 3.349–3.365 V and reaches at most 3.380 V after start-up with nominal parts, see the [switching model](../buck_h100.md).

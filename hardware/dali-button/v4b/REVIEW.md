# DB4B review: proposals and open points

This file lists what an independent review of the schematic, the board and the test firmware proposes and what it leaves open. Each entry names its evidence. Nothing here changes the bill of materials by itself.

## Decided

- **Surge level.** The board is stated for a 1 kV differential surge. F1 is NFR25H 3.3 Ω and carries the whole surge current, because RV1 sits behind it. Its single-pulse limit is about 300 W at 50 µs: 1 kV through 42 Ω is inside it, 2 kV is not, and the 4 kV screen in [fault_review.md](sim/fault_review.md) loads it with about 70 A. The 4 kV rows remain a stress screen of the parts behind F1, not a claim. The datasheet gives F1 no breaking capacity at 230 V AC, so it is not a rated mains fuse.
- **LDO variant.** U3, C4 and C5 are gone on purpose; the board has one supply variant.

## Proposed part changes

| Part | Now | Proposed | Reason | Cost of the change |
|---|---|---|---|---|
| D1 | SMAJ28CA | SMAJ24CA | SMAJ28CA clamps at 45.4 V at 8.8 A, above the ±40 V limit of U1 from IN to SET and OUT. SMAJ24CA clamps at 38.9 V at 10.3 A and stands off 24 V, above the 22.5 V bus. | Same package. Rerun `sim/run.py`, `fault_screen.py` and `mains.py` with the lower knee; check the leakage at 22.5 V and 85 °C. |
| R29–R31 | 3 × 330 kΩ | 3 × 220 kΩ, same HV05 series | At a 9.5 V bus about 2.9 V is left across the gate bias string, 2–3 µA. D4, the gate of Q2 and the collectors of Q3–Q5 leak into that node, and none of them has a hot maximum in its datasheet. 660 kΩ gives 4.4 µA. | Same footprint. Each resistor stays inside 400 V. Bias current at 22.5 V rises by about 6 µA; rerun the current budget and the mains cases. |
| Y1, C39, C40 | 12.5 pF crystal, 18 pF | 7 pF FC-135, about 10 pF | The 12.5 pF crystal has a critical transconductance of 2.16 µA/V at 70 kΩ. Only the highest LSE drive of the STM32L071 (2.7 µA/V) starts it, a margin of 1.25. The 7 pF part needs 0.76 µA/V and starts at the second-highest level (1.7 µA/V) with a margin above 2, at a lower oscillator current. | Same footprint. Recompute the load capacitors for the measured stray capacitance. |

## Open points that need a measurement

- **Cutoff of Q2 on a mains connection.** [cutoff.csv](sim/cutoff.csv) gives at most 1.92 A, 407 V and 0.2 mJ in Q2, a sub-microsecond event that sits far inside the safe operating area (about 1 A at 400 V for 10 µs). The margin rests on a level-1 MOSFET and generic BJT models without package or track inductance. Repeat the case with the manufacturer's model of IPD95R1K2P7 and series inductance, then confirm on the bench with RECT–GND and the drain of Q2 on a scope.
- **Over-voltage detector at a 22.5 V bus.** D5 sees about 20 V, between its 19 V leakage test point and its 22.8 V minimum zener voltage, and Q4 and Q5 conduct from 1–2 µA. Measure DETB at 22.5 V from −20 to 85 °C; BZT52C27 or a lower R37 is the remedy.
- **Start-up dip.** Charging the 3V3 capacitors pulls STORE from about 5.15 V to about 4.5 V against a falling threshold near 4.3 V. A restart loop that recovers by itself is possible at tolerance limits.
- **LT3092 compensation.** The input of U1 sees 2.5–3 nF, inside the range where its datasheet asks for less than 1 nF, more than 1 µF, or a series RC. Check on a real cable and supply; a series RC footprint from IN to OUT would allow a fix without a new board.
- **STORE at a 9.5 V bus.** The plateau is 6.35–6.85 V, so the 7.2 V immediate-retry level is never reached there and a retry waits for the 250 ms recharge.
- **L1.** No manufacturer datasheet was found for SWPA3015S6R8MT; the 850 mA figure of the distributors is not qualified as saturation or heating current.

## Board

- The project file carries no net class and no high-voltage rule. After an edit in the editor only `checks/verify.py` and `checks/copper.py` show a lost spacing; the native DRC stays green.
- The pads of J2 are 0.175–0.225 mm from C6 and C34, and STORE is next to NRST. Solder the header only if needed, or use probes.
- The lands of Q2 are stretched; with the lead at its length limits the heel has no fillet. Check a sample and the placement preview, because the footprint origin is not the centre of the package.
- The copper checks measure copper against pads. Bodies of through-hole parts are covered only for F1 and RV1.

## Firmware

- The interrupt handler outlasts a half bit at the real clock rate; see [firmware/README.md](firmware/README.md).
- A stale clock calibration is accepted again for 1.6 s every 71.6 minutes after the crystal stops, because the age is a wrapped 32-bit difference.
- The edge polarity is derived by toggling and never compared with the pin, so one missed edge inverts reception until reset.
- The collision windows and the receive windows sit on the limits of IEC 62386-101 tables 18 to 24 without allowance for the 4 µs resolution of the input filter.

# V4B input inrush and hot-plug review

> Earlier design study. Numerical tables here predate C1 = 220 pF and the 300 kΩ strings. Use the [current simulation summary](README.md) for the fitted circuit.

The 38 mm build uses R2 = 120 Ω, R28 = 1 Ω, C1 = 2.2 nF, the 07D431K MOV, MDD ABS10 and IPD95R1K2P7. The whole-board target is 3 mA at J1 during startup. Across the selected temperature and tolerance cases, [controlled ramps](current_budget.csv) of 50 µs stay at 2.947 mA or below through 70 ms except the two cold cases at 22.5 V and 85 °C, which reach 3.050 mA, and six 30 µs cases at 22.5 V exceed the target, up to 3.268 mA at 85 °C reversed. Fast connection remains an open electrical limit. The controlled-ramp result is conditional on the applied waveform and cannot be extended to arbitrary bus contacts or signal transitions.

## What the current probe measures

The zero-volt sense source is in series with J1 before the modeled terminal capacitance, wiring inductance and F1. The measurement records positive current from the source into the unit in the applied polarity. It excludes current returned to the source from the reported positive-charge integrals. Separate probes record MOV capacitance, bridge, C1, D1 and U1 branch current peaks. Branch peaks occur at different times, so summing the peak values would overestimate the simultaneous terminal peak. A Kirchhoff current residual checks J1 against the F1 and pad-capacitance branches.

The 115 pF calibration gave 25.88 mA at the midpoint of a 22.5 V/0.1 µs drive, versus 25.875 mA analytically. The integrated charge was 2.586 nC, versus 2.588 nC expected. At 1 µs, the midpoint was 2.587 mA. The raw peak at a sharp PWL breakpoint includes solver and fixture response. A fourfold timestep refinement changes selected board peaks and the 1 ms charge by less than 1%. Use the stated precision as an engineering screen.

## Capacitance and test conditions

- The COV 07D431K datasheet lists 115 pF and a 275 V AC rating. The nominal model uses 115 pF directly at the line side of the bridge, with 145 pF as a sensitivity. A 22.5 V ramp in 0.1 µs puts about 25.9 mA into just the 115 pF shunt before dynamic source loading. At that slew, a 2 mA or 3 mA limit allows approximately 8.9 or 13.3 pF across a directly driven port. [COV varistor series datasheet](https://atta.szlcsc.com/upload/public/pdf/source/20181114/C317830_B627E982DDED4AD6E6F66711EAFE74E6.pdf#page=12).
- The MDD ABS10 specifies approximately 13 pF per junction at 4 V. The fitted diode takes a 34 pF zero-bias capacitance parameter, scaled to a 23.3 pF junction for approximately 11.7 pF at 4 V, and 45 pF for sensitivity. For the selected MDD SMAJ28CA, a production capacitance limit was unavailable. The model uses two nonlinear junctions in series, each with 490 pF at zero bias (about 245 pF at the terminals), and 980 pF per junction for sensitivity. This brackets the scale of comparable SMAJ bidirectional curves and is subject to measurement on the fitted lot. [MDD ABS10 datasheet](https://datasheet.lcsc.com/datasheet/pdf/b613c3587cc45abe0760b7c155d1bb59.pdf#page=1), [fitted TVS identification](https://www.lcsc.com/product-detail/C113964.html), [ST representative SMAJ capacitance curves](https://www.st.com/resource/en/datasheet/smaj28a.pdf#page=4).
- Q2 is a subcircuit fitted to the IPD95R1K2P7 datasheet Rev 2.1, with voltage-dependent Cgd and Coss charge functions. Cgd is scaled by 0.5 to match the small-signal Crss curve (Diagram 14), which the Infineon vendor model confirms. The drain charge is about 45.9 nC from 0 to 400 V, against the Infineon 120 pF time-equivalent capacitance, and about 41.7 nC over the first 22.5 V; the drain capacitance is about 6.2 pF at 400 V, compared with the published typical 7 pF. The high sensitivity scales the Q2 capacitances by 1.39. The alternative 2 Ω IPD95R2K0P7 scales them by 0.67, about 30.8 nC to 400 V, against its published 81 pF time-equivalent capacitance. Bench validation remains needed. [IPD95R1K2P7 electrical and capacitance characteristics](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf#page=5), [IPD95R2K0P7 datasheet](https://www.infineon.com/dgdl/Infineon-IPD95R2K0P7-DataSheet-v02_03-EN.pdf?fileId=5546d462636cc8fb016436fe9ce05009).
- The nominal fixture uses 3 Ω source resistance, 100 nH modeled board/lead inductance and 2 pF terminal capacitance. The high sensitivity uses 1 µH, 5 pF and an 80 µA parallel input path at 22.5 V along with the higher semiconductor and MOV capacitances. The LT3092 is set to the 2.184 mA high-current corner for R2 = 120 Ω. Separate tests apply reverse polarity, 42 Ω source resistance and a 250 mA current-limited source. Warm drive tests reach steady state at 22.5 V before holding the applied source at zero for 100 µs or 5 ms and then ramping it back. The contact tests instead switch an external charged line through 200 nH and 1 Ω into J1, with the warm board prebiased at STORE = 14 V. The immediate current can draw from external line capacitance even when the supply itself is limited. [LT3092 datasheet](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=4), [DALI Alliance bus current context](https://www.dali-alliance.org/data/downloadables/3/4/8/dali-quick-start-guide_public-v1_1_april-2023.pdf#page=5).

## Input peak and hold-up results

Positive peak at J1 for the retained component values and 22.5 V applied ramps. The high sensitivity combines stated model assumptions. The 0.1 µs values above 250 mA apply to the Thevenin source and can be clipped by an independent source limit.

| Applied rise | Cold nominal | Cold high sensitivity | 5 ms interruption, high sensitivity |
| ---: | ---: | ---: | ---: |
| 0.1 µs | 496 mA | 619 mA | — |
| 1 µs | 49.0 mA | 74.3 mA | — |
| 10 µs | 5.71 mA | 6.97 mA | 8.16 mA |
| 20 µs | 3.48 mA | 4.18 mA | 3.86 mA |
| 30 µs | 2.70 mA | 3.25 mA | 2.69 mA |
| 40 µs | 2.25 mA | 2.77 mA | 2.11 mA |
| 50 µs | 1.82 mA | 2.46 mA | 1.75 mA |
| 70 µs | 1.32 mA | 1.88 mA | 1.35 mA |
| 100 µs | 0.94 mA | 1.34 mA | 1.05 mA |
| 1 ms | 0.11 mA | 0.19 mA | 0.42 mA |
| 5 ms | 2.83 mA | 2.92 mA | 0.37 mA |

These measurements cover the first transition and at least 1.2 ms. For shorter ramps, Q2 subsequently reaches 4.2 V gate drive after about 3.97 ms at 22.5 V and 10.29 ms at 10 V. Through 70 ms the 22.5 V baseline and upper models give 2.82–2.84 and 2.90–2.93 mA peaks after 1 ms and late averages of 2.26 and 2.34 mA. At 10 V the later upper peak is 2.26 mA. The cold 0.1 µs baseline delivers 40.5 nC in 1 µs and 141 nC in 1 ms. A separate [stress sweep](current_budget.py) adds temperature, resistor drift and a widened LT3092 offset allocation and reaches 3.268 mA over the controlled cases. At 22.5 V and 85 °C the board charges at 2.40 mA and peaks at 3.05 mA after the edge.

The 100 nF source-side contact model gives 1.186 A peak cold and 0.508 A prebiased. Integrated positive charge over 1 ms is 165 nC and 2.29 µC. See the separate [distributed cable model](linked.md) for 16 V, 10 nF and frame integrity. Source impedance, inductance, contact behavior, line capacitance and probe bandwidth affect the first peak.

## Design changes evaluated

- **Smaller C1.** At 10 µs, the 470 pF and 220 pF upper cases reach 5.44 and 5.16 mA cold, against 6.97 mA with 2.2 nF. With 220 pF, 5 ms off and 10 µs return, the model reaches 6.35 mA, against 8.16 mA with 2.2 nF. Retain the 2.2 nF value pending surge and immunity tests. [LT3092 limits](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=2).
- **C35 and R32.** Raising them to 47 nF and 470 kΩ with 220 pF C1 delays Q2. The capacitances on the line side still draw current immediately.
- **Smaller Q2.** The IPD95R2K0P7 estimate still reaches 4.57 mA in its nominal cold 10 µs case. Its greater channel resistance also affects the TX low level.
- **MOV/GDT.** Even an unignited 5 pF circuit yields 4.85 mA at 10 µs in the upper case. A timed GDT model and protective coordination would be needed before substituting it. [Eaton MOVGT](https://www.eaton.com/content/dam/eaton/products/electronic-components/resources/data-sheet/eaton-movgt-integrated-mov-gdt-device-data-sheet-elx1161-en.pdf#page=2).

The local TX comparison at 12, 16 and 20.5 V uses an imposed weak 4.25 V drive and a 250 mA modeled source limit. Use the [powered driver sweep](linked.md) for actual modeled VDRV, command timing and feedback.

The fixture should use isolated instrumentation and record both terminal current and differential voltage at J1 at bandwidth sufficient for the chosen fastest rise. Measure cold, after short and long interruptions, at both polarities and while the upstream bus carries traffic. Report peak and positive charge over 1, 10, 100 and 1000 µs, plus the settled charging peak. Apply the applicable DALI test procedure separately. The earliest fixture windows above are project characterization and do not establish a standard measurement filter. Fabrication release still depends on independent HV fault, clearances, EMC and receiver timing verification.

Run `python3 -B inrush_screen.py > inrush_results.csv` from `sim/` with ngspice 47. The [398 cases and 4,850 measurements](inrush_results.csv) include calibration, source and polarity sensitivity, slower time windows, contact closure, local TX timing, foreign-edge timing, surge and mains stress screens. The baseline netlist stays as a separate input. Models retain nominal temperature, omit real operating firmware and use synthesized device and fixture parasitics. Tests characterize comparative behavior and require calibration against the actual board.

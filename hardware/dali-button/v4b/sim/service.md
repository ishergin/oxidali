# DB4B recovery and bus timing

**Engineering test only.** The installation fault is 230 V RMS at 50 Hz across DA and DA for up to 60 seconds, with 253 V as a higher test point. The goal is automatic service after correct reconnection, without replacing F1. The modeled cutoff stays intact. Nobody needs to short Q2 on a prototype. The [independent internal failure study](fault_review.md) explains the remaining consequences of a drain-to-source short.

## Current limiting and pulse stress

R28 increased from 0.56 Ω to 1 Ω. It gives Q3 more base drive for the same excessive return current, discharging Q2's gate earlier. Its drop at 250 mA increases by 110 mV. This is separate from the LT3092 charge setting and [fast terminal inrush](inrush_review.md).

The [108 short cases](cutoff.csv) compare the two shunts at 253 V, through 0.5 Ω and 1 µH, cold, idle and with Q1 driven. Contact uses a 200 ns ramp at 45° increments from the crest, plus 50 µs ramps at both crests. The 120 µs window covers connection only. An input near the zero crossing reaches crest later. The alternate Q2 charge law combines 7 pF with 45.2 nC × tanh(V/12.77 V) and 1 pF residual, approximating the published transition charge. Cgd is separately represented. This sensitivity law and the original constant capacitance are simplified approximations. The measured peak of positive drain-port power includes displacement current and is not a junction temperature or channel SOA result.

| Charge-law maxima over each group | R28 = 0.56 Ω | R28 = 1 Ω |
|---|---:|---:|
| Q2 port power | 497.07 W | 278.52 W |
| Positive port energy over first 120 µs | 199.10 µJ | 154.74 µJ |
| Q2 port current | 1.915 A | 1.886 A |
| R28 peak power | 1.98 W | 3.38 W |
| R28 energy | 21.50 µJ | 12.81 µJ |

Verify repetitive and single-pulse resistor limits, Q3 pulse current (up to 109 mA in this sweep), MOSFET SOA, actual gate amplitude and overshoot over temperature and production spread. Check the full simultaneous trajectories. Separate column maxima occur at different times. [Infineon IPD95R1K2P7](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf#page=5) · [R28 ordering reference](https://jlcpcb.com/partdetail/18616-1206W4F100KT5E/C17928)

## Sixty seconds and return to DALI

The [four full-duration simulations](mains.csv) use the averaged buck with 88 µF STORE, 0.30 mA additional regulated load and 100 nF of line capacitance. The cold run applies negative crest, 230 V then 16 V DALI. The other starts powered with 13 V STORE, applies positive crest, 253 V then 10 V DALI. DALI returns 10 ms after disconnection. The 60 µs maximum timestep is used for the whole-duration study, with adaptive stepping at transients. For fast edges also consult the 20 ns connection sweep and [shorter fault cases](fault_results.csv).

- In the last 40 ms of mains, the maximum absolute Q2 gate-source voltage is below 0.55 V. The maximum average per-element power is 21.3 mW in the startup chain, 53.1 mW in the detection chain and 27.0 mW in the receiver chains. Average modeled MOV loss is up to 2.24 mW. Thermal runaway, arcing, fusing and wear are absent from the simulation.
- The RX return and sensing paths still conduct. STORE reaches 23.99–24.00 V near the D7 clamp. The rail can stay up or start during miswiring. Check D7 tolerance and current, the ADC divider and [U2's 28 V supply limit](https://www.analog.com/en/products/max16052.html). Never rely on firmware or an unpowered MCU for insulation or blocking.
- A forced 16-bit 0x01A0 stimulus after 0.95 s tests the analog path. It is independent of the MCU interlocks. All 34 RX half-bit samples agree per run. Low at J1 is at most 3.214 V. The minimum regulated rail during the final 100 ms is 3.292 V fixed or 3.321 V adjustable.
- The [eight residual-charge cases](residual.csv) independently initialize STORE at 24 V and use a 100 ms 253 V exposure. At 0.95 s after DALI return, STORE remains above the TX inhibit threshold. It falls through 21 V after 1.646–1.683 s at 88 µF and 3.283–3.357 s at 176 µF. The later test frame at 9 s has matching echo in all eight. These timings depend on load and initial state. The production image also requires valid clock, ADC and arbitration. The injected frame is a diagnostic, not the first actual firmware TX.

## Bit timing

[231 repeated-pattern measurements](bit_timing.csv) apply 11011001 and evaluate all measured intervals at the 8 V crossing for seven scheduling choices. The first 21 corners per choice use the baseline 5 V stimulus. An additional 12 combine 100 nF, 2.7 V Q1 threshold, 120 Ω driver resistance, 100 nF effective coupling, 3.465 Ω F1, four drive levels and three bus voltages.

The original 416 µs symmetric schedule produces a 399.33 µs low in the repeated pattern. The previous 417 µs nominal half with release delayed 6 µs produces 405.53–428.65 µs singles and 822.87–844.86 µs doubles at the first 21 corners. Only the release edge is shifted. Increasing the delay to 8 µs failed the 8 µs sampled same-start arbitration interval test. With the fixed 6 µs offset, four weak-drive cases still exceed a timing window, including 434.11 µs at 22.5 V/4.8 V. At 22.5 V/4.25 V the low reaches 384.81 µs. Check actual U6 source impedance, VDRV, cable, comparator, contact and clock variation. The MCU GPIO-only timing test cannot detect these analog failures. [Firmware tests](../firmware/README.md) · [IEC 62386-101](https://webstore.iec.ch/en/publication/67777)

The [R8 sensitivity](driver_sweep.csv) uses the old fixed schedule. At 3.3 and 3.6 kΩ the shortest modeled falling edge drops below 3 µs. At 3.9 kΩ it is 3.010 µs, with negligible margin. Even at 3.3 kΩ two 4.25 V timing cases fail. Keep 4.7 kΩ for now. The weak-drive rows contain only repeated intervals. Edge times use the separate baseline TX waveform at 12 V and above.

The [current comparison](bit_feedback.csv) probes the first U7 echo, adds the modeled 24 µs filter and applies the same release rule as the firmware. All 33 cases pass the interval screen. Minimum margins are 10.51 µs in the base set and 2.83 µs in the weak set. The 4.25 V drive is externally imposed. See [closed-loop tests](linked.md) for the actual power path, receiver and host replay.

## Reproduction

Run in this directory with ngspice 47. The last command deliberately reports an open release gate for the fast-start case. The full-duration calculation can take several minutes.

```sh
python3 -B mains.py > mains.csv
python3 -B mains.py --residual > residual.csv
python3 -B cutoff.py > cutoff.csv
python3 -B bit_timing.py > bit_timing.csv
python3 -B bit_feedback.py
python3 -B driver_sweep.py > driver_sweep.csv
python3 -B inrush_screen.py > inrush_results.csv
python3 -B current_budget.py
python3 -B service_check.py
```

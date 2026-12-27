# H100-P1b routing and simulation review

**Engineering hold.** The 38 × 38 mm board passes the configured schematic, netlist, board and spacing checks. The [export audit](../fabrication.txt) reports no free track endpoint and no narrow pad connection. The electrical model also reproduces [23 out-of-range checks](../../sim/h100/holds.csv) in the 415-limit engineering regression. Do not interpret ERC, DRC or intact-device recovery as mains qualification.

## Copper

The native project and Gerber export agree within a 2 µm geometry comparison tolerance on track, via and pad artwork. The agreement threshold allows for aperture rounding. The [route table](../routes.csv) sums segment centerlines. No diagonal departs from the 45° grid. The four layers include 522 top tracks, one shaped GND pour, 73 inner signal tracks and 168 bottom tracks. There are 110 plated vias and 25 through-hole pads. The separate via drill file matches the via subset of the through drill file in both diameter and location. Via to PTH drill separation is at least 0.680 mm.

| Measurement | Result |
|---|---|
| Nominal copper thickness in the drawing | 35.0 µm outer, 15.24 µm inner |
| Signals, feedback, oscillator | 0.16 mm |
| 3V3, STORE, GND tracks | 0.22 mm and wider, with short 0.20 mm segments in 3V3 and GND |
| DALI terminal pair, BRM, HVS and SW | 0.36 mm |
| RECT | 0.30 and 0.36 mm |
| Via pad, drill, annulus | 0.50 / 0.30 / 0.100 mm |
| Minimum drill separation for vias | 0.392 mm |
| Via drill to unrelated track | 0.270 mm |
| PTH drill to unrelated track | 0.570 mm |
| Ordinary copper clearance outside the pour | 0.1531 mm |
| Full voltage spacing | 2.5050 mm for a 2.5000 mm project target |
| Copper to board outline | 0.3181 mm |

The active 1 oz profile specifies a 5 mil minimum track. Compare the [fabricator's capabilities](https://jlcpcb.com/capabilities/pcb-capabilities) and verify the ordered stackup separately. The [detailed measurements](../verification.txt) include all four spacing tiers. The tightest full-voltage pair is C36.1 and D1.1. R36.2 to RUN on Inner2 measures 2.6450 mm in projection. This is an internal geometric screen. Actual creepage and insulation depend on the assembled product.

The exported Inner1 GND region measures 561.82 mm² including the thermal spokes and before drilling. There is one connected region. Twenty GND vias and three through-hole pads touch it. C2.2 and the remaining three GND vias connect by traces outside that region. Its nearest unrelated through contact is 0.2565 mm away. The nearest full-voltage projection is 2.6423 mm at D5.2. All 72 nets also connect without counting the pour.

The pour stays at least 0.50 mm from the board edge. The [centerline projection](../plane.csv) covers the entire length of both oscillator nets, FB and SW. Gaps including via antipads span 3.79 of 13.20 mm for RX, 5.13 of 16.37 mm for TX and 2.54 of 7.25 mm for ADC. The calculation merges overlapping strokes per layer. The resistance column instead sums all raw segments in series, including branches and duplicates. Counting DA_A, DA_F, DA_B, RECT, BRM and HVS this way gives 143 mΩ at nominal copper thickness. At 250 mA this corresponds to 35.7 mV and 8.92 mW, excluding joints, return, vias and parts. This illustrates scale only. It does not give the actual two-terminal resistance.

## Layout findings

- The board has 763 segments. The STORE line ends at its via and enters TP2 directly, and the tracks to U6.1 and U9.8 enter their pads at full width. The 0.15 mm neck check of the export audit is an additional design review criterion next to the basic trace width.
- The lead lands of Q2 are 2.4 mm long, so a nominal package keeps 0.19 mm of land behind the heel. The shortest package can still end past its pads. Check a sample.
- The J1 holes are 1.6 mm with a 0.325 mm ring. They take solid wire up to 1.5 mm².
- No solder mask web is below 0.10 mm. The narrowest are 0.1004 mm at C10.2 next to R17.1 and R17.2, 0.1017 mm at C6.1 next to R46.2 and 0.1035 mm at C38.2 and C37.2 next to D9.
- C6 is on the U4 side with a direct top connection. SW, BST and FB stay on top with no vias. U4.5 to L1.1 is 1.70 mm center to center. The FB network totals 4.04 mm. C8 and C9 share one GND via of their own, 1.2 mm from C9. There is no continuous bottom thermal plane. The [AP63200 layout guidance](https://www.diodes.com/datasheet/download/AP63200-AP63201-AP63203-AP63205.pdf#page=15) recommends thermal copper and vias for the 2 A application. This board is intended for a milliamperes-scale load. Check actual ripple, switching noise and load-step behavior.
- Q2 reaches the ground plane via a 9.20 mm top run and 7.92 mm bottom run to the via near U4. The trace-only estimate is 38 mΩ with 35 µm copper and 0.01724 Ω mm²/m resistivity. The [40-case sensitivity sweep](../../sim/layout_return.csv) adds a lumped R/L at the Q2 drain. It excludes the startup transient from TX measurements. With 0–60 mΩ and 0–30 nH the maximum sampled LOW is 2.974 V. The maximum shift relative to the ideal return is 15 mV and 0.024 µs in the first pulse width. Fault cases are sensitivity controls. The R/L values are assumptions. This model cannot predict distributed ground bounce, thermal damage or insulation breakdown.

## Final simulation

- The [C3 and ADC study](../../sim/c315/README.md) reproduced 105 fitted starts out of 683 combinations, a lowest STORE valley of 4.828 V, 14 cold starts, 65 separate [converter cases](../../sim/buck_h100.md) and 66 ordinary ADC eligibility checks with the fitted divider. At 9.5 V, 88 µF and 0.8 mA the output reached 3 V after 345–347 ms idle or 449–455 ms with P3 traffic.
- The 72 input tests at 30 and 50 µs ramps peak at 2.942 mA. At 10 µs the peak reaches 5.205 mA with up to 9.60 µs above 3 mA. All these occur before the C3 delay can affect the result. In 107 live-contact runs the 10–90% rise is 23–718 ns and modeled peak current 66–926 mA. These geometry-independent cable and contact models do not prove compliance. All 156 insertions and six open references preserved the test frame. All six intentional shorts corrupted it. On the weakest source a 9.5 V threshold already fails in the 9.5 V open reference.
- In the energy model 3400 frames over 82.12 s left a 3.308 V minimum rail and 6.048 V STORE at 0.8 mA output load. At 1 mA STORE drops to 5.992 V and can defer TX. The [supply table](../../sim/c315/reserve.csv) has three dips below the start threshold with a stable rail and two rail collapses. See the [R47 comparison](../../sim/r47/README.md). Six of eight regular 1.2 mA profiles fell below a 3 V output.
- Both receiver sets (144 and 432), 108 insertion phases and 52 allowed TX starts passed. At 9.5 V and −20 °C the [Rust ARM replay](../../sim/c315/README.md) converged in four passes on 44 transitions, receiving 01A0 and sending 828002. The minimum timing margin was 8.41 µs in the system replay and 8.43 µs in the ADC replay. All 72 compensated replies and [eight ARM reply cases](../../sim/c315/arm/reply_arm.csv) passed with 2.68 and 1.25 µs minimum margins respectively. Nine of 36 uncorrected controls failed. Collision breaks were 1325–1328 µs with 4.342 ms immediate replay gap and about 16.93 ms after deferral.
- Simulated standalone DALI timer responses used 536 of 1371 cycles at 4.194304 MHz and 446 of 1238 at 3.7888 MHz. ADC pair gaps stayed below 15.02 ms. At 2 MIPS, sequential provisioning and DALI succeeded, including a 48-byte NFC record, three received frames and one event. The simultaneous stress run on the same image received three frames but reported NFC_POWER_LOW and missed TX. See [H100 reproduction](../../sim/h100/README.md). The simulated peripherals do not replace timing tests on silicon.
- Host firmware tests, 116 simulator tests, five converter checks, eleven geometry tests and three placement checks passed. The retry check now considers an ADC update during recovery. In the observed retry, a 7200 mV reading was followed by 7125 mV, then 7155 mV for an ordinary transmission. Firmware and recovery thresholds did not change.

## Protection and open issues

The [23 flags](../../sim/parts/holds.csv) include five gate voltage and four timing checks in open-loop TX, six mains current checks, one 4 kV check, one unpowered Q1 edge stress at 64× excitation, and six checks with Q1 protection deliberately inactive. The 358 V, 0.2 µs step reached 6.10 A at Q2 and 6.09 A at Q1. The 3 A screen is an engineering target. The regression measured 927 V against 885 V at Q2 under 4 kV, a level the board [does not have to pass](../../REVIEW.md#decided). The [separate pulse study](../../sim/hvcheck.md) reached 941.3 V and 4.61 mJ modeled avalanche energy at −20 °C. Evaluate the [Q2 safe operating area](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf#page=7) on the actual waveform.

At 1 kV and 2 Ω the 85 °C combined-wave model reaches 31.21 A and 30.52 mJ in F1 at 2, 5 and 10 ns maximum steps, about 10.4 times the regular-pulse chart screen. The [Vishay NFR25H chart](https://www.vishay.com/docs/28737/nfr25.pdf#page=5) does not establish single-shot survival. The separate prebiased case gives 806.5 V and 5.18 A at Q2 and 29.32 A through F1. A separate injected D5 open gave 774 mJ in the Q2 channel over 10 ms and failed the thermal screen.

## Recovery and disposition

The [60 s runs of the evidence set](recovery.csv), repeated with the fitted parts in [hvcheck.md](../../sim/hvcheck.md), used a 10 ms disconnect and a forced 34-half-bit 01A0 pattern 950 ms after reconnect. Both recovered to a minimum of 3.31323 V over the last 100 ms with zero mismatches. After 230 V at the zero crossing, prepowered at −20 °C, the 16 V bus had 3.023 V sampled maximum LOW. Q2 reached 309.25 V, its average power during exposure was 61.93 µW and STORE peaked at 22.719 V. After 253 V at crest, initially unpowered at +85 °C, the 10 V bus had 2.897 V maximum LOW. The corresponding peaks were 355.58 V and 24.084 V with 138.62 µW mean Q2 power. The driver supply stayed above 4.8159 V in both readback windows. The simulation assumes electrically intact devices and forces the transmit signal separately from firmware.

The streaming ngspice 47 script used p2 and vgs2 as both vector and scalar names. Distinct result names preserve both waveforms. A regression covers this conflict. Independent integration and sampling of both raw transients confirmed the measurements. The audit rejects missing corners, incomplete measurements, failed rail and invalid bus levels.

Verify inrush, TX intervals under heavy load, switching ripple and the 9.5 V reserve on hardware. Leave wiring-fault and surge qualification to an equipped test laboratory. The [audit record](index.json) retains the engineering hold.

## Reproduction

Use a clean copy for simulation. Run the [current C3 and ADC suite](../../sim/c315/README.md), [switching checks](../../sim/buck_h100.md) and [H100 regression](../../sim/h100/README.md). The voltage comparisons for retry include the ADC update that can arrive between entering recovery and deferring a transmission. The 7.2 V gate is unchanged.

```sh
python3 -m unittest discover -s checks
python3 placement/test_place.py
python3 checks/verify.py
python3 checks/fabrication.py /path/to/unpacked-gerbers /tmp/db4b-routes.csv
python3 checks/plane.py /path/to/unpacked-gerbers /tmp/db4b-plane.csv
python3 sim/layout_return.py /tmp/db4b-return.csv
```

Use the exported Gerbers for the matching revision. The fabrication audit returns nonzero when it reports a finding. The replay uses the real firmware logic with modeled peripherals and an engineering analog model. The simulations do not include full board electromagnetic field extraction.

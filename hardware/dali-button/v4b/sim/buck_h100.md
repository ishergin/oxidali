# H100 AP63200 switching review

**Disposition: engineering hold.** A new cycle-resolved switching model shows plausible operation at the low-load points and distinguishes forced early enable from the [fitted C3 delay](c315/README.md). The model is independent of the earlier averaged buck studies. It remains a fitted engineering model; AP63200 controller internals and physical switching behavior have not been validated.

[Steady-state results](buck_h100_steady.csv) · [Load-step, cold, and integrated results](buck_h100_transient.csv) · [Component and step corners](buck_h100_corners.csv) · [Switch trace](buck_h100_trace.csv) · [Independent ngspice replay](buck_h100_replay.csv)

## Model and source

No AP63200 vendor switching macro-model was located on the Diodes Incorporated product page, evaluation-board page, public model searches, or local LTspice library. Cadence/Würth results were passive-component models. The model here is explicitly independent of vendor implementation data.

The exact fitted AP63200WU-7 circuit contains L1 SWPA3015S6R8MT 6.8 µH ±20%, C7 100 nF from BST to SW, C8/C9 22 µF each, C24 10 µF at 3V3, R45 150 kΩ, R46 47 kΩ, and C41 100 pF across R45. The nominal divider target is 3.353 V. With ±1% on the 0.8 V reference and 1% resistors it is 3.270–3.439 V, and about 3.47 V with the ripple and the start-up overshoot below, against the 3.6 V limit of U8. The inductor manufacturer specifies 0.260 Ω maximum DCR and 0.85 A saturation/heat-current entry. The model keeps inductance linear; saturation and core loss are not fitted.

The Diodes datasheet specifies 3.8–32 V operation, 125/68 mΩ high/low-side on-resistance, 500 kHz clock with ±6% spread, 80 ns minimum high-side on-time, 4 ms soft-start, 0.8 V feedback, 22 µA typical idle PFM current and 450 mA nominal PFM peak. The block diagram identifies 0.2 V/A current sense, 0.84 V/cycle slope compensation, and 18 kΩ/7.6 nF compensation. The bootstrap circuit specifies 2.3 V low threshold, a 220 ns low-side refresh interval and 2.85 V replenishment criterion. The error-amplifier transconductance, PFM hysteresis and tolerance, switch timing, gate charge, switching loss, internal bootstrap source and startup mode transitions are incompletely specified.

The [C++ simulator](buck_h100.cpp) advances the half-bridge states and inductor current in discrete time with resistive MOSFET states, body-diode commutation, dead time, peak-current comparator, zero-current turnoff, idle/PFM and PWM/CCM states, and the specified soft-start duration. It integrates the output capacitors, the actual C41 feedback state, controller compensation, and C7 bootstrap capacitor. The unknown controller parameters use 40 µS assumed gm, 1 mV feedback request hysteresis, 2 nC bootstrap gate charge, 1 µA bootstrap leakage, 2 Ω recharge and a fitted per-pulse loss term. Two startup peak rules bracket the unspecified soft-start/PFM interaction. The model assumes an approximately 5 V bootstrap source limited by VIN. No inferred internal parameter is a manufacturer guarantee.

At 12 V, 3.3 V output and 1.5/3/6 mA loads, the modeled efficiency is 79.4/80.3/81.2%, near the vendor graph's approximately 78.5/82/85% points. This is a limited calibration of pulse overhead. Bounds use 0.5–2 times that overhead, 350–550 mA PFM target, L1 tolerance, output capacitance variation, and 470/530 kHz clock boundaries. The actual frequency-spread sequence is unknown.

The Samsung typical bias curve for C8/C9 shows about 25% loss at 2 V, 55% at 5 V. Each 22 µF part is therefore significantly derated at 3.3 V. The 25–53 µF fixed effective output capacitance bracket includes C24 and smaller decouplers; 34 µF is a practical middle sensitivity. The constant 53 µF corner deliberately retains nominal zero-bias charge across the whole soft start. Actual effective capacitance and charge-energy behavior require part-level bias curves and board measurement.

Sources: [Diodes AP63200 product](https://www.diodes.com/part/view/AP63200), [AP63200 datasheet](https://www.diodes.com/datasheet/download/AP63200-AP63201-AP63203-AP63205.pdf), [evaluation board](https://www.diodes.com/assets/Evaluation-Boards/AP63200WU-EVM-User-Guide.pdf), [Sunlord L1 series](https://www.alfatec.de/fileadmin/productfiles/datasheets/sunlord_swpa3015s_series.pdf#page=12), [Samsung C8/C9 characteristic curves](https://media.soselectronic.com/KatList/Samsung/CL21A226MAQNNNE-ds.pdf).

## Actual low-load checks

The following cases use 0.60 mA external rail load plus modeled 18 µA electronics load and actual 150 kΩ/47 kΩ feedback divider.

| Held STORE | 3V3 range | Mean buck input current | PFM packet frequency | Peak L1 current, 20 ns |
|---|---:|---:|---:|---:|
| 4.95 V | 3.349–3.365 V | 0.490 mA | 1.00 kHz | 0.440 A |
| 6.00 V | 3.349–3.361 V | 0.420 mA | 1.35 kHz | 0.452 A |
| 24.0 V | 3.349–3.358 V | 0.147 mA | 2.00 kHz | 0.544 A |

All steady cases at 0.30–5 mA use discrete PFM packets with an intervening zero-current interval. Both switching paths are exercised. A higher-load 300 mA control at 6 V uses 500 kHz continuous conduction. A 12 V control at 300 mA uses boundary/discontinuous pulses. The held-STORE steps from 0.60 to 1.50 or 5 mA and back sustain rail regulation for 4.95, 6, and 24 V. The 5 mA held-STORE case exercises the regulator alone; the DALI harvest may be inadequate for a continuous load of that size.

The high-VIN packet peak is sensitive to the integration step. At 24 V the 20/10/5/2 ns calculations give 0.544/0.514/0.499/0.496 A. Rail voltage remains close to 3.349–3.358 V. Efficiency estimates vary 60.8–55.4% with step and finite-packet window, and also with unknown pulse loss. Use the refined result for peak-current screening and the loss bracket for energy decisions. At 6 V the step sensitivity is smaller (0.452 to about 0.450 A). The nominal low-load bootstrap remains above 4.6 V; actual bootstrap/leakage dynamics and FSS modulation remain unvalidated.

An independent ngspice replay drives two voltage-controlled switch elements according to the recorded gate events, with explicit 6.8 µH, DCR, actual FB divider, capacitor and body diodes. At 6 V/.60 mA the maximum rail trace difference is 0.102 mV, and L1 peak is 0.451711 A versus 0.451973 A in the cycle solver. RMS sampled current difference is 51 µA. This checks the switched power-stage integration, not the proprietary controller or parasitic ringing.

## H100 harvest and startup

The integrated tests use the earlier conservative H100 charging envelope, 1.988 mA minimum LT3092 current and 3.0 V combined headroom plus 100 Ω R47 drop, with 9.5 V high bus. STORE comprises an 80 µF bulk and 14.6 or 7.3 µF ceramic reservoir with series-resistance assumptions; U2 delay is 60 ms with C3 at 15 nF, lower-bound rising threshold 5.4445 V and conservative falling estimate 4.400 V. The U5 branch has a 6 µF effective gate supply and draws additional load on the local low half bits. This keeps the charge source current-limited rather than replacing the rectifier and LT3092 with a pulsed 450 mA bus source; whole-board dynamic input current and real LT3092 stability need the independent front-end study.

For a 9.5 V bus with one locally transmitted packet during a 0.2 s synthetic receive envelope, modeled minimum STORE after initialization is 5.893 V, minimum 3V3 about 3.349 V, and no rail dropout. The test uses alternating Manchester half-bit load and a 14.9 ms forward settling envelope; command semantics and firmware admission are outside this regulator model. From an initial 24 V reservoir, with the smaller ceramic bank and 0.60 mA rail load, STORE falls to 20.10 V in 1.2 s while the modeled rail remains regulated.

| Cold/source condition | Time to 3.0 V rail | Minimum STORE while enabled | Modeled action |
|---|---:|---:|---|
| Cold 0 V, Cout 25 µF | 346.9 ms | 5.922 V | regulates |
| Cold 0 V, Cout 34 µF | 346.9 ms | 5.811 V | regulates |
| Cold 0 V, Cout 53 µF | 346.9 ms | 5.563 V | regulates |
| Forced 5.4445 V enable, Cout 53 µF, ramp-scaled peak | 3.584 ms | 4.616 V | regulates |
| Forced 5.4445 V enable, Cout 53 µF, constant PFM peak | 3.579 ms | 4.784 V | regulates |
| Forced immediate enable, Cout 53 µF, 87.3 µF STORE, 2× uncharacterized overhead | 3.585 ms initially | 4.400 V | one supervisor dropout, rail dips to 1.792 V, later restarts |
| True cold, same weak capacitor/loss corner | 326.2 ms | 5.273 V | regulates, ~873 mV above assumed fall threshold |

The forced immediate-enable controls bypass the initial C3 delay. After a supervisor trip the model waits for C3. Use the true cold rows to assess a discharged board. The 2× per-pulse overhead and constant 53 µF during the whole soft start are sensitivities, not calibrated simultaneous worst cases. Actual AP63200 startup energy, C2/ceramic bias, U2 thresholds and timing, and rail startup at weak DALI require physical validation. A larger capacitance assumption increases soft-start charge, even when steady ripple improves.

## Reproduction and limitations

Run in the simulation directory with Python 3, NumPy 2, ngspice 47 and clang++.

```sh
python3 -B buck_h100.py steady > buck_h100_steady.csv
python3 -B buck_h100.py transient > buck_h100_transient.csv
python3 -B buck_h100.py corners > buck_h100_corners.csv
python3 -B buck_h100.py trace
python3 -B buck_h100_replay.py
python3 -B buck_h100_test.py
```

The simulator resolves individual gate states and current ramps but uses piecewise conduction resistance rather than a physical MOSFET or parasitic electromagnetic model. It has no calibrated die temperature, internal compensation/PFM sequencing or core saturation model, switch-node ringing, exact gate charge/reverse recovery, manufacturing limits or loading-dependent startup frequency. No physical AP63200 input/output ripple, light-load efficiency or brownout behavior is proven by this analysis.

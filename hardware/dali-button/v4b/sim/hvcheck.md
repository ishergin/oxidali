# H100 protection cross-review

## Disposition

H100 is the fitted V4B design in `board_h100.inc`: F1 is a 3.3 Ω NFR25H, RV1 is COV 07D431K, C1 is 220 pF, R47 is the 100 Ω CRCW1206-HP and D10 is BZT52H-B24. The native netlist agrees. No extra TBU is in the model or BOM. Keep the fabrication/field-use hold. Two different design claims require independent evidence:

- An electrically intact board should resume DALI after 230/253 V RMS 50 Hz for 60 s, without component replacement.
- Internal single faults must be made safe. Automatic recovery after a failed component is not established or assumed.

The earlier H100 60 s rows in [pulses/h60.csv](pulses/h60.csv) showed 3.313 V regulated rail, 4.816 V driver supply, 0 mismatched RX samples in the forced 34-half-bit transmission, and 2.959 V worst sampled LOW after reconnect at 16 V/10 V. The long runs used default ngspice temperature. They keep all devices intact, with no opening/fuse/thermal-damage model and an averaged regulator. The test forces a command pattern and is not a firmware reboot or field safety test. New corner recovery runs use the exact fitted include with the same averaged regulator and additional voltage/power probes. [Short 100 ms controls](hvcheck-recovery-short.csv) confirm execution of both new temperature and phase corners. The 253 V case starts cold at +85 °C, MOV 1 mA knee parameter 387 V, positive crest and restored 10 V DALI. The 230 V case starts powered at −20 °C, MOV parameter 473 V, zero-crossing and restored 16 V DALI. Both recover 3.313 V regulated rail, 4.816 V driver and no mismatched RX samples during the forced command. Maximum sampled LOW is 2.901 and 3.023 V respectively. [One-second controls](hvcheck-recovery-one.csv) on both corners also pass those modeled recovery criteria. During 1 s the 253 V cold/hot case rises to 5.697 V STORE and the 230 V cold-temperature/warm-initial case to 16.327 V STORE; mean MOV power 48.42 mW and 1.11 mW, respectively. A [250 µs step sensitivity](hvcheck-recovery-one-coarse.csv) reproduces the 1 s regulation and sampled-frame outcomes, with STORE peak shift of about 10.3 mV. Fast contact/pulse peaks require the dedicated nanosecond-step screens. Both [new actual full-minute cases](hvcheck-recovery.csv) complete and match the expected modeled recovery criteria. The two additional corners provide 230/253 V RMS coverage at opposite temperatures, independent of the earlier nominal-temperature data. All exposure durations are 60 seconds with a 10 ms disconnected interval before reconnect.

| New 60 s H100 case | +85 °C, cold, 253 V crest | −20 °C, warm, 230 V zero crossing |
|---|---:|---:|
| Restored DALI | 10 V | 16 V |
| Rail minimum after restore | 3.31323 V | 3.31323 V |
| Driver minimum after restore | 4.81596 V | 4.81598 V |
| Sampled maximum LOW / minimum HIGH | 2.89661 / 9.99994 V | 3.02298 / 15.9999 V |
| Mismatched forced RX half bits | 0 of 34 | 0 of 34 |
| STORE peak during exposure | 24.104 V | 22.735 V |
| RECT peak during exposure | 25.498 V | 33.983 V |
| U1 IN–CHARGE proxy max throughout | 7.657 V | 20.428 V |
| Q2 peak VDS throughout | 355.581 V | 309.244 V |
| D2 reverse peak during exposure | 5.246 V | 18.684 V |
| Mean MOV power | 48.422 mW | 1.113 mW |
| Mean detector resistor piece power | 58.591 mW | 47.724 mW |

The powered analog regulator remained near 3.313 V at the end of each faulty connection. Firmware reset behavior and physical hazards cannot be inferred from that simulated voltage; all four completed full-minute circuit simulations preserve device parameters and have no physical damage or thermal-aging mechanism.

## Independent device review

| Part/stress | Assessment |
|---|---|
| F1, regular pulse | In the existing nominal-F1 slice of [f1/surge.csv](f1/surge.csv), 1 kV / 2 Ω gives 51.19 A peak, 8.65 kW peak and 96.72 mJ. For that trace the peak/equivalent-width comparison is 28.98× the regular-pulse chart, an approximate waveform comparison. At 4 kV / 42 Ω, [pulses/extremes.csv](pulses/extremes.csv) gives up to 68.56 A, 15.51 kW and 406.25 mJ across source models. The NFR25H chart is for repeated pulses at period/width 1000, so this is an excursion outside the specified screen and single-shot survival remains open. |
| F1, sustained fault | Vishay publishes 0.5 W at 70 °C and 350 V DC/RMS permissible voltage. Fusing is specified as an increase in resistance by at least 100× under specified overload, not certified breaking capacity or post-fault isolation. The hypothetical 0.24/0.62 A²s markers in earlier SPICE are not NFR25H specifications. |
| Q2 | IPD95R1K2P7 specifies 950 V at 25 °C; 16 A pulse maximum at case 25 °C and junction limited; junction max 150 °C; single avalanche 11 mJ at 0.7 A and 50 V, repetitive 0.14 mJ under that stated condition. The 1 kV prior H100 matrix peaks at 823.17 V, while 4 kV reaches 941.69 V in the cold legacy-source model, which also predicts 0.835 A avalanche and 4.63 mJ avalanche energy. This crosses the model's cold breakdown and is outside the project's 885 V stress boundary. Avalanche energy cannot be compared blindly with the stated UIS test, nor summed with channel loss as proof of safety. The 85 °C SOA screen uses the manufacturer's 80 °C chart and has no hot-case qualification. |
| Q2, EFT | The datasheet drain voltage slew rating of 100 V/ns applies up to 400 V. Prior 25 ps runs produce both above-rating point-to-point derivatives and lower 1 ns smoothed derivatives. Neither numerically unsettled peak nor smoothing qualifies the physical switching waveform. |
| D10 | The specific B24 is 23.5–24.5 V at 5 mA, 30 Ω maximum differential resistance at that point, 55 pF maximum at zero bias, 1.25 A nonrepetitive reverse pulse at 100 µs/25 °C. The vendor's 830 mW continuous power condition uses 1 cm² cathode copper, while its standard footprint condition is 375 mW. Prior H100 traces include up to ~0.151 A (extremes) and ~4.6 W (narrow EFT). These short pulses appear favorable versus the single-shot test but repetition, temperature and PCB thermal behavior require separate qualification. |
| R47 | Correct CRCW1206-HP part, 0.75 W at 70 °C under published mounting, 200 V DC/RMS limit; transient capability depends on pulse duration and repetition. The prior H100 EFT peak of 2.27 W is short (sub-microsecond). Its 100 Ω rating and pulse chart cannot be replaced with an ordinary 1206 assumption. |
| LT3092 | The behavioral current source hides the physical SET and OUT nodes. The ±40 V absolute rating must be met for IN relative to each; SET relative to OUT ±10 V and SET current ±15 mA are additional limits. The ~29.90 V 1 kV and ~31.04 V EFT IN–CHARGE proxies are encouraging. Actual terminal excursions and internal clamping are unresolved. |
| BR1, D1, RV1, D2 | MDD ABS10 is 1 kV reverse/1 A average, 35 A nonrepetitive surge in its specified waveform. MDD SMAJ28CA is 8.8 A and 400 W for the 10/1000 µs waveform. COV 07D431K is 275 V AC, 387–473 V at 1 mA, 745 V maximum clamp at 10 A (8/20 µs), 1200 A single or 600 A twice (8/20 µs), 28 J (10/1000 µs), 0.25 W rated power, and -40 to 85 °C ambient. Its 115 pF catalog capacitance is typical. These ratings are waveform- and temperature-specific; continuous fault interruption and failed-MOV behavior remain unqualified. D2 PMEG4010CEH has 40 V reverse limit. Check the exact waveforms and temperature against each rating. |
| D8/U7 | The existing model has no TLV7011 internal input negative clamp; an intact crest contact in the new 85 °C test produces -0.557 V at the ideal comparator node. TI specifies VEE−0.3 V and 6 V input bounds, and requires input current limiting to ≤10 mA on negative excursions beyond VEE−0.3 V. R10 = 10 kΩ plus the high-resistance input network limits that current, but the model cannot establish actual clamp current, backpower, or recovery. |

Sources: [Vishay NFR25H](https://www.vishay.com/docs/28737/nfr25.pdf), [Infineon Q2](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf), [Nexperia D10](https://assets.nexperia.com/documents/data-sheet/BZT52H_SER.pdf), [Vishay R47](https://www.vishay.com/docs/20043/crcwhpe3.pdf), [Analog Devices LT3092](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf), [MDD ABS10](https://jlcpcb.com/partdetail/ABS10/C65028), [MDD SMAJ28CA](https://www.lcsc.com/product-detail/TVS_SMAJ28CA_C113964.html), [COV MOV datasheet](https://datasheet.lcsc.com/datasheet/pdf/d0601ad2bebdd9c1d6d06d8ecf6569b8.pdf?productCode=C317764#page=12), [Nexperia D2](https://assets.nexperia.com/documents/data-sheet/PMEG4010CEH.pdf), [TI U7](https://www.ti.com/lit/ds/symlink/tlv7011.pdf#page=5).

## New pulse sensitivity

The [23 new H100 impulse calculations](hvcheck-pulse.csv) cover 3.3 Ω ±5% F1 with prebiased Q2 and empty STORE, ±1 kV, 2/42 Ω, both −20 and +85 °C, and ±4 kV active Q1 plus convergence controls. The 1 kV, 2 Ω, 85 °C nominal F1 combination-wave case gave 31.21 A peak and 30.52 mJ in F1 over all 10/5/2 ns maximum-step calculations. The equivalent-width regular-pulse chart comparison remained 10.38–10.39×; U1 proxy 29.87–29.90 V and Q2 VDS 796 V. With prebias and ±5% F1, the worst peak/width comparison is ~9.25× at 85 °C and 2 Ω. This sample uses the upper MOV knee; the previous two-knee sweep found a larger F1 burden.

In the ±4 kV, 42 Ω active-channel tests, the hot case reaches 902.2 V Q2 and 68.56 A F1, 367.9 mJ, about 60× the regular-pulse chart screen. Cold case Q2 peak reaches 941.3 V with 4.606 mJ modeled avalanche energy. These repeat prior evidence using both polarities and concrete convergence controls. They do not qualify the physical impulse generator, PCB ringing, single-pulse resistor rating, avalanche heat, or repeated pulse endurance.

## Single-fault screen

The [70-run cold-fault matrix](hvcheck-fault.csv) from [hvcheck.py](hvcheck.py) changes only identified elements of the fitted circuit; a short is represented as 20 mΩ, an open as 10 GΩ. For aggregated three-resistor strings, shorting one section changes the modeled 3-section resistance to 2-section resistance. Board-model capacitances, gate control and other parts remain.

At 253 V RMS, +85 °C, cold positive crest from a 0.5 Ω source at 200 ns contact rise, the first 120 µs of the new isothermal calculation show the following.

| Case | F1 peak | F1 energy | BR1 peak | RECT peak | U1 proxy | R28 peak |
|---|---:|---:|---:|---:|---:|---:|
| Intact | 1.772 A | 0.315 µJ | 1.541 A | 8.074 V | 7.702 V | 2.14 W |
| Q2 D–S short | 68.09 A | 1.401 J | 68.09 A | 66.68 V | 35.85 V | 4.55 kW |

In the Q2-short case D1 also conducts 25.87 A and D10 0.302 A. H100 limits the local U1 differential proxy even under the first severe overload, but the fault path destroys its independent protection premise. The energy is conditional on unchanged resistance and no damage. A measured/simulated overload at a fraction of a millisecond cannot infer a certified 230 V interruption time. Actual coordinated upstream protection and the safe result of the fault still require evidence.

Two other independent high-energy paths appeared. RV1 short permits 93.7 A and 3.46 J in F1 in 120 µs; BR1 current stays near 3 mA since RV1 precedes the bridge. One bridge diode short with negative input polarity permits 92.3 A in F1 and the remaining forward leg, and 3.36 J in F1 in 120 µs. The polarity that bypasses the MOSFET matters. Q2 cannot protect these paths.

A 10 ms window also distinguishes failures that do not fully develop in the first 120 µs. D5 open produces 135.7 W peak Q2 channel power and 774 mJ channel energy, with a 2.03× comparison against the 100 µs SOA trace at 80 °C. At fixed 85 °C case temperature, the [thermal follow-up](hvcheck-thermal.csv) applies the fitted L3-equivalent Cauer network to that channel-power trace and predicts a 233.5 K rise. The resulting 318.5 °C estimate exceeds the 150 °C junction limit; the isothermal electrical trajectory ceases to be physically credible before reaching that temperature. This is an overload indicator and supplies no destruction timeline. In the same window the intact detector keeps Q2 blocked and the injected Q4 or Q5 individual opens have much less channel loss for this cold entry.

The [warm TX matrix](hvcheck-fault-warm.csv) starts with charged gate and STORE, 16 V DALI followed by 253 V crest at 85 °C, and an active TX command. The intact modeled Q2 channel peaks at 4.87 A and 56.21 W, with 1.07 µJ in 120 µs. Opening current-limit transistor Q3 raises those to 8.43 A, 2.65 kW and 4.79 mJ, and the point-screen ratios to 1.24 at 1 µs and 9.02 at 10 µs (80 °C SOA chart). The equivalent width is 1.81 µs. Q2 gate-source voltage reaches 20.06 V. The common detector failure D5 open produces 151 W peak and 8.18 mJ channel in 120 µs. Q4 or Q5 individually open remain close to intact for this condition. The open D5 and an open R34 both remove detector current.

The [prebiased 1 kV / 2 Ω fault matrix](hvcheck-fault-surge.csv) uses both polarities and permits Q1 channel conduction. An R28 short removes the Q3 current sense: Q2 reaches 8.47 A channel, 6.23 kW peak, 7.67 mJ channel energy and a 2.91× comparison against the 1 µs SOA curve; equivalent power width 1.23 µs. This is a separate single-fault failure. Opening RV1 raises Q2 drain voltage to 975 V and BR1 reverse stress to 982.8 V, close to the bridge's 1 kV reverse rating; Q2 exceeds both the nominal 950 V at 25 °C and project 885 V criterion. Actual breakdown voltage depends on temperature.

In the [same surge matrix with Q1 channel suppressed](hvcheck-fault-surge-inert.csv), the healthy U1 proxy peaks at 30.01 V; D10 open and R47 short raise it to 41.96 V and 41.27 V respectively. These exceed the 40 V proxy screen. D1 open gives U1 proxy 35.76 V but Q1 drain voltage 66.27 V and gate voltage 20.94 V, beyond its 60 V and ±20 V maximum ratings. The active-channel experiment hid these local excursions by accidental Q1 conduction. This is why suppression is a separate robustness test. [Toshiba SSM3K341R](https://toshiba.semicon-storage.com/info/docget.jsp?did=35714&prodName=SSM3K341R).

### Additional gate and receiver faults

In the [22-case complementary matrix](hvcheck-extra.csv), ordinary 22.5 V DALI with cold start at 85 °C and 0.5 s duration gives 9.55 V Q2 VGS intact. D4 open raises VGS to 21.70 V, exceeding the 20 V static rating without any mains or external impulse. D3 open or D4 short deprive the gate of its drive and keep STORE below 0.29 V, R32 open below 0.41 V. Opening R11 at 22.5 V DALI raises the ideal comparator input from 2.30 V to 10.84 V, exceeding the TLV7011's 6 V limit. These are distinct hardware single faults with direct effects on device stress or function.

### Receiver input clamp sensitivity

The [14-case receiver-only sensitivity](hvcheck-receiver.csv) inserts an idealized negative clamp at U7 input (−0.3 V knee, 1 Ω slope). At 85 °C the intact modeled peak clamp current is 31.6 µA for 253 V crest and 35.6 µA for prebiased 4 kV / 42 Ω. D8 open raises those to 1.10/2.78 mA, and R10 short to 1.17/2.96 mA respectively. These are below the specified 10 mA input current magnitude and support the series-resistance concept. The actual comparator clamp, unpowered behavior, positive-overvoltage response and device damage are absent from this simple model.

## Geometry and resistor sharing

Current [copper verification](../checks/verification.txt) has zero project-rule violations, Q2 2.55 mm nominal pad clearance and BR1 AC/DC pin pairs 3.00 mm. The actual [clearance matrix](../placement/clearance.csv) records internal R29 and R34 pad gaps of 1.18 mm, R29.2 to adjacent D1.1 1.04 mm, F1 pad gap 8.15 mm and RV1 pad gap 3.20 mm. The tightest 1 mm rule pair is R40.1/R43.1 at 1.03 mm. These are nominal copper distances. They do not establish surface paths around molded packages, exposed device leads, solder fillets, conductive debris, board tolerances, or insulation through the stack-up. Infineon's outline and standard footprint differ from the custom Q2 land geometry; package leads are unchanged by moving copper lands. Thermal and solder-joint coverage of the custom pad must be checked. F1's placement model uses a 6.5 × 2.6 mm body outline, consistent with the vendor's 6.5 mm maximum body length and 2.5 mm maximum diameter; total length to lead transitions is specified up to 7.5 mm. The assembly notes call for a body standoff of at least 3.1 mm, exceeding the 1 mm mounting condition for the manufacturer's thermal curve. The 500 V RMS body-insulation test in the resistor datasheet is a metal-block test on a normal resistor; post-fusing interruption remains unqualified. The top-copper check checks foreign nets underneath F1/RV1; it cannot establish component heat or dielectric strength.

The two fitted UNI-ROYAL HV05 high-voltage 0805 types have 125 mW rating at ≤70 °C and a 400 V working-voltage ceiling. The same data sheet sets continuous voltage to the lesser of that ceiling and √(P×R), yielding 111.8 V RMS for 100 kΩ and 165.8 V RMS for 220 kΩ. At 85 °C, the derating curve gives 102.9 mW and voltage limits 101.5/150.5 V RMS respectively. The 800 V overload ceiling is additionally bounded by 2.5× rated working voltage. The PCB custom part has 0.82 × 1.32 mm lands at 2.00 mm pitch, giving the verified 1.18 mm gap and 2.82 mm span. The manufacturer's pad-width 1.0±0.1 mm, gap 1.0±0.1 mm and span 3.0±0.1 mm recommendations differ from this custom pattern. A conservative body-terminal gap from the specified 2.00±0.15 mm package length and 0.40±0.20 mm terminal lengths is only about 0.65 mm. Solder capture and actual creepage require the fitted package and board. With 253 V RMS across three equal 100 kΩ parts, the ideal per-part power is 71.1 mW and peak voltage 119.3 V. If one of these three is shorted, two surviving 100 kΩ parts each see up to 126.5 V RMS, 178.9 V peak and 160.0 mW under the full-string conservative assumption. The rated 125 mW is already exceeded before derating. In a real 300 kΩ detector string the zener drops some of that voltage; the exact fault and temperature matter. A 3 × 220 kΩ startup string gives 32.3 mW per part intact and 72.7 mW per part with one shorted at the same voltage. A single open can instead expose a formerly fractional-spacing 1.18 mm site to most of the string voltage. Aggregate resistor models cannot verify uneven pulse sharing, flashover, or temperature in these fault modes.

The 2.50 mm project rule is an engineering spacing choice. As an example, IEC 60664-based guidance for 4 kV basic insulation in an inhomogeneous field at ≤2000 m calls for 3 mm nominal clearance; applicability depends on equipment class, overvoltage category, insulation function, altitude, pollution degree and solid material. For non-isolated DALI the accessible button, antenna, connectors and programming points require an overall product-safety design. IEC 62386-101 excludes EMC and its safety provisions need the full standard. IEC 60669-2-1 also covers electronic extension units such as push buttons. Product classification and applicable standards need confirmation by a qualified lab.

Sources: [UNI-ROYAL HV05 datasheet](https://www.uni-royal.cn/images/userfile/file/1731556386e26ddac06e30fabe.pdf#page=4), [100 kΩ resistor](https://www.lcsc.com/product-detail/C414833.html), [220 kΩ resistor](https://jlcpcb.com/partdetail/C50670358), [Infineon package](https://www.infineon.com/package/PG-TO252-3-345), [TI IEC 60664 spacing guidance](https://www.ti.com/lit/ml/slup421/slup421.pdf#page=16), [IEC 60664-1](https://webstore.iec.ch/en/publication/107319), [IEC 62386-101](https://webstore.iec.ch/en/publication/67777), [IEC 60669-2-1](https://webstore.iec.ch/en/publication/59655).

## Reproduction

Run with ngspice 47 and Python 3 with NumPy 2, in the simulation directory.

```sh
python3 -B test_hvcheck.py
python3 -B hvcheck.py recovery --seconds .1 > hvcheck-recovery-short.csv
python3 -B hvcheck.py recovery --seconds 1 > hvcheck-recovery-one.csv
python3 -B hvcheck.py recovery --seconds 1 --step 250u > hvcheck-recovery-one-coarse.csv
python3 -B hvcheck.py recovery --seconds 60 > hvcheck-recovery.csv
python3 -B hvcheck.py fault > hvcheck-fault.csv
python3 -B hvcheck.py fault --warm > hvcheck-fault-warm.csv
python3 -B hvcheck.py thermal > hvcheck-thermal.csv
python3 -B hvcheck.py fault-surge > hvcheck-fault-surge.csv
python3 -B hvcheck.py fault-surge-inert > hvcheck-fault-surge-inert.csv
python3 -B hvcheck.py receiver > hvcheck-receiver.csv
python3 -B hvcheck.py extra > hvcheck-extra.csv
python3 -B hvcheck.py pulse > hvcheck-pulse.csv
```

The completed full-minute results use ordinary batch mode. For a future long-run retry, `--timeout 7200 --stream-raw --progress /tmp/hvcheck-progress` enables the optional streaming mode. It writes the same saved vectors directly to a temporary rawfile, logs the last available simulated time approximately every 30 seconds, reloads the completed transient for the same ngspice measurement commands, and checks the terminal simulation time. This avoids holding transient arrays in memory during integration. A small independent waveform test compares its ngspice measurements with ordinary batch mode.

This is computational evidence. There is no electrothermal failure mechanism, flame or arc handling, common-mode insulation, fuse-opening model, PCB surface contamination, or guaranteed latched semiconductor failure mechanism. The results inform prototype qualification by a qualified lab.

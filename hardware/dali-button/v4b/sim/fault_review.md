# DB4B mains misconnection and recovery

> Earlier design study. Numerical tables here predate C1 = 220 pF and the 300 kΩ strings. Use the [current simulation summary](README.md) for the fitted circuit.

**Engineering hold.** An intact cutoff can recover in the model. A short across Q2 defeats it. F1 may reduce follow-on damage if coordinated, but an open F1 requires service. See the [38 mm geometry check](../checks/verification.txt) and [system model](README.md).

## Recovery over 60 seconds

See the [extended recovery and timing study](service.md). The checks below are shorter 1–5 s comparisons with R28 = 1 Ω. They apply 1 mA extra load. The long test uses 0.30 mA and reaches a different STORE operating point.

## Recovery with an intact cutoff

The model applies 50 Hz to both DALI terminals, with Q2 intact, at the chosen crest through 0.5 Ω. It then disconnects the mains, waits 10 ms and restores a 250 mA-limited 10 or 16 V DALI source. A cold board begins with empty STORE. A powered board starts from 16 V DALI with a 13 V STORE capacitor and a live 3.3 V rail. The runs use R2 = 120 Ω, a nominal 2.085 mA charge branch, 88 µF effective STORE and a 1 mA rail load. The regulated rail is read at mains disconnect and checked for a 3.0 V crossing after DALI returns. The legacy profile suffix 2m selects the buck parameters. The charge current is overwritten by CHARGE_CURRENT.

| Prior state | Misconnection, then restore | AP63203 | AP63200 |
| --- | --- | ---: | ---: |
| Cold | 1 s at 230 V RMS negative crest, 16 V DALI | 3.27 V at disconnect | 3.30 V at disconnect |
| Cold | 1 s at 253 V RMS positive crest, 10 V DALI | 3.27 V at disconnect | 3.30 V at disconnect |
| Powered | Either 1 s exposure | 3.27 V at disconnect | 3.30 V at disconnect |
| Powered | 5 s at 253 V RMS positive crest, 10 V DALI | 3.27 V at disconnect | 3.30 V at disconnect |

All ten recovery cases produce a modeled TX low of 2.96 V and matching RX echo on one half-bit 0.5 s after DALI returns. The cold cases start the rail during the misconnection, and every case shows regulated rail voltage at mains disconnect, including after five seconds, and at the end of the run; no rising 3.0 V crossing is recorded after DALI returns. Verify MCU and output-enable behavior during the fault and any reset. Q2 reaches up to 572 V, in the powered cases, and 113 W modeled peak dissipation. The U1 differential proxy reaches 12.06 V. The R34–R36 detector string dissipates about 53 mW per resistor at 253 V RMS. The simulation retains intact device parameters throughout and measures one post-fault half-bit. Temperature rise, reset behavior, communication and component damage require independent evidence.

## Shorted cutoff and mitigation screens

| 253 V RMS crest, Q2 short, isothermal | U1 proxy peak | Q1 gate peak | D1 peak | Time to U1 proxy > 40 V |
| --- | ---: | ---: | ---: | ---: |
| Fitted D1, 0.5 Ω source, Q1 channel inert | 66.35 V | 20.45 V | 26.84 A | 0.077 µs |
| Fitted D1, 5 Ω source, Q1 channel inert | 66.01 V | 20.10 V | 26.55 A | 0.080 µs |
| Fitted D1, 50 Ω source, Q1 channel inert | 41.66 V | 13.13 V | 5.77 A | 0.170 µs |
| SMCJ24-class + 12 V Q1 gate clamp, 0.5 Ω source, Q1 channel inert | 59.58 V | 12.16 V | 60.41 A | 0.173 µs |
| SMCJ24-class + 12 V Q1 gate clamp, 5 Ω source, Q1 channel inert | 46.16 V | 12.11 V | 32.90 A | 0.202 µs |
| SMCJ24-class + 12 V Q1 gate clamp, 50 Ω source, Q1 channel inert | 33.61 V | 10.57 V | 5.93 A | No crossing |

The Q2-short model uses 20 mΩ drain-to-source, leaves R28 in series and applies a 200 ns crest connection at the selected source resistance with 1 µH of input inductance. The zero-crossing trials at 0.5, 5 and 50 Ω also exceed 40 V, after about 0.57, 0.75 and 2.90 ms with Q1 present. At 0.5 Ω and with Q1 inert, the 0.24/0.62 A²s comparison markers occur about 69/179 µs after application, already after the U1 and gate limits are exceeded. A positive-crest case with Q1 present conducts 68.5 A through a bridge leg and dissipates 4.6 kW peak in modeled R28. Results beyond component ratings are stress indicators. The improved TVS screen uses an upper-knee 29.5 V approximation with 0.243 Ω dynamic resistance and a 12 V gate clamp. In the adverse case the stronger TVS lowers RECT voltage by carrying substantially more current.

An ideal secondary cutoff is a comparison with imposed detection and switching time. It does not address fault energy by itself. A real design needs coordinated current limiting, cutoff delay and inductive turn-off analysis.

In the intact ±4 kV / 42 Ω stress test with Q1 channel inert, F1 peaks at 67.6 A, the bridge at 8.05 A forward per leg and bridge reverse stress at 936 V. Q2 reaches 907 V, D1 reaches 9.27 A, the U1 proxy reaches 47.93 V and RV1 absorbs 2.60 J. The 1 kV / 2 Ω U1 proxy is lower at 44.26 V; both exceed the ±40 V U1 rating. With Q2 short, the +4 kV case gives 85.6 A in the bridge and 66.43 V across the U1 proxy.

The [62-case baseline](results.csv) has 415 checks at R2 = 120 Ω. The 46-case additional sweep reuses it and measures current through each bridge leg separately from current through F1. The model separately disables Q1 channel conduction to avoid relying on inadvertent turn-on as a clamp. The LT3092 model has no internal clamp path, so nothing inside U1 limits the differential. The reported U1 differential is RECT to CHARGE, a proxy for the actual LT3092 IN-to-OUT and IN-to-SET stresses. U1 is rated ±40 V across these pin pairs. Q1 is rated ±20 V gate to source. [LT3092 datasheet](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf#page=2) · [Toshiba Q1 datasheet](https://toshiba.semicon-storage.com/info/docget.jsp?did=35714&prodName=SSM3K341R)

- **BR1.** [MDD ABS10](https://datasheet.lcsc.com/datasheet/pdf/b613c3587cc45abe0760b7c155d1bb59.pdf#page=1) has 3.00 mm copper separation between pads 1/2 and 3/4 in the current PCB. Confirm orientation against the actual reel. The bridge model uses fitted junction parameters with 34 pF zero-bias capacitance. It does not establish device survival under short-circuit stress.
- **Q2.** The IPD95R1K2P7 drain pad is 2.55 mm from the nearest gate/source pad. Verify the simultaneous VDS and ID trajectory against the [device safe operating area](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf#page=5) at actual junction temperature.
- **F1 and RV1.** Confirm pulse energy, limiting voltage, repetition rate, thermal behavior and fault interruption with the actual parts in the [assembly list](../README.md). The SPICE model leaves F1 intact and uses an isothermal varistor law.
- **D1 and dividers.** D1 cannot keep U1 within its limits on its own. For the ±4 kV model, an equal split gives 309 V on a [400 V startup resistor](https://jlcpcb.com/partdetail/C50670358) and up to 303 V on a [150 V detector or RX resistor](https://jlcpcb.com/partdetail/18110-0805W8F1103T5E/C17422). A pulse rating and unequal sharing analysis are required. The surge screen and a 60 s wiring mistake impose different stresses.

The repairless design needs a fast upstream current limit followed by a cutoff that stays open through repeated mains zero crossings and reconnects after sustained safe input. If repairless recovery also applies after an internal Q2 short, add an independent protection path capable of meeting that separate requirement and handle the resulting single-fault behavior. The ideal switch sensitivity rows quantify response-time tradeoffs only. A realizable switch requires its own blocking/SOA/surge screen, the correct independent gate supply and detector, and verification of the DALI sink current and edge timing. A public DALI protection disclosure describes fast cutoff with delayed restart, and a bus-powered commercial input module states accidental 110/230 V protection. These establish precedents for the requirement. [Overvoltage protection disclosure](https://patents.google.com/patent/EP2709227A1/en) · [EAE PBI10x datasheet](https://www.eaetechnology.com/upload/dosyalar/Datasheet-DALI-PBI10x-R-1-2.pdf#page=2)

## Reproduce and qualify

```sh
cd hardware/dali-button/v4b/sim
python3 -B fault_screen.py > fault_results.csv
```

[Fault data](fault_results.csv) use ngspice 47 with fitted semiconductor models and averaged buck rails. The differential surge wave uses the baseline double-exponential voltage with scalar source impedance. It does not generate the specified short-circuit current shape of a calibrated IEC 61000-4-5 generator. The model omits thermal failure, component aging, fuse opening, arcing, parasitics beyond the modeled 15 nH J1–F1 track and 8 nH D1 loop, enclosure effects, and injury hazards from common-mode mains voltage. Differential blocking leaves a conductive connection to the DALI terminals. Evaluate the accessible controls, programming pads, wiring and antenna under the applicable product safety standard. Obtain a qualified lab plan for both AC polarities and application phases, intermittent contact, duration and prospective current, initial power states, transient immunity, touch and insulation requirements, and post-fault DALI communication. [Combination-wave test overview](https://www.sca-shinyei.com/noiseken/standard-overview2)

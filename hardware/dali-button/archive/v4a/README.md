# DB4A · DALI input button · 17 December 2026

[Interactive placement and copper](index.html) · [EasyEDA Pro project](Dali_Button_V4A/Dali_Button_V4A.eprj3) · [Analog](previews/analog.svg) · [Digital](previews/digital.svg) · [Routing](previews/routing.svg)

**Engineering review only. Hold fabrication.** The current revision is Dali_Button_V4A. Keep the .eprj3 file beside its pcb and sch directories. The prototype has no mains safety approval, operational bootloader or production firmware.

## Board and cross-review

36 × 31.5 mm, 1134 mm², 7.35% less area than DB3. Top assembly, outer signal layers, two internal GND pours, outer GND pours, input cutout on all four. The enclosed sensor, keys, indicators, antenna, pads and debugger share the non-isolated DALI domain. Use an isolated bench supply for development. Disconnect the installed line before service. Never connect an earthed debugger or PC to a live installation.

| Route | Segments | Bends | Vias | Length, mm |
|---|---:|---:|---:|---:|
| Previous V4 | 761 | 564 | 77 | 939.67 |
| V4A initial | 758 | 542 | 83 | 935.65 |
| EasyEDA automatic trial | 877 | 581 | 77 | 917.43 |
| Selected V4A | 535 | 325 | 73 | 961.09 |

[Bend count](checks/routing.csv) counts non-collinear joins between exactly two trace endpoints on the same layer and net. Length sums all centrelines including stubs. The stock router reported 837 lines written. Its saved board contained 877 copper segments including 118 on the two inner layers, cutting up the GND reference. The selected pathfinder uses a 0.1 mm grid, congestion history, 45° routing, turn costs and dedicated connections for local capacitors. A second pass simplifies chains, preserves branches and adds short ground connections. J1, BR1, C7 and two stitch stubs received final manual edits. Total wire length increased 2.3% from V4 while the bend count fell 42.4%.

- [CAD checks](checks/easyeda.json) on a reopened copy in EasyEDA Pro 4.1.128 found 4 copper layers, 4 regenerated pours, empty ERC/DRC results, and matching networks at all 261 pins of 89 symbols including pads and test points. Format checks give one informational REF_UNVERIFIABLE per document. Native pin agreement checks the two documents against each other. Check all custom footprints against the purchased packages before release.
- [Independent geometry](checks/verification.txt) finds all 48 nets connected before pouring. Minimum trace 0.16 mm, copper gap 0.18 mm, copper to outline 0.30 mm, drill gap 0.481 mm. Through vias 0.60/0.30 mm. Cross-check DFM, solder mask, paste, copper fill slivers, thermals, inductance and return current paths in final fabrication output. Switching node and bridge paths use 0.36 mm. U4 to C6 and C7, SW to L1, L1 to C8/C9 stay on top. Validate L1 saturation at startup and current limit. See [AP63203 layout](https://www.diodes.com/datasheet/download/AP63200-AP63201-AP63203-AP63205.pdf#page=15).
- U8 bypasses pins 1, 24, 36 and 48 with 100 nF each. VDDA has 100 nF and 1 µF, C24 adds 10 µF. The ground plane is shared. Check effective capacitance under DC bias, impedance at U8, VDDIO2, BOOT0, reset and ADC source impedance. See [STM32L071](https://www.st.com/resource/en/datasheet/stm32l071cb.pdf#page=57) and [AN4467](https://www.st.com/resource/en/application_note/an4467-getting-started-with-stm32l0xx-hardware-development-stmicroelectronics.pdf).
- Independent electrical and simulation reviews caught the receiver loading, gate coupling with U6 unpowered, an inverted polarity mark in the assembly drawing and loss of edge timing at a 104 µs sampling step. The drawing now marks BR1 pin 3 as RECT positive and pin 4 as GND. Verify the marking on the purchased bridge. Added C34 at U2, changed R10/R11 and logged TIM2 timestamps on the MCU.

### Input protection

J1 pitch 6.35 mm, pad gap 4.10 mm. From J1.1 through F1.1 the worst projected gap to any foreign copper or pour envelope is 3.092 mm. The downstream C1 pads have just 0.95 mm. This is a routing constraint only. There is no isolation barrier. A safe open circuit on accidental 230 V and survival are both **unproven**. A fusible resistor and a transient suppressor alone give no guaranteed fault coordination. The 3.3 Ω [NFR25H](https://www.vishay.com/docs/28737/nfr25.pdf) reduces TX drop by 0.35 V at 250 mA relative to 4.7 Ω but increases fault current. The SMAJ24CA clamp may exceed downstream ratings. Check source impedance, fuse breaking capacity, let-through energy, resistor arc and flame behavior, C1, D1, BR1 and downstream absolute maxima. Define the relevant product standard, insulation, contamination, CTI, altitude, overvoltage category, case and wire restraint with a qualified safety lab. Redesign the entry and enlarge the protected area if required. [Insulation coordination background](https://www.ti.com/lit/ml/slup421/slup421.pdf).

### Driver choice

U2 MAX16052 controls RUN with hysteresis, roughly 5.65 V start, 4.6 V stop and a nominal 4 ms startup delay. U7 TLV7011 senses the bridge before storage through 33 kΩ / 3.9 kΩ with a nominal 0.713 V reference. The smaller divider draws up to roughly 0.6 mA. With U1 LT3092 near 4.03 mA, the **5 mA budget is a target**. Check tolerances, charging transients, leakage, reverse bias on inputs and unpowered ICs.

Keep U5 [TPS70950](https://www.ti.com/lit/ds/symlink/tps709.pdf) and U6 [SN74LVC1T45](https://www.ti.com/lit/ds/symlink/sn74lvc1t45.pdf) on both builds. U5 creates VDRV and supplies the RUN pull-up. U6 translates PA1 to VDRV. The nominal gate level is 4.85 V. The [Toshiba SSM3K341R,LF](https://toshiba.semicon-storage.com/info/docget.jsp?did=35714&prodName=SSM3K341R) is rated 60 V with maximum on resistance 69 mΩ at 4 V and 51 mΩ at 4.5 V under specified test conditions. Confirm Toshiba SOT-23F land fit. Check gate headroom when STORE drops. The two ICs add $0.6983 plus four capacitors, startup energy and sequencing risks. Component envelopes total 21.35 + 15.70 = 37.05 mm² or 3.27%. Eliminating them would require new placement, revised RUN bias and requalification.

The old shunt topology is valid. With R4 = 4.7 kΩ, R5 = 100 kΩ and 3.3 V GPIO the gate settles near 3.15 V. The [old IRLML0060](https://datasheet.lcsc.com/lcsc/2007171935_HUASHUO-IRLML0060_C700959.pdf#page=2) lacks a corresponding on-resistance guarantee. With 10 nF, one sensitivity case gives 372.7 µs low and 460.6 µs high. The [SPN2318W](https://www.syncpower.com/datasheet/SPN2318W.pdf) offers 2.5 V drive but only 40 V drain rating and no confirmed orderable JLC code. The [bipolar trials](checks/bipolar.csv) illustrate base current and saturation tradeoffs. A single 1 kΩ base feed failed to pull low in several model cases.

## Assembly and provisional cost

Use [PILOT](assembly/PILOT) for a common lot. JLC mounts 44 top-side passive parts from 18 Basic codes. Fit [18 common parts](assembly/PILOT/hand.csv) by hand and choose **exactly one** kit. LDO uses U3, C4, C5. Buck uses U4, L1, C6–C9. R21–R24 are optional. Leave C30 empty until antenna tuning. Other directories are complete, mutually exclusive BOM/CPL profiles. Never combine placement lists. Inspect origin, rotations, polarity and library matches in the assembly preview.

- J1 accepts the DALI pair. J2 is an unkeyed 2.54 mm through-hole strip. From left in top view use GND, SWCLK, SWDIO, NRST, VTref. Use underside pogo contacts or fit a rear header with pin order mirrored. A top housing has little room at C9. Pin 5 senses target voltage. Allow up to 12.5 mm above C2.
- J3 top to bottom is key 4, 3, 2, 1, common GND. Dry contacts only, PB12–PB15 pull-ups required. J4 left to right is LED1–4 anodes then common GND. The pad row occupies 9.45 × 1.45 mm with 2 mm pitch, 0.8 mm holes and no header. 10 kΩ yields roughly 130 µA for a red 2 V LED. Verify brightness. J5 is for an external NFC loop. [Pin table](assembly/pins.csv).

| Lot | Assumed bare PCB lot | Assembly service | With PCB and Basic parts | LDO total per board | Buck total per board |
|---:|---:|---:|---:|---:|---:|
| 5 | $5 | $10.41 | $16.54 | $18.87 | $19.99 |
| 10 | $10 | $11.12 | $23.38 | $17.90 | $19.02 |
| 50 | $30 | $16.75 | $58.06 | $16.72 | $17.84 |

[Price assumptions](assembly/cost.csv) and [stock snapshot](assembly/sourcing.csv) dated 17 December 2026. Public [Economic PCBA fees](https://jlcpcb.com/help/article/pcb-assembly-price) are $8.18 + $1.53 + 88 joints × $0.0016 per board. Basic parts add $0.2262 each. Extended feeder cost is $3.07 per type if automated. The bare board amounts are budgeting assumptions. No cart quote was obtained. Manual parts are valued at public JLC reference prices, with no guarantee of loose supply. Excludes labor at home, freight, tax, minimums, attrition, panel fees, leads, LED parts, antenna, enclosure, tooling and validation.

Stock covered the 50-board LDO BOM at the snapshot. [Q1 C2932178](https://jlcpcb.com/partdetail/TOSHIBA-SSM3K341RLF/C2932178) showed 23,825 at $0.184. [U4 C780769](https://jlcpcb.com/partdetail/C780769) showed zero immediately available. Recheck availability before using any quote. U1 and U8 dominate the BOM at $5.7538 and $4.8887. Packaging alternatives C670478 and C2053456 need procurement review. F1 changed from a low-stock 4.7 Ω part, C2 uses C432390 and R2 is 1%.

## Verification and release gates

1. [Edge tests](checks/edges.csv) use an equivalent bridge and a level-1 MOSFET. DB4 labels refer to the DB4A electrical values. For the selected cases 24/24 pass, legacy 7/36, SPN 16/24. [Corner tests](checks/corners.csv) pass 128/128 with an ideal timer. The IEC 62386-101:2018 Tables 11 and 21 screening subset checks swing at 20.5 V, transition windows and half-bit widths at 8 V. Neither this subset nor the models establish compliance or yield.
2. [Timer sweep](checks/clock.csv) passes 128/128 at commanded 416/417 µs. At ±1% frequency error 69/256 fail. The smallest nominal margin is about 0.45 µs. Verify oscillator precision over temperature, drift and ISR jitter. Evaluate a precision clock or qualified timing compensation before fabrication.
3. [External stimulus](checks/external.csv) uses a 5 µs forced edge with a full reservoir. At 20.5 V the RX low error falls from 247 to 21 µs with the new divider. The separate 3 µs gate stress reaches 1.527 V at 22.5 V in Hi-Z, above 1.5 V. Check actual current with nonlinear capacitances, startup, shutdown, leakage and the real output impedance. Measure immunity to collisions and common-mode transients.
4. [Power](checks/power.csv) is averaged, with effective storage 88 µF, 200 ms of heavy traffic and 40 ms without charge. Five of fifteen cases deassert RUN. Both rails hold at 1.82 mA. At 2.60 mA the LDO and 60% buck drop out. At 4 mA all fail. Test worst-case cold start, MLCC derating, minimum input, leakage, dropout, buck PFM and actual flash, RF and LED activity. The input load, gate drive and rail models are separate.
5. [GPIO log](checks/gpio.txt) records a Renode ARM test fixture in RAM toggling PB12–15, logging PA1 IDR and TIM2 timestamps. ngspice replays the waveform through a bridge, a controlled switch and receiver. The host uses Oxidali DaliBitbangPhy and the domain decoder for four keys, four voltages and four sample phases, 64 successful short-press decodes. Oxidali sends 0x01A0 through a simulated peer to PA0. Four receptions passed. This is sequential replay with ideal controller echo and fixed stimuli. No real-time arbitration, simultaneous buttons, operating firmware, full supply loop or RF simulation. [Mock input scenarios](checks/oxidali-input.txt) and [rule engine](checks/oxidali-rule-engine.txt) are separate suites. [127 policy examples](checks/policy.txt) exercise reference logic only.
6. Before release run a common-time bus simulation with the production MCU binary, competing masters, error injection, actual receiver feedback, signed updates, power interruption and recovery. Follow with isolated prototype measurements, DFM, mechanical, RF, EMC and qualified safety tests.

Reproduce from this directory inside the repository with Python 3.12, Shapely 2, C++17, ngspice, Renode, clang for ARMv6-M, Rust with LLVM tools and cached Cargo dependencies. The GPIO fixture uses the parent repository crates. The router uses fixed placement, writes to temporary storage and compares with native copper.

```sh
python3 verify.py
python3 routing/replay.py
python3 checks/policy.py
python3 gpio/run.py
for test in tx edges corners clock_margin external bipolar screen
do
    python3 "checks/$test.py" > "/tmp/db4a-$test.csv"
done
```

The clock sweep consumes the saved checks/corners.csv. When changing model parameters, regenerate that file first. CSV output includes failed electrical cases. A successful process exit alone only confirms completion.

## Firmware and controller contract

These requirements apply to DB4A and the controller. The current test firmware covers only a subset.

**Default to events only per key.** Four independent type 1 instances targeting Parts 103 and 301. Press, release, short, double, long start, repeat, stop, stuck and free. Provide individual debounce, timing, filters, event addressing, groups, priorities and enable settings. Exercise concurrent contacts, timer boundaries and queue overflow. Support commissioning, short addressing, search, identification, DTR, repeated configuration commands, bank 0, polling, quiescence, reset and power-cycle persistence. Expose Part 332 feedback features only for installed channels, with levels, timing and read-back. Confirm applicable [DALI Alliance editions](https://www.dali-alliance.org/dali2/status.html) and conformance separately.

| Per-key mode | Action owner |
|---|---|
| Events | Central logic handles the event. The button sends no lighting commands. |
| Local | Embedded application controller always performs the binding. Prevent central processing of the same gesture. Other keys remain independent. |
| Failsafe | Send events while a controller lease is valid. After expiry and a guard interval, handle new gestures locally. |

The active automation handler sends an authenticated health signal with identity and generation. Initial test values are a 2 s period, 6 s validity and 1 s guard. Ordinary traffic and silence cannot establish health. Wait the full window on boot. Require ownership handover and two healthy signals to resume. Latch the owner through the whole gesture including the double-press window. Drop expired events. Bus power is required for transmission. Test partitions, concurrent recovery, duplicate suppression and a single missed signal.

**Bindings.** Select short address 0–63, group 0–15 or explicit broadcast. Scenes 0–15 require a destination. Support off, explicit level, last nonzero level, scene recall, toggle, steps and hold-to-dim. Stop repeats on release and terminate dimming according to the chosen command. Monitor echo, bus occupancy, priorities, collisions and backoff. Never replay relative actions or toggle blindly on uncertain delivery.

**Multiple masters.** Keep a versioned map of group members by gear short address and timestamped confirmed levels. Foreign commands, fades and scenes invalidate affected readings. Account for per-member scene MASK.

1. Refresh stale levels with individual QUERY ACTUAL LEVEL before a toggle. A collective reply cannot establish each member's level. Missing replies, collisions, 255 and moving levels mean unknown.
2. If all are confirmed off, turn on. If all are known and any is on, turn off. Defer on unknown status or membership, bound retries and report failure. Bind an unconditional ON or OFF for emergency use if required.
3. Invalidate and restart on competing commands or membership changes. Verify after fade completion. Independent masters cannot guarantee atomic toggles. Serialize decisions for overlapping targets under a single cooperating owner.
4. Make freshness and polling budgets configurable. Example TTL is 500 ms. Large groups may exceed it. Refresh in the background with rate limits and event priority. Apply the unknown-state policy if the budget expires.

## Configuration and updates

Use one schema with board ID, version, length, checksum and revision counter. Support capabilities, read, prepare, block transfer, verify, commit, abort and status. A single writer across both transports. Include owner, expiry, authentication, authorization, replay prevention, idempotent retries and read-back. Maintain two configuration records with sequence numbers and commit markers. Recover the prior valid configuration. Preserve factory identity and keys on service reset.

- **NFC.** [ST25DV04KC](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf), I²C and GPO. A provisioned ID is readable passively. Confirmed configuration and MCU updates require bus power. Stream through the mailbox. EEPROM capacity is 512 bytes. Initially limit total messages to 240 bytes and read MB_CTRL_Dyn first. Respect [ES0617](https://www.st.com/resource/en/errata_sheet/es0617-st25dv04kc-st25dv16kc-and-st25dv64kc-device-limitations-stmicroelectronics.pdf) for 256-byte transfers. Place the external coil behind the faceplate. At 28.5 pF excluding parasitics, 13.56 MHz gives 4.83 µH. Measure with leads and housing, allow a smaller inductance and space for C30 trimming. Test phones and field loss.
- **DALI.** Configure standard features via 103/301/332. Negotiate a versioned private protocol using a permitted manufacturer memory bank with addressed read/write, fragmentation, acknowledged offsets and resume. Verify bank eligibility, locking and DTR interference. For firmware use a matching [Part 105](https://www.dali-alliance.org/dali/firmware.html) edition or an explicitly negotiated private profile between owned peers. Discover capabilities first. Avoid reserved opcodes on shared buses. A 32-bit path requires PHY, sniffer and simulator changes in dali2rust. Keep the existing worker as sole transmitter. Measure full-image duration and preemption for events and replies.
- **Updates.** Preliminary [STM32L071CZT6](https://www.st.com/resource/en/datasheet/stm32l071cb.pdf) budget of 32 KiB protected loader, two 64 KiB slots including signatures and 32 KiB reserve. Verify bank boundaries, protection, sizes, vectors and RAM. Use slot-specific links. Check supply, write only the inactive slot, verify target, version, hash and signature against a pinned public key. Journal redundantly, watchdog trial boot, confirm after self-test and communication, roll back on failure. Advance version floor only after confirmation. Test resume and power cuts on both transports. SWD remains the provisioning and recovery path.
- **Service.** Log resets, supply dips, overflows, collisions, absent members, role changes and update results with bounded wear. Develop a desktop test client first. The mobile app is deferred.

At one useful byte per 24-bit DALI frame and 1200 bit/s, the 24 data bits alone require at least 21.8 minutes for 64 KiB. Start, stop, arbitration, addressing, retries, verification and responses add time. This lower bound applies to that private encoding. Provide progress, cancellation and resume. Test NFC first for interactive service.

# OXIDALI DB4B · 38 × 38 mm

[Routing and simulation review](checks/review/README.md)

[Current H100 board, C3 15 nF, startup and load tests](sim/c315/README.md) · [Earlier divider study](sim/precision_h100/README.md)

[Previous H100 clock, 9.5 V TX, persistent settings and startup reserve](sim/tx95/README.md)

[JLCPCB order files](jlcpcb) · [EasyEDA Pro project](Dali_Button_V4B/Dali_Button_V4B.eprj3) · [Top assembly](previews/assembly.svg) · [Both faces](previews/surfaces.png) · [BOM](assembly/bom.csv) · [Prices and stock](assembly/prices.csv) · [Gerbers and drill files](fabrication)

**H100-P1b is frozen for bench prototyping.** Its circuit is that of H100-P1, so the simulations named after P1 apply to it. The DALI board has no galvanic isolation. Field use and production remain on hold. Open the .eprj3 with its adjacent pcb and sch folders. This is the main four-layer V4B design with a 1,444 mm² bounding rectangle. The layout uses the top face for every component, including through-hole parts. Bottom copper and wire labels remain.

R38–R43 form two columns on a 3.205 mm pitch. All six references are printed on top. The [silkscreen index](checks/legends.csv) lists 37 references on top and 77 on the back. The [assembly map](previews/assembly.svg) also shows the connectors and test points. See the [last eight placement changes](sim/c315/prototype.csv).

## Input budget and design

[Simulation report](sim/README.md) · [Firmware](firmware/README.md) · [NFC provisioning](firmware/NFC.md)

**J1 target current is 3 mA for the complete board.** R1 = 24.9 kΩ and R2 = 120 Ω set 2.085 mA nominal LT3092 current. [C1](https://jlcpcb.com/partdetail/C388907) is 220 pF, 100 V C0G. The [H100 review](sim/f1/report.md) covers the fitted protection and F1 alternatives. The earlier [30 µs rise test](sim/ramp_profile.csv) uses a 0 to 22.5 V ramp from a 3 Ω source. A live contact can charge the exposed capacitances much faster. [Startup traces](previews/startup.svg) and [sweep](sim/current_budget.csv).

[Block diagram](previews/system.svg) · [Power and analog](previews/analog.svg) · [MCU and interfaces](previews/digital.svg) · [Protection](previews/protection.svg)

J1 feeds F1, RV1 and BR1. The return path uses Q2 and R28 (1 Ω). R47 (100 Ω, C844642) feeds U1_IN. D10 (BZT52H-B24,115, C478190) connects its cathode to U1_IN and anode to CHARGE. U1 charges C2 (100 µF, 35 V) through D2. U2 enables U4 about 60 ms after STORE crosses the rising threshold with C3 at 15 nF. U5 supplies the gate driver. The receive network reaches U7 through R10. D8 is BAV170,215 on VIN_N. D9 is BAT54C on GX. U8 receives on PA0, drives TX on PA1 through U6 and Q1, and measures STORE on PA2. Confirm timing, polarity, leakage, fault energy and power margins on hardware.

[Assembly instructions](assembly/README.md) · [Full assembly with U9](assembly/README.md#full-assembly-with-u9) · [Allocation by plan](assembly/allocation.csv) · [Estimated costs](assembly/cost.csv)

## Assembly and sourcing

[Placement](placement/placement.csv) lists all 127 CAD origins in mm from the lower left, viewed from above. Rotations are counterclockwise. Check machine library rotations and centroids before assembly. Dots mark pin 1. Match BR1 and C2 to the polarity marks.

| Population | Quantity per board | Instructions |
| --- | ---: | --- |
| Top reflow | 110 | Includes U9 ST25DV64KC-IE6S3 for NFC, C31 and R25–R27 |
| Top through-hole | 3 | JLCPCB fits C2, F1 and RV1 from above. Inspect each prototype against the [mechanical requirements](assembly/README.md#mechanical-review) |
| Unfilled | 14 | Leave C30 open. J1–J5 and TP1–TP8 are PCB features |

U4 uses [AP63200WU-7](https://jlcpcb.com/partdetail/C2071868), L1 6.8 µH, R45 150 kΩ, R46 47 kΩ and C41 100 pF, 3.353 V nominal. Keep these together. The schematic also shows the legacy fixed alternative for reference. The order covers all 113 fitted parts. The top paste layer has 305 openings and excludes C30, through holes and test points.

The [material estimate](assembly/prices.csv) includes all 63 part numbers. [Economic Top](assembly/README.md#full-assembly-with-u9) has no planned hand placements. Verify stock, fees and placement in the actual order.

C7, C34, C37 and C38 retain their original parts. R28 remains 1206. R13 is 95.3 kΩ. U9 is the SO8N ST25DV64KC-IE6S3 with a 504-byte NDEF area.

## Electrical and mechanical review

- The [release check](checks/release_files.py) validates the six native files, the assembly properties and the 15 fabrication files against the [manifest](checks/easyeda.json). The saved EasyEDA ERC and DRC results apply to the earlier hashes under `prior_native_checks`. The BOM and paste changes have independent file checks.
- Run `python3 checks/verify.py` with Shapely 2.1 or later in this checkout. The [result](checks/verification.txt) includes nominal envelopes, connectivity independent of the pour, and the [V4B spacing rules](placement/place.py). The projected full-voltage target across layers is 2.50 mm. Intact divider sections use proportional spacing with a 1 mm floor. Ordinary same-group copper uses 0.15 mm on the same layer. Native DRC checks ordinary pour clearance.
- BR1 uses [MDD ABS10](https://datasheet.lcsc.com/datasheet/pdf/b613c3587cc45abe0760b7c155d1bb59.pdf#page=3), 4.00 × 6.29 mm pad centers and 1.00 × 2.00 mm lands of its LCSC footprint. Confirm the exact supplied lead geometry and polarity. The AC pair is on the left, positive at lower right and negative at upper right.
- Q2 remains [IPD95R1K2P7](https://jlcpcb.com/partdetail/C536916) in DPAK. Its LCSC footprint leaves 1.93 mm between tab and leads, so the board uses the library footprint TO-252-2_L6.6-W6.1-P4.58-LS9.9-TL. Tab and lead pad centers are 6.85 mm apart along the body axis, against 6.30 mm in the [Infineon drawing](https://www.infineon.com/package/PG-TO252-3-345). The resulting nominal copper gap is 2.79 mm. The lead lands reach 0.19 mm past the heel of a nominal package. Verify heel and tab overlap, solder mask, tolerances, stencil and heat transfer on a sample. Package leads can have smaller gaps than the PCB lands.
- R29–R31 use [220 kΩ HV0805](https://jlcpcb.com/partdetail/C50670358). R34–R36 and R38–R43 use [100 kΩ HV0805](https://jlcpcb.com/partdetail/C414833) with [43 kΩ at R11](https://jlcpcb.com/partdetail/C8329). All twelve HV0805 parts stand on a library footprint with 1.00 × 1.25 mm lands and a 1.00 mm gap, inside the land pattern of the [HV05 datasheet](https://www.uni-royal.cn/images/userfile/file/1731556386e26ddac06e30fabe.pdf). With 253 V RMS across a three-resistor string, the ideal equal share is 119.3 V peak and 71.1 mW per 100 kΩ part. Check pulse sharing and temperature derating.
- F1 is upstream of RV1. The 1 kV, 2 Ω experiment exceeds the repetitive pulse chart. Single-shot survival and fault interruption remain unverified. See the [F1 comparison](sim/f1/report.md).
- Power, timing and fault energy still require hardware qualification. The copper screen cannot establish [clearance and creepage compliance](https://www.ti.com/document-viewer/lit/html/SSZTBV8/GUID-07C2F756-E174-4D11-BF2D-3E5BE1BDA530) or survival of a 230 V misconnection. All contacts, SWD and the antenna may become live.

## Routing and inspection

[Placement](placement/placement.svg) · [Tracks](previews/tracks.svg) · [BR1 and Q2](previews/gaps.svg) · [Silkscreen check](checks/silk.txt) · [Top 3D](previews/3d_top.png) · [Bottom 3D](previews/3d_bottom.png)

All 72 named nets are connected without relying on the shaped GND pour on Inner1. Top, Inner2 and bottom carry 763 track segments. There are 110 through vias. No copper of another net lies on the top layer under the bodies of F1 and RV1: DA_B passes below F1 on the bottom layer, and the copper check refuses a board where it does not. The [copper check](checks/copper.txt) found no project rule violations. The tightest full-voltage spacing is 2.505 mm between C36.1 and D1.1. Each AC and DC pair on BR1 measures 3.00 mm. The nominal envelope margin between parts is 0.15 mm. The 3D views use [109 models](checks/models.csv). Use the assembly map for a complete reference.

## Reproduction

Run here with Python 3, NumPy 2, Shapely 2.1+, ngspice, clang++ and patch. The [fabrication](fabrication) folder holds the checked Gerber and drill files of the board. After a board edit, export it again. checks/fabrication.py compares its copper and drills with the project, and checks/silk.py measures its silkscreen and mask gaps. The router replay reached zero unresolved nets at iteration 39 on the updated pads. It checks a separate solver run. The H100-P1b PCB includes manual escape routing, local adjustments and the EasyEDA ground pour. Its geometry is verified by checks/verify.py and the native exports.

```sh
python3 checks/release_files.py
python3 checks/deck.py
python3 -m unittest discover -s checks
python3 placement/place.py
python3 checks/copper.py
python3 checks/verify.py
python3 checks/views.py
python3 routing/replay.py | python3 routing/smooth.py > /tmp/db4b-routes
python3 assembly/cost.py
python3 checks/legends.py
python3 checks/silk.py fabrication
python3 checks/fabrication.py fabrication checks/routes.csv
```

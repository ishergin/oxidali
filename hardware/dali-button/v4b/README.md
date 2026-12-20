# OXIDALI DB4B · 38 × 38 mm

[EasyEDA Pro project](Dali_Button_V4B/Dali_Button_V4B.eprj3) · [Top assembly](previews/assembly.svg) · [Both faces](previews/surfaces.png) · [BOM](assembly/bom.csv) · [Prices and stock](assembly/prices.csv)

**Non-isolated DALI prototype. Hold fabrication and field use.** Open the .eprj3 with its adjacent pcb and sch folders. This is the main four-layer V4B design with a 1,444 mm² bounding rectangle. The layout uses the top face for every component, including through-hole parts. Bottom copper and wire labels remain.

## Input budget and design

[Simulation report](sim/README.md) · [Firmware](firmware/README.md) · [NFC provisioning](firmware/NFC.md)

**3 mA is the target for the complete board at J1.** With R1 at 24.9 kΩ and [R2 at 120 Ω ±1%, C22787](https://jlcpcb.com/partdetail/0603WAF1200T5E/C22787), the nominal LT3092 charging current is 2.085 mA. The separate [current budget](sim/current_budget.csv) tracks startup and load cases. The target alone does not guarantee peak current during connection.

[Block diagram](previews/system.svg) · [Power and analog](previews/analog.svg) · [MCU and interfaces](previews/digital.svg) · [Protection](previews/protection.svg)

J1 feeds F1, RV1 and BR1. The return path uses Q2 and R28 (1 Ω). U1 charges C2 (100 µF, 35 V) through D2. U2 enables U4 from STORE. U5 supplies the gate driver. The receive network reaches U7 through R10. D8 is BAV170,215 on VIN_N. D9 is BAT54C on GX. U8 receives on PA0, drives TX on PA1 through U6 and Q1, and measures STORE on PA2. Confirm timing, polarity, leakage, fault energy and power margins on hardware.

[Assembly instructions](assembly/README.md) · [Allocation by plan](assembly/allocation.csv) · [Estimated costs](assembly/cost.csv)

## Assembly and sourcing

[Placement](placement/placement.csv) lists all 125 CAD origins in mm from the lower left, viewed from above. Rotations are counterclockwise. Check machine library rotations and centroids before assembly. Dots mark pin 1. Match BR1 and C2 to the polarity marks.

| Population | Quantity per board | Instructions |
| --- | ---: | --- |
| Top reflow | 106 | JLCPCB rows marked SMT in the BOM |
| Top through-hole | 3 | Fit C2, F1 and RV1 from above |
| D8 | 1 | Hand fit the specified Nexperia BAV170,215 |
| U9 | 1 | Procure ST25DV04KC-IE6S3 separately and hand fit for NFC. C31 and R25–R27 are in the reflow set |
| Unfilled | 14 | Leave C30 open. J1–J5 and TP1–TP8 are PCB features |

U4 uses [AP63200WU-7](https://jlcpcb.com/partdetail/C2071868), L1 6.8 µH, R45 196 kΩ, R46 62 kΩ and C41 100 pF. Keep these together. The schematic also shows the legacy fixed alternative for reference. The CAD BOM excludes U9 and C30. D8 stays in the parts list for separate purchase. The stencil excludes all three and the test points.

The [component estimate](assembly/prices.csv) for ten boards is **$153.4820 excluding U9** ($15.35 each rounded). JLCPCB accounts for $151.9720. [D8 at JLCPCB](https://jlcpcb.com/partdetail/C109309) showed six. [Mouser](https://www.mouser.com/en/ProductDetail/Nexperia/BAV170215?qs=me8TqzrmIYWsp%252BbHAdDOXA%3D%3D) listed the same diode at $1.51 for ten. [U9](https://jlcpcb.com/partdetail/C3304276) showed eight, so the table gives its single-unit reference price only. Stock is a catalog snapshot. Prices use aggregate quantities and exclude attrition, minimum order adjustments, assembly, feeder fees, boards, shipping and taxes. No parts were reserved.

There are 26 resistors and 19 capacitors in 0402 and 12 divider resistors in 0805. These 57 parts cost $0.1342 per board. The 16 V [100 nF capacitors](https://jlcpcb.com/partdetail/C1525) serve low-voltage nodes. C7, C34, C37 and C38 retain their original parts. R28 remains 1206.

## Electrical and mechanical review

- [Native checks](checks/easyeda.json) cover a fresh reopen with no schematic import, a rebuilt GND pour, ERC, DRC and a Gerber export. All 336 pin assignments agree with the original netlist. The stencil covers 290 pads with 293 openings, including four windows on the Q2 tab. There is no bottom stencil. Check the 0.0836 mm minimum mask web, 0.50/0.25 mm vias and panel margins with the [fabricator](https://jlcpcb.com/capabilities/pcb-capabilities).
- Run `python3 checks/verify.py` with Shapely 2.1 or later in this checkout. The [result](checks/verification.txt) includes nominal envelopes, connectivity independent of the pour, and the [V4B spacing rules](placement/place.py). The projected full-voltage target across layers is 2.50 mm. Intact divider sections use proportional spacing with a 1 mm floor. Ordinary same-group copper uses 0.15 mm on the same layer. Native DRC checks ordinary pour clearance.
- BR1 uses [MDD ABS10](https://datasheet.lcsc.com/datasheet/pdf/b613c3587cc45abe0760b7c155d1bb59.pdf#page=3), 4.00 × 5.72 mm pad centers and 1.00 × 1.32 mm lands. Confirm the exact supplied lead geometry and polarity. The AC pair is on the left, positive at lower right and negative at upper right.
- Q2 remains [IPD95R1K2P7](https://jlcpcb.com/partdetail/C536916) in DPAK. The custom pattern increases tab-to-lead pad center spacing from 6.30 to 6.85 mm along the body axis relative to the [Infineon drawing](https://www.infineon.com/package/PG-TO252-3-345). The resulting nominal copper gap is 2.55 mm. Verify heel and tab overlap, solder mask, tolerances, stencil and heat transfer on a sample. Package leads can have smaller gaps than the PCB lands.
- R29–R31 use [330 kΩ, 400 V](https://jlcpcb.com/partdetail/407015-HV05W8F3303T5E/C414825). R34–R36 and R38–R43 use [110 kΩ, 150 V](https://jlcpcb.com/partdetail/18110-0805W8F1103T5E/C17422). Both are 125 mW parts. Check temperature derating, pulses, uneven division and resistor faults. Confirm L1 saturation at startup, D3/D6 fit, wiring exits and enclosure space. Models are missing for BR1, C2, F1, RV1 and unfilled C30.
- The stated differential surge level is 1 kV through 42 Ω: F1 carries the surge current and its pulse rating ends between 1 and 2 kV there; through 2 Ω a 1 kV surge exceeds it about 15 times ([sim](sim/README.md#review-questions)). Proposed part changes and open points are in the [review](REVIEW.md).
- Power, timing and fault energy still require hardware qualification. The copper screen cannot establish [clearance and creepage compliance](https://www.ti.com/document-viewer/lit/html/SSZTBV8/GUID-07C2F756-E174-4D11-BF2D-3E5BE1BDA530) or survival of a 230 V misconnection. All contacts, SWD and the antenna may become live.

## Routing and inspection

[Placement](placement/placement.svg) · [Tracks](previews/tracks.svg) · [BR1 and Q2](previews/gaps.svg) · [Silkscreen check](checks/silk.txt) · [Top 3D](previews/3d_top.png) · [Bottom 3D](previews/3d_bottom.png)

All 71 named nets are connected without relying on the shaped GND pour on Inner1. Top, Inner2 and bottom carry 678 track segments. There are 109 through vias. No copper of another net lies on the top layer under the bodies of F1 and RV1: DA_B passes below F1 on the bottom layer, and the copper check refuses a board where it does not. The [copper check](checks/copper.txt) found no project rule violations. Full-voltage pairs reach their minimum of 2.55 mm at Q2. Each AC and DC pair on BR1 measures 3.00 mm. The nominal envelope margin between parts is 0.15 mm. The 3D views use [107 models](checks/models.csv). Use the assembly map for a complete reference.

## Reproduction

Run from this directory with Python 3, Shapely 2.1+, clang++ and patch. For the final command supply an unpacked native Gerber export. The placement, views and cost commands rebuild their reports. The router applies the V4B patch to the bundled solver in a temporary directory. Replay closes at iteration 35, and smoothing reduces 935 segments to 677. The DA_B escape below F1 is then placed by hand on the bottom layer with one more via, which gives 678 segments and 109 vias; every other route and via matches the solver output. The Gerber comparison in [easyeda.json](checks/easyeda.json) names the board hash it was taken from; export again before ordering.

```sh
python3 checks/deck.py
python3 placement/place.py
python3 checks/copper.py
python3 checks/verify.py
python3 checks/views.py
python3 routing/replay.py | python3 routing/smooth.py > /tmp/db4b-routes
python3 assembly/cost.py
python3 checks/silk.py /path/to/unpacked-gerbers
```

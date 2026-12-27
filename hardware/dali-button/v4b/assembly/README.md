# DB4B assembly and cost

The [main BOM](bom.csv) contains one row per CAD designator for the 38 × 38 mm board. All parts enter from the top. Use the [assembly map](../previews/assembly.svg) and the [position list](../placement/placement.csv) for review. The coordinates are CAD origins. Confirm machine rotation and centroid conventions, especially on BR1 and Q2.

R47 and D10 are both Extended. Use the polarity mark for D10 pin 1 (U1_IN). C2 positive faces D7. C1 remains 220 pF.

R14 and R15 are now [Viking AR02BTC4703](https://www.lcsc.com/product-detail/C319591.html) and [Viking ARG02BTC4702](https://www.lcsc.com/product-detail/C5122071.html). Both are Extended 0402, ±0.1%, ±25 ppm/K. Economic Basic and Selected leave them for hand assembly. Economic Top includes both. C3 uses [FH 0603B153K500NT](https://jlcpcb.com/partdetail/C1596), 15 nF, 50 V, X7R, ±10%, 0603. C18 is [FH 0402B102K500NT](https://jlcpcb.com/partdetail/C1523), 1 nF, 50 V, X7R, ±10%, 0402 Basic. [Startup measurements in simulation](../sim/c315/README.md) cover the C3 delay.

## Pilot population

Use **BUCK_ADJ+NFC+LED / Economic Top** to reproduce the main assembly plan in [allocation.csv](allocation.csv). U4 AP63200WU-7, L1 6.8 µH, R45 150 kΩ, R46 47 kΩ and C41 100 pF form one set. R2 is [120 Ω ±1%, 0603, C22787](https://jlcpcb.com/partdetail/0603WAF1200T5E/C22787) for the 3 mA input budget. Keep R28 at 1 Ω and C2 at 100 µF.

| Operation | Pieces per board | Selection |
| --- | ---: | --- |
| Top reflow | 109 | Source JLCPCB, mount SMT |
| Hand fit on top | 3 | C2, F1 and RV1 through holes |
| Separately purchased | 1 | U9 ST25DV64KC-IE6S3. Install by hand. C31 and R25–R27 are reflowed |
| DNP | 1 | C30 reserved for tuning |
| PCB features | 13 | J1–J5 and TP1–TP8 |

The native EasyEDA parts export excludes U9 and C30. Only the pilot reflow selection matches the checked 297 stencil openings on 297 pads. The Q2 tab has one opening of its full 31.7 mm². JLCPCB divides large tab openings itself ([stencil rules](https://jlcpcb.com/help/article/opening-process-standard-of-stencil)), so do not ask for a stencil that follows the paste layer 1:1. Other populations or reduced machine lists need a matching stencil.

The [stock and price table](prices.csv) groups the main population by order code. The [catalog evidence](catalog_evidence.csv) records a snapshot of the public JLCPCB part pages, including reference prices, Basic/Extended class, stock, presale quantities, minimum quantities and loss figures. At the ten-board price breaks the material subtotal without U9 is $154.468. Ten [U9 tags](https://www.lcsc.com/product-detail/C3304275.html) cost a separate $13.328 ($1.3328 each), making the total material reference $167.796. No order or reservation has been made.

## Planning estimates

[Cost tables](cost.csv) reuse the pilot material unit prices for batch comparisons and separately quote U9 at the LCSC quantity break for each finished lot. For ten Economic Top boards including NFC support and LED resistors, the estimate is $253.25 plus $13.33 for separately purchased U9, or $266.58 before hand labor, delivery and tax. Hand labor adds $10.00 at the default $0.25 per placement, including U9 installation, giving $276.58. Verify component stock, loose part sourcing, attrition, minimum quantities, extended feeders, tooling and panel approval before ordering.

### Component availability and qualification

- U1 LT3092ITS8#TRMPBF has 76 in JLCPCB and 74 available for presale. [LT3092ITS8#TRPBF](https://jlcpcb.com/partdetail/C670478) uses the same industrial-temperature part in a larger reel size and has 50 listed (49 presale). Retain the industrial grade and the TSOT-23-8 footprint. [ADI datasheet](https://www.analog.com/media/en/technical-documentation/data-sheets/lt3092.pdf).
- U8 STM32L071CZT6 has 63 in JLCPCB and 62 available for presale. The exact stocked part also has a [DigiKey ordering page](https://www.digikey.com/en/products/detail/stmicroelectronics/STM32L071CZT6/6166983) for larger quantities.
- U9 [ST25DV64KC-IE6S3](https://www.lcsc.com/product-detail/C3304275.html) uses the SO8N open-drain GPO variant with 64 Kbit of EEPROM. LCSC listed 213 pieces and [JLCPCB](https://jlcpcb.com/partdetail/C3304275) listed 51, with 42 available for presale. Purchase U9 separately and fit it by hand to its pads, which have no paste opening. The firmware uses a fixed 504-byte NDEF area and low EEPROM addresses. Verify NFC provisioning, power and antenna behavior with the actual tag. [ST family datasheet](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf).
- C1, C33 and C36 are C0G. Do not substitute a generic X7R for them. C1 and C33 share the 100 V [GCM1885C2A221JA16D](https://jlcpcb.com/partdetail/C388907).
- L1 [Sunlord SWPA3015S6R8MT](https://datasheet.lcsc.com/datasheet/pdf/dc27f0913034a1bfb18554ababd47a88.pdf#page=5) is 6.8 µH ±20%, maximum DCR 0.260 Ω, with 0.85 A saturation and heat-rating current entries (1.10 A typical). The datasheet qualifies the previously unverified current figures. Verify the actual buck peak current and temperature at startup.
- R34–R36 and R38–R43 use [HV05W8F1003T5E](https://jlcpcb.com/partdetail/C414833). R11 uses [0402WGF4302TCE](https://jlcpcb.com/partdetail/C8329). R37 remains 47 kΩ. Verify reel class and quantity breaks with the actual order.
- The 100 kΩ 400 V 0805 alternatives [UNI-ROYAL HV05W8F1003T5E](https://jlcpcb.com/partdetail/C414833) and [Yageo RV0805FR-07100KL](https://jlcpcb.com/partdetail/C2842077) have 4,306 and 5,022 in JLCPCB respectively. UNI-ROYAL 120 kΩ HV05W8F1203T5E has zero stock. Three 100 kΩ resistors reduce the string to 300 kΩ and require a new threshold, timing and fault review before changing the design.

The [JLCPCB price schedule](https://jlcpcb.com/help/article/pcb-assembly-price) gives single-side setup and stencil totals of $9.71 for Economic and $33.77 for Standard. The model uses $0.0016 per SMT joint. The Standard comparison assumes at least two assembled four-board panels and five fabricated panels. An example two-by-two panel with 2 mm separation and two 5 mm rails measures 78 × 88 mm. Confirm rails, tooling and fiducials with the assembler. PCB budgets of $2 for five singles and $15 for five panels are allowances. The model adds $0.50 per extra single and $2.50 per extra panel.

The fixed AP63203 comparison uses [separate reference prices](fixed_comparison.csv), 4.7 µH and 0 Ω at R45 with R46 and C41 open. It is a costing scenario only. The fixed U4 snapshot showed zero stock. Use the adjustable population in the main BOM. Plans labeled Basic, Selected and Core change the machine list. Standard SMT+THT assumes the assembler accepts the through-hole parts. U9 remains a hand placement in all scenarios that include it.

## Mechanical review

**F1 height is a voltage clearance.** Its live end cap stands next to pad R41.1 of the other DA wire, so only height separates the two. Fit F1 with its underside at least 3.3 mm above the board, held there by a ceramic spacer or an insulating sleeve, before 230 V is ever connected. [verify.py](../checks/verify.py) derives this height from the layout. The height also keeps the heat of a fusing F1 off the board.

- **C2.** Its can stands 0.54–0.79 mm from the pads of the RXB divider R42 and R43, and 0.29 mm with the largest can the [data sheet](https://datasheet.lcsc.com/datasheet/pdf/6ac90d75e8c50a853b6ce1ace9853f70.pdf#page=1) allows, 6.8 mm across and 12.5 mm long. The live end cap of F1 passes 1.8 mm from that can. Both are live during a mains fault: put polyimide tape around the can on the sides of R42, R43 and F1, because the sleeve alone is not a verified insulation. Fit C2 after D7 and R47 are soldered and keep it upright: the largest can leaves 0.09 mm to D7 and 0.11 mm to R47.
- **J1.** The 1.6 mm holes take solid wire up to 1.5 mm². The board gives no strain relief, so the housing has to.
- **J2.** Pad 1 is GND, the square pad, and pad 5 is 3V3; the bottom silkscreen shows G, C, D, R, V. A connector plugged in reversed swaps the supply and ground. Use a probe that only senses the target supply and does not drive it. A header fits from the bottom only: on top its body collides with C6 and C9.
- **J3.** Only volt-free contacts between K1–K4 and G. A DA wire on a KEY terminal puts about 22 V through 1 kΩ on a pin rated for 7.3 V and destroys the controller.
- **STORE.** Measure it at D7 pin 1. TP2 is 0.23 mm from a 3V3 pad, and a slipped probe puts STORE on 3V3.
- **Vias.** Order them tented. The nearest hole is 0.08 mm from a mask opening, at U9.6.
- **Outline.** Order a routed outline. Copper reaches 0.32 mm from the edge, too close for a V-cut, and there is no mounting hole. The housing has to hold the board and insulate its edge.

Check the input leads, the staggered RV1 leads (6 mm pitch, 3 mm offset), F1 lead forming, C2 height, D3/D6 fillets, BR1 polarity, Q2 tab and pin overlap, and the 0.1011 mm top mask web. The spacing and thermal checks still require physical samples. See the [project notes](../README.md).

## Encoder variant

An encoder on K1 and K2 needs C26 and C27 of 10 nF, [CL05B103KB5NNNC](https://jlcpcb.com/partdetail/C15195) (C15195, Basic), in place of the 100 nF in the BOM. With 100 nF an opening contact takes 3.6 ms to cross the input threshold, 8.6 ms at the limits, and the encoder stops counting at 3.5 turns per second, 1.45 at the limits. The BOM keeps 100 nF for push buttons.

## Programming

Write the `device` image to a board without U9 and `device-nfc` to a board with it, after `provision` has prepared the tag ([BUTTON.md](../firmware/BUTTON.md#build)). An update over the bus never turns one into the other. Program the option bytes over SWD together with the first image. Set `BOR_LEV` to 1011 (falling threshold about 2.5 V) and read it back; `db4b_brownout` in the `device` image shows the level in use. Do not rely on the level the part arrives with: the reference manual contradicts itself on it. Without the brownout reset the controller keeps running below its minimum supply each time the bus goes away.

## Rebuild

Run from v4b to rebuild the BOM and estimates.

```sh
python3 assembly/cost.py
python3 assembly/cost.py --batches 5 10 20 50 --hand-rate 0.25 --standard-tooling 16.42 --output /tmp/db4b-estimate
```

## Assembly exports

Export the BOM and the pick and place file from EasyEDA Pro. Add the LCSC Part # property to the BOM columns: the default Supplier Part column is empty in this project. Then remove C2, F1 and RV1 from the machine order. The BOM lists them, but they are fitted by hand. U9 is separately sourced and is not in the BOM. The complete paste layer is for Economic Top only.

Every part of the BOM stands on a footprint of the LCSC library, and the exported rotation follows the library footprint of its order code. Only J1–J5 and TP1–TP8, which are holes and pads of the board, are drawn in this project. Check pin 1 in the assembler preview.

The drill export has two files. `Drill_PTH_Through.DRL` lists all 135 plated holes and `Drill_PTH_Through_Via.DRL` repeats the 110 vias among them. Upload both as exported and check that the order preview counts 135.

Every part but fourteen uses the footprint of its own order code. The others use a different library footprint:

| Parts | Library footprint | Reason |
| --- | --- | --- |
| R29–R31, R34–R36, R38–R43 | RES-SMD_L2.0-W1.3_QXDHRJ | R0805 leaves 0.87 mm between its pads, the dividers need 1 mm. This one leaves 1.00 mm with 1.00 × 1.25 mm lands and 3.00 mm overall, inside the pattern the resistor manufacturer recommends. No 0805 resistor for 400 V in the catalog has a footprint of its own with such a gap |
| Q2 | TO-252-2_L6.6-W6.1-P4.58-LS9.9-TL | The footprint of the code leaves 1.93 mm between tab and leads, 2.5 mm is required |
| F1 | RES-TH_BD2.5-L6.5-P10.00-D0.6 | The code has no footprint. The leads are bent to the pitch |

U9 and C30 use library footprints with the paste openings switched off.

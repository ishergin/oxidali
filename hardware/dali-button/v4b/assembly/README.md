# DB4B assembly and cost

The [main BOM](bom.csv) contains one row per CAD designator for the 38 × 38 mm board. All parts enter from the top. Use the [assembly map](../previews/assembly.svg) and the [position list](../placement/placement.csv) for review. The coordinates are CAD origins. Confirm machine rotation and centroid conventions, especially on BR1 and Q2.

## Pilot population

Use **BUCK_ADJ+NFC+LED / Economic Top** to reproduce the main assembly plan in [allocation.csv](allocation.csv). U4 AP63200WU-7, L1 6.8 µH, R45 196 kΩ, R46 62 kΩ and C41 100 pF form one set. R2 is [120 Ω ±1%, 0603, C22787](https://jlcpcb.com/partdetail/0603WAF1200T5E/C22787) for the 3 mA input budget. Keep R28 at 1 Ω and C2 at 100 µF.

| Operation | Pieces per board | Selection |
| --- | ---: | --- |
| Top reflow | 106 | Source JLCPCB, mount SMT |
| Hand fit on top | 3 | C2, F1 and RV1 through holes |
| Hand fit on top | 1 | D8 BAV170,215 from Mouser. D9 remains BAT54C |
| Owner supplied | 1 | U9 ST25DV04KC-IE6S3. Install by hand. C31 and R25–R27 are reflowed |
| DNP | 1 | C30 reserved for tuning |
| PCB features | 13 | J1–J5 and TP1–TP8 |

The native EasyEDA parts export includes D8 and excludes U9 and C30. Exclude D8 from the machine order. Only the pilot reflow selection matches the checked 293 stencil openings on 290 pads. The Q2 tab uses four openings. Other populations or reduced machine lists need a matching stencil.

The [stock and price table](prices.csv) groups the main population by order code, with links to each catalog page. At the ten-board price breaks JLCPCB items total $151.972 and D8 adds $1.51 for ten [Nexperia diodes](https://www.mouser.com/en/ProductDetail/Nexperia/BAV170215?qs=me8TqzrmIYWsp%252BbHAdDOXA%3D%3D). The [JLCPCB D8 listing](https://jlcpcb.com/partdetail/C109309) showed six available. U9 is outside the $153.482 material total. Its price is for information only. No order or reservation has been made.

## Planning estimates

[Cost tables](cost.csv) reuse the pilot material unit prices for batch comparisons. For ten Economic Top boards including NFC support and LED resistors, the estimate is $267.50 before hand labor, delivery and tax. Hand labor adds $12.50 at the default $0.25 per placement, including U9 installation. Verify component stock, loose part sourcing, attrition, minimum quantities, extended feeders, tooling and panel approval before ordering.

The [JLCPCB price schedule](https://jlcpcb.com/help/article/pcb-assembly-price) gives single-side setup and stencil totals of $9.71 for Economic and $33.77 for Standard. The model uses $0.0016 per SMT joint. The Standard comparison assumes at least two assembled four-board panels and five fabricated panels. An example two-by-two panel with 2 mm separation and two 5 mm rails measures 78 × 88 mm. Confirm rails, tooling and fiducials with the assembler. PCB budgets of $2 for five singles and $15 for five panels are allowances. The model adds $0.50 per extra single and $2.50 per extra panel.

The fixed AP63203 comparison uses [separate reference prices](fixed_comparison.csv), 4.7 µH and 0 Ω at R45 with R46 and C41 open. It is a costing scenario only. The fixed U4 snapshot showed zero stock. Use the adjustable population in the main BOM. Plans labeled Basic, Selected and Core change the machine list. Standard SMT+THT assumes the assembler accepts the through-hole parts. D8 and U9 remain hand placements in all scenarios that include them.

## Mechanical review

Fit F1 with its body 2–3 mm above the board, because it runs hot when it fuses. Check the input leads, the 5 mm RV1 pitch, F1 lead forming, C2 height, D3/D6 fillets, BR1 polarity, Q2 tab and pin overlap, and the 0.0836 mm top mask web. The spacing and thermal checks still require physical samples. See the [project notes](../README.md).

Run from v4b to rebuild the BOM and estimates.

```sh
python3 assembly/cost.py
python3 assembly/cost.py --batches 5 10 20 50 --hand-rate 0.25 --standard-tooling 16.42 --output /tmp/db4b-estimate
```

# Silkscreen generator

`silk.py` rewrites the silkscreen of `Dali_Button_V4A/pcb/DB4_36x31_5.epcb2` from the
placement and the netlist in that file. It removes every silk record of the PCB document
(`LINE`, `POLY`, `STRING` on layers 3 and 4), moves the designator attributes and appends
new `POLY` and `STRING` records. Copper, mask, paste, drills and the outline are not
touched. Running it on its own output gives the same result.

    python silk/silk.py <in.epcb2> <out.epcb2>      # needs shapely
    EasyEDA-Pro format validate --file <out.epcb2>
    EasyEDA-Pro open --path <copy>/Dali_Button_V4A.eprj3 --headless true
    EasyEDA-Pro invoke --session <id> --code-file silk/export_gerber.js > check.json
    python silk/verify_silk.py <gerber_dir> <image_prefix>   # needs shapely, matplotlib

`export_gerber.js` runs the DRC and returns the Gerber archive as base64 in `value.b64`.
`verify_silk.py` measures the exported silk against the exported mask openings, the
component holes and the board edge, and renders both sides.

The run stops when a legend disagrees with the netlist (`LEGEND_NETS`), when a pin-1 or
polarity mark has no place, or when a bottom legend has no place. Designators and top
labels that do not fit are listed in the report and left out.

Facts the generator depends on:

- A silk line must be a `POLY`; a `LINE` on a silk layer is not exported to Gerber.
- Glyph height of the default font is about `0.54 * fontSize + strokeWidth`; the advance
  is about `0.6 * fontSize` per character.
- The exported mask opening is about 0.075 mm larger than the pad on each side.
- Text keeps 0.16 mm from a mask opening, the ticks of chip parts 0.08 mm, which is
  0.155 mm from the pad copper. Lines keep 0.325 mm from the board edge.

`previews/silk_top.svg` and `previews/silk_bottom.svg` are rendered from the exported Gerbers;
the bottom is seen from the bottom.

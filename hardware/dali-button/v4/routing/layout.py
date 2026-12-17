"""Read fixed DB4A placement in mm, origin at upper left. Outputs stay in a scratch directory."""

from pathlib import Path

root = Path.cwd()
parts = {}
for line in Path(__file__).with_name("pads").read_text().splitlines():
    name, *coords, ref = line.split()
    parts.setdefault(ref, {"pads": []})["pads"].append((name, *map(float, coords)))

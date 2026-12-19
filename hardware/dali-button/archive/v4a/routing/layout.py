from pathlib import Path

root = Path.cwd()
parts = {}
for line in Path(__file__).with_name("pads").read_text().splitlines():
    name, *coords, ref = line.split()
    parts.setdefault(ref, {"pads": []})["pads"].append((name, *map(float, coords)))

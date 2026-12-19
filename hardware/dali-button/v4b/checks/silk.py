import itertools
from pathlib import Path
import re
import sys

from shapely import Point, box, unary_union

import gbr


def mask_windows(path):
    codes = {}
    for line in path.read_text().splitlines():
        match = re.match(r"%ADD(\d+)RoundRect,([\d.]+)X", line)
        if match:
            codes[match[1]] = float(match[2]) / 2
    radii = []
    for line in path.read_text().splitlines():
        select = re.fullmatch(r"G54D(\d+)\*", line)
        if select:
            radius = codes.get(select[1], 0)
        if line.endswith("D03*"):
            radii.append(radius)
    pads = gbr.read(path)
    if len(radii) != len(pads) or any(kind != "flash" for kind, _, _ in pads):
        raise ValueError("Expected a mask made only of pad flashes")
    return [round_rect(shape, r) if r else shape for (_, shape, _), r in zip(pads, radii)]


def round_rect(shape, r):
    a, b, c, d = shape.bounds
    return box(a + 2*r, b + 2*r, c - 2*r, d - 2*r).buffer(r, 16)


def holes(path, exclude=()):
    tools = {}
    for line in path.read_text().splitlines():
        if m := re.fullmatch(r"T(\d+)C([\d.]+)", line):
            tools[m[1]] = float(m[2])
        if m := re.fullmatch(r"T(\d+)", line):
            diameter = tools[m[1]]
        if m := re.fullmatch(r"X(-?[\d.]+)Y(-?[\d.]+)", line):
            if (float(m[1]), float(m[2])) not in exclude:
                yield Point(float(m[1]), float(m[2])).buffer(diameter / 2)


def verify(folder, face, suffix):
    silk = gbr.union(folder / f"Gerber_{face}SilkscreenLayer.G{suffix}O")
    windows = mask_windows(folder / f"Gerber_{face}SolderMaskLayer.G{suffix}S")
    mask = unary_union(windows)
    web = min(a.distance(b) for a, b in itertools.combinations(windows, 2))
    edge = box(.8, .8, 37.2, 37.2).buffer(.8)
    via_path = folder / "Drill_PTH_Through_Via.DRL"
    via = unary_union(list(holes(via_path)))
    centers = {(float(x), float(y)) for x, y in re.findall(r"X(-?[\d.]+)Y(-?[\d.]+)", via_path.read_text())}
    pth = unary_union(list(holes(folder / "Drill_PTH_Through.DRL", centers)))
    distances = [silk.distance(x) for x in (mask, pth, via, edge.exterior)]
    print(face, "mask, PTH, via, edge, mask web (mm)", *(f"{d:.4f}" for d in distances + [web]))
    print("Silk on exposed pads (mm²)", silk.intersection(mask).area)
    return edge.contains(silk) and all(d >= limit for d, limit in zip(distances, [.15, .1, .05, .3]))


if __name__ == "__main__":
    passed = [verify(Path(sys.argv[1]), *side) for side in [("Top", "T"), ("Bottom", "B")]]
    sys.exit(int(not all(passed)))

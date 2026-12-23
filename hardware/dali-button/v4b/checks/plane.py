from collections import defaultdict
import csv
from pathlib import Path
import sys

from shapely import LineString, box, unary_union

import gbr
from copper import MM, read_board

THICKNESS_MM = {1: .035, 2: .035, 16: .01524}
RHO = .01724


def projection(strokes, fill):
    layers = defaultdict(list)
    for layer, segment in strokes:
        layers[layer].append(segment)
    paths = [unary_union(group) for group in layers.values()]
    return sum(line.length for line in paths), sum(line.difference(fill).length for line in paths)


def nets(board):
    groups = defaultdict(list)
    for track in board["LINE"].values():
        coords = [(track[k+"X"] * MM, track[k+"Y"] * MM) for k in ("start", "end")]
        groups[track["netName"]].append((track["layerId"], track["width"] * MM, LineString(coords)))
    return groups


def measure(items, fill):
    length, gap = projection([(layer, line) for layer, _, line in items], fill)
    resistance = sum(RHO * line.length / (w * THICKNESS_MM[layer]) for layer, w, line in items)
    return round(length, 4), round(gap, 4), round(resistance, 5)


def output(folder, dest):
    _, board = read_board()
    artwork = gbr.read(next(folder.glob("*.G1")))
    plane = unary_union([g for _, g, group in artwork if group[0] == "Copper"])
    edge = box(.8, .8, 37.2, 37.2).buffer(.8)
    assert plane.geom_type == "Polygon" and edge.contains(plane)
    print(f"GND to edge {plane.distance(edge.exterior):.4f} mm")
    with dest.open("w") as stream:
        rows = csv.writer(stream, lineterminator="\n")
        rows.writerow(["Net", "Distinct_mm", "Outside_GND_mm", "All_segments_series_mOhm"])
        for name, items in sorted(nets(board).items()):
            rows.writerow([name, *measure(items, plane)])


if __name__ == "__main__":
    output(*map(Path, sys.argv[1:]))

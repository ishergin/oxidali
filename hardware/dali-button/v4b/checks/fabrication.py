import csv
import itertools
import math
from collections import defaultdict
from pathlib import Path
import sys

from shapely import Point, STRtree, get_parts, unary_union

import gbr
from copper import MM, THROUGH, place, read_board, read_pads, routes
from silk import holes

LAYERS = {1: "GTL", 15: "G1", 16: "G2", 2: "GBL"}
WIDTH = .15
DRILL_OFFSET = .0005


def free_ends(lines, metals):
    index = STRtree([row[-1] for row in metals])
    for key, v in lines.items():
        for end in ("start", "end"):
            pos = Point(v[end + "X"] * MM, v[end + "Y"] * MM)
            nearby = index.query(pos, predicate="dwithin", distance=.0001)
            others = (metals[i][:3] for i in nearby)
            if not any(k != key and n == v["netName"] and face in (THROUGH, v["layerId"]) for k, n, face in others):
                yield key, v["netName"], end


def check_joins(piece, terminals):
    if len(terminals) < 2:
        return
    core = get_parts(piece.buffer(-WIDTH / 2, quad_segs=24))
    if not any(all(p.contains(pt) for pt in terminals.values()) for p in core):
        raise ValueError(f"neck below {WIDTH} mm near {sorted(terminals)}")


def islands(shapes, terminals):
    pieces = get_parts(unary_union(shapes))
    index = STRtree(pieces)
    groups = [defaultdict(dict) for _ in pieces]
    for key, net, _, g in terminals:
        hit, = index.query(g.centroid, predicate="intersects")
        groups[hit][net or key][key] = g.centroid
    for piece, group in zip(pieces, groups, strict=True):
        if len(group) != 1:
            raise ValueError(f"floating copper or short at {piece.bounds}: {sorted(group)}")
        net, = group
        yield net, piece, group[net]


def check_continuity(groups):
    for net, clusters in groups.items():
        connected = set(clusters[0])
        for _ in clusters:
            for cluster in clusters:
                if connected.intersection(cluster):
                    connected.update(cluster)
        if any(not connected.issuperset(cluster) for cluster in clusters):
            raise ValueError(f"Gerber open circuit {net}: {clusters}")


def check_drill_subset(plated, vias):
    rings = {tuple(round(d, 5) for d in g.bounds) for g in plated}
    keys = [tuple(round(d, 5) for d in g.bounds) for g in vias]
    if len(keys) != len(set(keys)) or not rings.issuperset(keys):
        raise ValueError("duplicate or mismatched via drill")


def drills(folder, terminals):
    via_file = folder / "Drill_PTH_Through_Via.DRL"
    plated_file = folder / "Drill_PTH_Through.DRL"
    contacts = [(k, net, g) for k, net, layer, g in terminals if layer == THROUGH]
    plated, vias = list(holes(plated_file)), list(holes(via_file))
    check_drill_subset(plated, vias)
    for hole in plated:
        p = hole.centroid
        contact = min(contacts, key=lambda c: p.distance(c[2].centroid))
        contacts.remove(contact)
        key, net, pad = contact
        assert p.distance(pad.centroid) < DRILL_OFFSET, key
        r = (hole.bounds[2] - hole.bounds[0]) / 2
        yield key, net, p, r, p.distance(pad.exterior) - r
    assert not contacts and len(vias) == 110


def check_holes(folder, terminals, lines, vias, metals):
    rows = list(drills(folder, terminals))
    assert len(rows) == 135
    mixed = min(a[2].distance(b[2]) - a[3] - b[3] for a in rows if a[0] in vias for b in rows if b[0] not in vias)
    print(f"Via to through pad drill gap {mixed:.4f} mm, via drill centers and diameters match both files")
    assert mixed >= .3
    for via, clearance, ring in [(True, .20, .125), (False, .28, .20)]:
        group = [x for x in rows if (x[0] in vias) == via]
        annulus = min(x[-1] for x in group)
        spacing = min(a[2].distance(b[2]) - a[3] - b[3] for a, b in itertools.combinations(group, 2))
        gap = min(p.distance(g) - r for _, net, p, r, _ in group
                  for k, n, _, g in metals if net != n and k in lines)
        print(f"{len(group)} {'vias' if via else 'PTH pads'}: ring {annulus:.4f}, drill gap {spacing:.4f}, "
              f"drill to foreign track {gap:.4f} mm")
        assert annulus >= ring - .0001 and gap >= clearance and spacing >= .3
        if via:
            assert set(x[0] for x in group) == set(vias) and all(abs(x[3] - .125) < 1e-6 for x in group)


def check_plane(drawing, terminals, metals):
    fill = unary_union([g for _, g, group in drawing if group[0] == "Copper"])
    assert fill.geom_type == "Polygon" and fill.is_valid
    through = [t for t in terminals if t[2] == THROUGH]
    attached = [k for k, n, _, g in through if n == "GND" and fill.intersects(g)]
    gap = min(g.distance(fill) for k, n, _, g in through if n != "GND")
    hv, key = min((g.distance(fill), k) for k, n, _, g in metals if place.required(n, "GND") == place.FULL)
    print(f"Inner1 GND: {fill.area:.3f} mm2, 1 island, {len(attached)} through contacts, "
          f"foreign pads {gap:.4f} mm, full voltage {hv:.4f} mm at {key}")
    assert attached and gap >= place.LOW
    for key, net, layer, geom in metals:
        need = place.required("GND", net)
        if need > place.LOW:
            assert geom.distance(fill) >= need - .00001, key


def verify_artwork(drawing, metals, layer):
    actual = unary_union([g for _, g, group in drawing if group[0] != "Copper"])
    expected = unary_union([g for _, _, face, g in metals if face in (THROUGH, layer)])
    for a, b in ((actual, expected), (expected, actual)):
        extra = a.difference(b.buffer(.002))
        if extra.area > 1e-9:
            raise ValueError(f"L{layer} artwork differs from CAD near {extra.bounds}")
    if layer != 15 and any(group[0] == "Copper" for _, _, group in drawing):
        raise ValueError(f"Unexpected pour on L{layer}")


def review_gerbers(folder, terminals, metals, warnings):
    groups = defaultdict(list)
    for layer, suffix in LAYERS.items():
        drawing = gbr.read(next(folder.glob("*." + suffix)))
        verify_artwork(drawing, metals, layer)
        if layer == 15:
            check_plane(drawing, terminals, metals)
        contacts = [p for p in terminals if p[2] in (layer, THROUGH)]
        for net, piece, terminals_on_piece in islands([g for _, g, _ in drawing], contacts):
            groups[net].append(set(terminals_on_piece))
            try:
                check_joins(piece, terminals_on_piece)
            except ValueError as error:
                warnings.append(f"{suffix} {net} {error}")
    check_continuity(groups)
    print(f"Gerber continuity: {len({n for _, n, _, _ in terminals if n})} nets, "
          f"{sum(map(len, groups.values()))} connected copper regions on four layers")


def line_stats(v):
    dx, dy = (abs(v["start" + i] - v["end" + i]) * MM for i in "XY")
    assert min(dx, dy, abs(dx - dy)) < .0001 and max(dx, dy) > 0
    assert v["width"] * MM >= .127
    return math.hypot(dx, dy)


def report_nets(board, dest):
    lines = defaultdict(list)
    for v in board["LINE"].values():
        lines[v["netName"]].append(v)
    with dest.open("w") as stream:
        rows = csv.writer(stream, lineterminator="\n")
        rows.writerow(["Net", "Segments", "Widths_mm", "Top_mm", "Inner2_mm", "Bottom_mm", "Vias"])
        for net, records in sorted(lines.items()):
            widths = sorted({round(v["width"] * MM, 3) for v in records})
            totals = [sum(line_stats(v) for v in records if v["layerId"] == i) for i in (1, 16, 2)]
            vias = sum(v["netName"] == net for v in board["VIA"].values())
            rows.writerow([net, len(records), " ".join(map(str, widths)), *(round(t, 4) for t in totals), vias])


def main(folder, dest):
    docs, board = read_board()
    metals = list(read_pads(docs, board)) + [t for t in routes(board) if t[0] not in board["POUR"]]
    lines = board["LINE"]
    terminals = [p for p in metals if p[0] not in lines]
    warnings = [f"free endpoint {n} {key} {end}" for key, n, end in free_ends(lines, metals)]
    check_holes(folder, terminals, lines, board["VIA"], metals)
    review_gerbers(folder, terminals, metals, warnings)
    report_nets(board, dest)
    for item in warnings:
        print("Review", item)
    return bool(warnings)


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]), Path(sys.argv[2])))

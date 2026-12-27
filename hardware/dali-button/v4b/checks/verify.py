import csv
import itertools
import math
from collections import Counter, defaultdict
from pathlib import Path

from shapely import Point, STRtree, box

from copper import read_board, MM, THROUGH, place, read_pads, routes, violations

HERE = Path(__file__).resolve().parents[1]
F1_STANDOFF_MM = 3.3
CHIP_TERMINAL_MM = .6
C2_CAN_MAX_MM = 6.8
F1_BODY_MAX_MM = (6.5, 2.5)
BESIDE_C2_MAX_MM = {"D7": (2.8, 1.8), "R47": (3.3, 1.75)}


def placement(pcb, pads):
    with (HERE / "assembly/bom.csv").open() as stream:
        bom = {r["Reference"]: r for r in csv.DictReader(stream)}
    with (HERE / "placement/placement.csv").open() as stream:
        xy = {r["Designator"]: r for r in csv.DictReader(stream)}
    refs = {v["parentId"]: v["value"] for v in pcb["ATTR"].values() if v["key"] == "Designator"}
    assert set(xy) == set(bom) == set(refs.values()) and len(pcb["COMPONENT"]) == len(bom)
    bounds = defaultdict(list)
    for key, net, layer, geom in pads:
        bounds[key.split(".")[0]].append(geom.bounds)
    for cid, part in pcb["COMPONENT"].items():
        ref = refs[cid]
        x, y, rot = part["x"] * MM, part["y"] * MM, part["angle"]
        assert part["layerId"] == 1 and xy[ref]["Side"] == bom[ref]["Side"] == "Top", ref
        assert all(abs(a - float(xy[ref][k])) < .0001 for a, k in zip((x, y, rot % 360), ("X mm", "Y mm", "Rotation"))), ref
        body = place.body(ref, bom[ref]["PCB footprint"], x, y, rot)
        assert len(bounds[ref]) == int(bom[ref]["Pads"])
        if body:
            bounds[ref].append(body)
    check_bounds(bounds)


def check_bounds(bounds):
    boxes = {k: (min(a), min(b), max(c), max(d)) for k, group in bounds.items() for a, b, c, d in [zip(*group)]}
    gap = min((place.gap(boxes[i], boxes[j]), i, j) for i, j in itertools.combinations(boxes, 2))
    margin = min(min(a, b, 38 - c, 38 - d) for a, b, c, d in boxes.values())
    print(f"Top positions {len(boxes)}, bottom 0. Minimum nominal envelope gap {gap[0]:.4f} mm {gap[1]}/{gap[2]}, edge {margin:.4f} mm")
    assert gap[0] >= place.BODY_GAP - 1e-5 and margin >= place.EDGE - 1e-5


def connections(shapes, pours):
    index = STRtree([row[-1] for row in shapes])
    networks = Counter()
    seen = set()
    for i, (key, net, _, _) in enumerate(shapes):
        if i in seen or key in pours or not net:
            continue
        networks[net] += 1
        pending = {i}
        while pending:
            j = pending.pop()
            if j in seen:
                continue
            seen.add(j)
            _, _, layer, geom = shapes[j]
            for k in index.query(geom, predicate="intersects"):
                name, other, side, _ = shapes[k]
                if other == net and name not in pours and (side == layer or THROUGH in (side, layer)):
                    pending.add(k)
    assert len(networks) == 72 and set(networks.values()) == {1}, networks.most_common(5)


def clearances(shapes, pours):
    problems = list(violations(shapes, pours))
    print(f"Project copper violations {len(problems)}")
    assert not problems, problems[:5]
    outline = box(.8, .8, 37.2, 37.2).buffer(.8)
    assert all(outline.contains(row[-1]) for row in shapes)
    edge = min(row[-1].distance(outline.exterior) for row in shapes)
    print(f"Minimum copper to outline {edge:.4f} mm")
    assert edge >= .3 - 1e-5
    report_gaps(shapes, pours)
    critical_pads(shapes)


def report_gaps(shapes, pours):
    index = STRtree([row[-1] for row in shapes])
    gaps = {}
    for i, (name, net, layer, geom) in enumerate(shapes):
        for j in index.query(geom, predicate="dwithin", distance=3.1):
            key, other, side, shape = shapes[j]
            if i >= j or (net and net == other):
                continue
            need = place.required(net, other) or place.LOW
            if need == place.LOW and (key in pours or name in pours or (layer != side and THROUGH not in (layer, side))):
                continue
            pair = geom.distance(shape), name, net, key, other
            limit = round(need, 8)
            gaps[limit] = min(gaps.get(limit, pair), pair)
    for need, (gap, a, n, b, m) in sorted(gaps.items()):
        print(f"Minimum at {need:.4f} mm rule = {gap:.4f} mm   {a} {n} / {b} {m}")


def critical_pads(shapes):
    pads = {k: geom for k, _, _, geom in shapes if "." in k}
    for ref, number, others in (("Q2", 2, [1, 3]), ("BR1", 1, [2]), ("BR1", 3, [4])):
        spacing = min(pads[f"{ref}.{number}"].distance(pads[f"{ref}.{other}"]) for other in others)
        print(f"{ref} pad {number} to {others} = {spacing:.4f} mm")


def covered(pcb, shapes):
    refs = {v["parentId"]: v["value"] for v in pcb["ATTR"].values() if v["key"] == "Designator"}
    count = 0
    for cid, part in pcb["COMPONENT"].items():
        ref = refs[cid]
        own = {net for key, net, _, _ in shapes if key.startswith(ref + ".")}
        body = ref in place.THRU and place.body(ref, "", part["x"] * MM, part["y"] * MM, part["angle"])
        if not body or all(place.group(net) == "G" for net in own):
            continue
        under = [key for key, net, layer, geom in shapes
                 if layer in (1, THROUGH) and net not in own and geom.intersects(box(*body))]
        assert not under, (ref, under)
        count += 1
    print(f"High-voltage through-hole bodies over top copper of their own nets only {count}")


def standoff(pcb, pads):
    refs = {v["value"]: v["parentId"] for v in pcb["ATTR"].values() if v["key"] == "Designator"}
    part = pcb["COMPONENT"][refs["F1"]]
    body = box(*place.body("F1", "", part["x"] * MM, part["y"] * MM, part["angle"]))
    own = {net for key, net, _, _ in pads if key.startswith("F1.")}
    heights = []
    for key, net, _, geom in pads:
        need = 0 if net in own else max(place.required(net, other) for other in own)
        gap = geom.distance(body)
        if gap < need:
            heights.append((math.sqrt(need**2 - gap**2) + CHIP_TERMINAL_MM, gap, key, net))
    height, gap, key, net = max(heights)
    print(f"F1 body to {key} {net} = {gap:.4f} mm in plan. Underside at least {height:.2f} mm above the board, "
          f"assembly instruction {F1_STANDOFF_MM} mm")
    assert height <= F1_STANDOFF_MM


def can(pcb, pads):
    refs = {v["value"]: v["parentId"] for v in pcb["ATTR"].values() if v["key"] == "Designator"}
    at = {ref: pcb["COMPONENT"][refs[ref]] for ref in ("C2", "F1", *BESIDE_C2_MAX_MM)}
    centre = Point(at["C2"]["x"] * MM, at["C2"]["y"] * MM)

    def room(ref, size):
        return centre.distance(box(*place.box(at[ref]["x"] * MM, at[ref]["y"] * MM, *size, at[ref]["angle"]))) - C2_CAN_MAX_MM / 2

    beside = {ref: room(ref, size) for ref, size in BESIDE_C2_MAX_MM.items()}
    divider = min(geom.distance(centre) for key, _, _, geom in pads if key.startswith(("R42.", "R43."))) - C2_CAN_MAX_MM / 2
    print(f"C2 can at its largest {C2_CAN_MAX_MM} mm, in plan: " + ", ".join(f"{ref} {gap:.3f}" for ref, gap in beside.items())
          + f" to the largest bodies, R42 and R43 pads {divider:.3f}, F1 body {room('F1', F1_BODY_MAX_MM):.3f} mm")
    assert min(beside.values()) > 0


def main():
    docs, pcb = read_board()
    rect = pcb["POLY"]["e263"]["path"]
    assert rect[0] == "R" and all(abs(x * MM - y) < .0001 for x, y in zip(rect[1:], (0, 38, 38, 38, 0, .8)))
    pads = list(read_pads(docs, pcb))
    shapes = pads + list(routes(pcb))
    print(f"38 x 38 mm. {len(pads)} pads match V4B netlist. {len(pcb['LINE'])} tracks, {len(pcb['VIA'])} vias.")
    placement(pcb, pads)
    connections(shapes, pcb["POUR"])
    print("Connected named nets without relying on planes 72")
    clearances(shapes, pcb["POUR"])
    covered(pcb, shapes)
    standoff(pcb, pads)
    can(pcb, pads)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with assertions enabled")
    main()

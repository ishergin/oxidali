"""Offline checks for DB4 native files. Run with Python 3.12 + Shapely 2.2."""

import csv
import json
from collections import defaultdict
from itertools import combinations
from pathlib import Path

from shapely import LineString, Point, STRtree, box

ROOT = Path(__file__).resolve().parent
CAD = ROOT / "Dali_Button_V4A"
MM = 0.0254


def read_docs(path):
    docs = {}
    for line in path.read_text().splitlines():
        head, body = map(json.loads, line.rstrip("|").split("||", 1))
        if head["type"] == "DOCHEAD":
            doc = docs[body["docType"], body["uuid"]] = defaultdict(dict)
        else:
            rows = doc[head["type"]]
            assert head["id"] not in rows
            rows[head["id"]] = body
    return docs


def attrs(doc):
    return {(a["parentId"], a["key"]): a["value"] for a in doc["ATTR"].values()}


def schematic():
    pins = {}
    for path in sorted((CAD / "sch/Button").glob("*.esch2")):
        docs = read_docs(path)
        (page,) = (d for (kind, _), d in docs.items() if kind == "SCH_PAGE")
        a = attrs(page)
        wire = {}
        for line in page["LINE"].values():
            net = a[line["lineGroup"], "NET"]
            for side in ("start", "end"):
                key = line[side + "X"], line[side + "Y"]
                assert wire.setdefault(key, net) == net
        for ref, c in page["COMPONENT"].items():
            assert not (c["rotation"] or c["isMirror"])
            sym = docs["SYMBOL", a[ref, "Symbol"]]
            labels = attrs(sym)
            for i, pin in sym["PIN"].items():
                key = (a[ref, "Designator"], labels[i, "Pin Number"])
                assert key not in pins
                net = wire.get((c["x"] + pin["x"], c["y"] + pin["y"]), "")
                assert bool(net) != (a.get((ref + "-" + i, "NO_CONNECT")) == "yes"), key
                pins[key] = net

    return pins


def check():
    docs = read_docs(CAD / "pcb/DB4_36x31_5.epcb2")
    (pcb,) = (d for (kind, _), d in docs.items() if kind == "PCB")
    (outline,) = (d["path"] for d in pcb["POLY"].values() if d["layerId"] == 11)
    assert outline[0] == "R" and outline[1] == 0
    w, h, r = [round(outline[i] * MM, 4) for i in (3, 4, 6)]
    edge = box(r, r, w - r, h - r).buffer(r, quad_segs=64)
    assert (w, h) == (36, 31.5)
    a = attrs(pcb)
    board = {}
    copper, drills, lands, parent = [], {}, {}, {}
    positions = {}

    def add(name, net, layer, geom):
        parent[name] = name
        copper.append((name, net or name, layer, geom))

    def find(item):
        while item != parent[item]:
            parent[item] = parent[parent[item]]
            item = parent[item]
        return item

    for i, comp in pcb["COMPONENT"].items():
        fp = docs["FOOTPRINT", a[i, "Footprint"]]
        ref = a[i, "Designator"]
        angle = comp["angle"] % 360
        assert comp["layerId"] == 1 and angle in (0, 90, 180, 270)
        positions[ref] = (comp["x"] * MM, comp["y"] * MM, angle)
        for j, pad in fp["PAD"].items():
            num = pad["num"]
            pi = json.dumps(["PAD_NET", i, num, j], separators=(",", ":"))
            net = pcb["PAD_NET"][pi]["padNet"]
            assert (ref, num) not in board
            board[ref, num] = net
            name = ref + "." + num
            assert not any(
                pad[k]
                for k in ["padAngle", "relativeAngle", "padOffsetX", "padOffsetY"]
            )
            u, v = pad["centerX"], pad["centerY"]
            for _ in range(int(angle // 90)):
                u, v = -v, u
            x, y = (u + comp["x"]) * MM, (v + comp["y"]) * MM
            p = pad["defaultPad"]
            dx, dy = p["width"] * MM / 2, p["height"] * MM / 2
            if angle % 180:
                dx, dy = dy, dx
            if p["padType"] == "RECT":
                g = box(x - dx, y - dy, x + dx, y + dy)
            else:
                assert p["padType"] == "OVAL" and dx == dy
                g = Point(x, y).buffer(dx, quad_segs=64)
            lands[name] = g
            if pad["hole"]:
                assert pad["plated"] and pad["layerId"] == 12
                drills[name] = Point(x, y).buffer(
                    pad["hole"]["width"] * MM / 2, quad_segs=64
                )
            add(name, net, pad["layerId"], g)
    sch = schematic()
    assert board == sch, board.items() ^ sch.items()
    print(
        f"{len(positions)} components, {len(sch)} pins, {sum(map(bool, sch.values()))} connected pins. Schematic and PCB match."
    )
    widths = []
    for i, line in pcb["LINE"].items():
        if line["layerId"] in (1, 2):
            xy = [(line[q + "X"] * MM, line[q + "Y"] * MM) for q in ("start", "end")]
            widths.append(line["width"] * MM)
            add(
                i,
                line["netName"],
                line["layerId"],
                LineString(xy).buffer(widths[-1] / 2, quad_segs=64),
            )
    vias = set()
    for i, v in pcb["VIA"].items():
        pt = Point(v["centerX"] * MM, v["centerY"] * MM)
        vias.add(i)
        drills[i] = pt.buffer(v["holeDiameter"] * MM / 2, quad_segs=64)
        add(i, v["netName"], 12, pt.buffer(v["viaDiameter"] * MM / 2, quad_segs=64))
    print(f"{len(widths)} segments, min width {min(widths):.4f} mm. {len(vias)} vias.")
    tree = STRtree([g for _, _, _, g in copper])
    gap = (1.0,)
    for i, (key, net, layer, geom) in enumerate(copper):
        assert edge.contains(geom), key
        for j in tree.query(geom, predicate="dwithin", distance=0.5):
            name, other, z, obj = copper[j]
            if j <= i or (z != layer and 12 not in (z, layer)):
                continue
            d = geom.distance(obj)
            if net != other:
                gap = min(gap, (d, key, name))
            elif d < 1e-6:
                parent[find(key)] = find(name)
    groups = defaultdict(set)
    for k, n, _, _ in copper:
        groups[n].add(find(k))
    split = {n: roots for n, roots in groups.items() if len(roots) != 1}
    assert not split, split
    print(
        f"{len(set(board.values()) - {''})} named nets connected without pours, no split nets or detached traces."
    )
    margin = min(g.distance(edge.boundary) for _, _, _, g in copper)
    holes = min(drills[k].distance(drills[j]) for k, j in combinations(drills, 2))
    via = min((drills[i].distance(g), i, j) for i in vias for j, g in lands.items())
    print(
        f"Copper gap {gap[0]:.4f} mm ({gap[1]} to {gap[2]}). Edge clearance {margin:.4f} mm."
    )
    print(
        f"Drill gap {holes:.4f} mm. Via drill to nearest land {via[0]:.4f} mm ({via[1]} to {via[2]})."
    )
    assert gap[0] > 0.15239 and margin > 0.299 and holes > 0.249 and via[0] > 0
    # Conservative projected spacing across every copper layer. In DB4 each
    # fill has the same top-left cutout. Use its entire envelope as copper.
    raw = [g for _, n, _, g in copper if n == "DA_A"]
    assert len(pcb["POUR"]) == 4
    obstacle = [(k, g) for k, n, _, g in copper if n != "DA_A"]
    for k, pour in pcb["POUR"].items():
        (path,) = pour["path"]
        assert path[2] == "L"
        pts = path[:2] + path[3:]
        from shapely import Polygon

        obstacle.append(
            (k, Polygon([(x * MM, y * MM) for x, y in zip(pts[::2], pts[1::2])]))
        )
    rawgap, nearest = min((g.distance(q), k) for g in raw for k, q in obstacle)
    print(
        f"J1.1 through F1.1 to any other net or pour envelope: {rawgap:.3f} mm ({nearest})."
    )
    print(
        f"J1 pad gap {lands['J1.1'].distance(lands['J1.2']):.3f} mm. C1 pad gap {lands['C1.1'].distance(lands['C1.2']):.3f} mm."
    )
    assert rawgap >= 3
    return positions


def check_assembly(positions):
    top = ROOT / "assembly"

    def rows(path):
        with path.open(newline="") as src:
            return list(csv.DictReader(src))

    def check_refs(path):
        refs = set()
        for row in rows(path):
            ref = row["Designator"]
            assert ref not in refs and row["Layer"] == "Top"
            refs.add(ref)
            expect = positions[ref]
            got = [
                float(row[k].removesuffix("mm")) for k in ("Mid X", "Mid Y", "Rotation")
            ]
            assert all(abs(a - b) < 0.0005 for a, b in zip(expect, got)), ref
        return refs

    docs = read_docs(CAD / "pcb/DB4_36x31_5.epcb2")
    (pcb,) = (d for (kind, _), d in docs.items() if kind == "PCB")
    a = attrs(pcb)
    devices = {
        a[i, "Designator"]: docs["DEVICE", a[i, "Device"]]["META"]["META"]["attributes"]
        for i in pcb["COMPONENT"]
    }
    mount = {k for k, item in devices.items() if item["Add into BOM"] == "yes"}
    catalog = {row["LCSC Part #"]: row for row in rows(top / "catalog.csv")}
    kits = {}
    for variant in ("PILOT", "BUCK_LED", "BUCK_noLED", "LDO_LED", "LDO_noLED"):
        base = top / variant
        cpl = check_refs(base / "CPL.csv")
        hand = check_refs(base / "hand.csv")
        skip = {r["Designator"] for r in rows(base / "DNP.csv")}
        bom = {}
        for row in rows(base / "BOM.csv"):
            code = row["LCSC Part #"]
            assert catalog[code]["MPN"] == row["Comment"]
            assert catalog[code]["Package"] == row["Footprint"]
            for ref in row["Designator"].split(","):
                assert ref not in bom and ref[0] in "RC"
                assert devices[ref]["LCSC Part #"] == code
                assert devices[ref]["Manufacturer Part"] == row["Comment"]
                bom[ref] = code
        assert set(bom) == cpl
        assert not cpl & hand
        extra = []
        if variant == "PILOT":
            extra = [
                check_refs(base / ("add_" + b + ".csv")) for b in ("LDO", "BUCK", "LED")
            ]
            for group, block in zip(extra, ("LDO", "BUCK", "LED")):
                assert all(devices[k]["Variant"] == block for k in group)
        groups = [cpl, hand, skip, *extra]
        assert set.union(*groups) == mount and sum(map(len, groups)) == len(mount)
        assert "C30" in skip and {"U5", "U9", "U8"} <= hand
        mask = {"ALL", "NFC", *variant.split("_")}
        expected = {k for k in mount if devices[k]["Variant"] in mask}
        assert cpl | hand == expected
        kits[variant] = expected
        print(
            f"{variant}: {len(cpl)} JLC placements / {len(set(bom.values()))} codes / {len(hand)} manual base. Coordinate and population checks passed."
        )
    for profile in ("BUCK", "LDO"):
        for led in ("LED", "noLED"):
            combo = kits["PILOT"] | check_refs(
                top / "PILOT" / ("add_" + profile + ".csv")
            )
            if led == "LED":
                combo |= check_refs(top / "PILOT" / "add_LED.csv")
            assert combo == kits[profile + "_" + led]
            assert len(combo & {"U3", "U4"}) == 1


if __name__ == "__main__":
    check_assembly(check())

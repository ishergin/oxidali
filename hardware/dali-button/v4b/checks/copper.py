from collections import Counter, defaultdict
import json
from pathlib import Path
import sys

from shapely import LineString, Point, Polygon, STRtree, box

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "placement"))
import place

MM = 0.0254
THROUGH = 12


def read_board():
    docs = {}
    filename, = (ROOT / "Dali_Button_V4B/pcb").glob("*.epcb2")
    for line in filename.read_text().splitlines():
        header, data = line.split("||", 1)
        row = json.loads(header)
        kind = row["type"]
        data = data.rstrip("|")
        if kind == "DOCHEAD":
            meta = json.loads(data)
            doc = docs[meta["docType"], meta["uuid"]] = defaultdict(dict)
        elif data:
            doc[kind][row["id"]] = json.loads(data)
        else:
            doc[kind].pop(row["id"], None)
    board, = [doc for (kind, _), doc in docs.items() if kind == "PCB"]
    return docs, board


def pad_shape(pad, part):
    side, rot = part["layerId"], part["angle"]
    dx, dy = place.turn(pad["centerX"], pad["centerY"] * (1 if side == 1 else -1), rot)
    x, y = (part["x"] + dx) * MM, (part["y"] + dy) * MM
    spec = pad["defaultPad"]
    w, h = spec["width"] * MM, spec["height"] * MM
    angle = rot + pad["padAngle"]
    if spec["padType"] == "RECT" and angle % 90 == 0:
        return box(*place.box(x, y, w, h, angle))
    if spec["padType"] in ("OVAL", "ELLIPSE") and abs(w - h) < 1e-5:
        return Point(x, y).buffer(w / 2, 64)
    if spec["padType"] == "OVAL" and angle % 90 == 0:
        a, b, c, d = place.box(x, y, w, h, angle)
        r = min(w, h) / 2
        return LineString([(a + r, b + r), (c - r, d - r)]).buffer(r, 64)
    raise ValueError(f"Unsupported pad {spec} at {angle}")


def read_pads(docs, board):
    attrs = {(v["parentId"], v["key"]): v["value"] for v in board["ATTR"].values()}
    actual = defaultdict(dict)
    for cid, part in board["COMPONENT"].items():
        ref = attrs[cid, "Designator"]
        fp = attrs.get((cid, "Footprint"))
        if not fp:
            fp = docs["DEVICE", attrs[cid, "Device"]]["META"]["META"]["attributes"]["Footprint"]
        for pid, p in docs["FOOTPRINT", fp]["PAD"].items():
            key = json.dumps(["PAD_NET", cid, p["num"], pid], separators=(",", ":"))
            net = board["PAD_NET"][key]["padNet"] or ""
            actual[ref][p["num"]] = net
            layer = THROUGH if p["layerId"] == THROUGH else part["layerId"]
            yield (ref + "." + p["num"], net, layer, pad_shape(p, part))
    expected = json.loads((ROOT / "checks/netlist.json").read_text())
    if actual != {ref: props["pins"] for ref, props in expected.items()}:
        raise ValueError("PCB pins differ from netlist.json")


def routes(board):
    for key, v in board["LINE"].items():
        pts = [(v[p + "X"] * MM, v[p + "Y"] * MM) for p in ("start", "end")]
        yield key, v["netName"], v["layerId"], LineString(pts).buffer(v["width"] * MM / 2, 64)
    for key, v in board["VIA"].items():
        pt = Point(v["centerX"] * MM, v["centerY"] * MM)
        yield key, v["netName"], THROUGH, pt.buffer(v["viaDiameter"] * MM / 2, 64)
    for key, v in board["POUR"].items():
        path, = v["path"]
        if any(s != "L" for s in path if isinstance(s, str)):
            raise ValueError("Unsupported pour boundary")
        coords = [n * MM for n in path if not isinstance(n, str)]
        yield key, v["netName"], v["layerId"], Polygon(zip(coords[::2], coords[1::2]))


def violations(shapes, pours):
    index = STRtree([s[-1] for s in shapes])
    for i, (k, a, layer, shape) in enumerate(shapes):
        for j in index.query(shape, predicate="dwithin", distance=place.FULL + 0.01):
            name, b, side, other = shapes[j]
            if j <= i or (a and a == b):
                continue
            need = place.required(a, b) or place.LOW
            if need <= place.LOW:
                if k in pours or name in pours:
                    continue
                if layer != side and THROUGH not in (layer, side):
                    continue
            gap = shape.distance(other)
            if gap + 1e-5 < need:
                yield gap, f"{k} {a} L{layer} / {name} {b} L{side}", need


def main():
    docs, board = read_board()
    pads = list(read_pads(docs, board))
    shapes = pads + list(routes(board))
    layers = Counter(v["layerId"] for v in board["LINE"].values())
    errors = sorted(violations(shapes, board["POUR"]))
    print("Pads", len(pads), "named nets", len({s[1] for s in pads if s[1]}))
    print("Tracks by layer", dict(sorted(layers.items())), "vias", len(board["VIA"]))
    kinds = Counter()
    for d, pair, required in errors:
        left, right = (end.split()[0] for end in pair.split(" / "))
        if "." in left and left.split(".")[0] == right.split(".")[0]:
            kind = "within-footprint"
        elif left.startswith("BR1.") and right in board["LINE"]:
            kind = "bridge-to-track"
        else:
            kind = "other"
        kinds[kind] += 1
        print(f"FAIL {kind} {pair}   {d:.4f} mm < {required:.4f} mm")
    print(len(errors), "violations", dict(kinds))
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())

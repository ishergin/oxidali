import csv
import itertools
import json
import math
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
BOARD = (38.0, 38.0)
EDGE = 0.3
BODY_GAP = 0.15
LOW = 0.15
FLOOR = 1.0
FULL = 2.5
CORNERS = ("G", "M", "LA", "LF", "LB")
M_NETS = {"BRM", "HVS", "HVG", "HVB", "LIMB", "DETB", "DETA", "DETZ", "HVX"}
MIX = {"DA_A": {"LA": 1}, "DA_F": {"LF": 1}, "DA_B": {"LB": 1},
       "RXA1": {"LF": 2 / 3, "G": 1 / 3}, "RXA2": {"LF": 1 / 3, "G": 2 / 3},
       "RXB1": {"LB": 2 / 3, "G": 1 / 3}, "RXB2": {"LB": 1 / 3, "G": 2 / 3},
       "HVB1": {"G": 2 / 3, "M": 1 / 3}, "HVB2": {"G": 1 / 3, "M": 2 / 3},
       "DET1": {"G": 2 / 3, "M": 1 / 3}, "DET2": {"G": 1 / 3, "M": 2 / 3}}
BODY_MM = {
    "F1": (6.5, 2.6), "RV1": (9, 5), "C2": (6.3, 6.3), "L1": (3.2, 3.2),
    "BR1": (4.65, 5.25), "Y1": (3.2, 1.5), "U1": (3.1, 3.1), "U8": (7.2, 7.2),
    "U9": (4, 5), "Q2": (6.3, 6.8), "D1": (4.8, 2.9),
    **dict.fromkeys("D2 D3 D4 D5 D6 D7 D10".split(), (3, 1.9)),
    **dict.fromkeys("Q1 Q3 Q4 Q5 D8 D9 U4 U5 U6".split(), (1.85, 3.1)),
    **dict.fromkeys("U2 U7".split(), (3.1, 1.85)),
}
CHIP_MM = {
    "0402": (1.1, .6), "0603": (1.7, .9), "C0603_NOPASTE": (1.7, .9), "0805": (2.1, 1.35), "1206": (3.3, 1.7),
    "CAP-SMD_L2.0-W1.2": (2.1, 1.35), "CAP-SMD_L2.0-W1.25": (2.1, 1.35), "CAP-SMD_L3.2-W1.6": (3.3, 1.7),
}
COLOR = {"G": "#0f766e", "M": "#b45309", "LA": "#b91c1c", "LF": "#be185d", "LB": "#6d28d9", "mix": "#64748b"}


def potential(net):
    if net in MIX:
        return MIX[net]
    return {"M": 1} if net in M_NETS else {"G": 1}


def fraction(a, b):
    pa, pb = potential(a), potential(b)
    return 0.5 * sum(abs(pa.get(c, 0) - pb.get(c, 0)) for c in CORNERS)


def required(a, b):
    if a == b:
        return 0.0
    f = fraction(a, b)
    return LOW if f < 0.01 else max(FLOOR, FULL * f)


def group(net):
    p = potential(net)
    return next(iter(p)) if len(p) == 1 else "mix"


def turn(x, y, rot):
    t = math.radians(rot)
    return x * math.cos(t) - y * math.sin(t), x * math.sin(t) + y * math.cos(t)


def box(cx, cy, w, h, rot):
    if round(rot) % 180 == 90:
        w, h = h, w
    return cx - w / 2, cy - h / 2, cx + w / 2, cy + h / 2


def gap(a, b):
    dx = max(a[0] - b[2], b[0] - a[2], 0)
    dy = max(a[1] - b[3], b[1] - a[3], 0)
    return math.hypot(dx, dy)


def pad_gap(a, b):
    def core(pad):
        x, y, u, v = pad["box"]
        r = pad.get("radius", 0)
        return x + r, y + r, u - r, v - r

    return max(0, gap(core(a), core(b)) - a.get("radius", 0) - b.get("radius", 0))


def load():
    parts = json.loads((HERE / "parts.json").read_text())
    with (HERE / "placement.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    placed = {r["Designator"]: (float(r["X mm"]), float(r["Y mm"]), int(r["Rotation"]), r["Side"]) for r in rows}
    return parts, placed


def body(des, fp, x, y, rot):
    dims = BODY_MM.get(des, CHIP_MM.get(fp, CHIP_MM.get(fp[-4:])))
    if dims is None:
        if des.startswith(("J", "TP")):
            return None
        raise ValueError(f"Missing body dimensions for {des} ({fp})")
    off_x, off_y = turn(1.82 if des == "Q2" else 0, 0, rot)
    return box(x + off_x, y + off_y, *dims, rot)


def layout(parts, placed):
    pads, bodies = [], {}
    for des, (x, y, rot, side) in placed.items():
        flip = -1 if side == "Bottom" else 1
        boxes = []
        for p in parts[des]["pads"]:
            dx, dy = turn(p["x"], flip * p["y"], rot)
            b = box(x + dx, y + dy, p["w"], p["h"], rot)
            boxes.append(b)
            radius = p["w"] / 2 if p.get("shape") == "circle" else 0
            pads.append({"radius": radius, "des": des, "n": p["n"], "net": p["net"], "box": b, "side": "Both" if p["hole"] else side})
        envelope = body(des, parts[des]["footprint"], x, y, rot)
        if envelope:
            boxes.append(envelope)
        bodies[des] = (min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), max(b[3] for b in boxes), side)
    return pads, bodies


def meets(a, b):
    return a == b or "Both" in (a, b)


THRU = {"C2", "RV1", "F1", "J1", "J2", "J3", "J4", "J5"}


def check(pads, bodies):
    bad, worst = [], {}
    for des, b in bodies.items():
        if min(b[0], b[1], BOARD[0] - b[2], BOARD[1] - b[3]) < EDGE - 1e-6:
            bad.append("%s leaves the board margin" % des)
    strings = {f"R{n}" for n in (29, 30, 31, 34, 35, 36, 38, 39, 40, 41, 42, 43)}
    hv = {p["des"] for p in pads if group(p["net"]) != "G"}
    for (da, a), (db, b) in itertools.combinations(bodies.items(), 2):
        projected = (da in strings and db not in hv) or (db in strings and da not in hv)
        if projected and a[4] != b[4] and gap(a, b) == 0:
            bad.append(f"{da} and {db} overlap across faces")
        if (a[4] == b[4] or da in THRU or db in THRU) and gap(a, b) < BODY_GAP - 1e-6:
            bad.append("%s and %s overlap on %s" % (da, db, a[4]))
    for a, b in itertools.combinations(pads, 2):
        if a["net"] and a["net"] == b["net"]:
            continue
        need = required(a["net"], b["net"]) or LOW
        if need <= LOW and not meets(a["side"], b["side"]):
            continue
        d = pad_gap(a, b)
        key = tuple(sorted((group(a["net"]), group(b["net"]))))
        inside = a["des"] if a["des"] == b["des"] else ""
        slot = worst.setdefault((key, inside), (d, a, b, need))
        if d - need < slot[0] - slot[3]:
            worst[(key, inside)] = (d, a, b, need)
        if d < need - 1e-6:
            bad.append("%s.%s %s to %s.%s %s: %.2f mm, needs %.2f" % (a["des"], a["n"], a["net"], b["des"], b["n"], b["net"], d, need))
    return bad, worst


def report(worst):
    with (HERE / "clearance.csv").open("w", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["Groups", "Scope", "Tightest pair", "Gap mm", "Required mm"])
        for (key, inside), (d, a, b, need) in sorted(worst.items()):
            pair = "%s.%s %s / %s.%s %s" % (a["des"], a["n"], a["net"], b["des"], b["n"], b["net"])
            w.writerow(["-".join(key), "inside %s" % inside if inside else "between parts", pair, "%.2f" % d, "%.2f" % need])


def draw(pads, bodies):
    s, pad = 16, 1.5
    w = (BOARD[0] + 2 * pad) * s
    out = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %d %d" font-family="Arial">' % (2 * w, (BOARD[1] + 2 * pad + 2) * s),
           '<rect width="100%" height="100%" fill="#f8fafc"/>']
    for k, side in enumerate(("Top", "Bottom")):
        ox = k * w + pad * s

        def px(x, y):
            return ox + x * s, (BOARD[1] + pad + 1.5 - y) * s

        x0, y0 = px(0, BOARD[1])
        out.append('<text x="%.1f" y="%.1f" font-size="18" fill="#0f172a">%s side, seen from the top</text>' % (x0, y0 - 12, side))
        out.append('<rect x="%.1f" y="%.1f" width="%.1f" height="%.1f" fill="#e2e8f0" stroke="#475569"/>' % (x0, y0, BOARD[0] * s, BOARD[1] * s))
        for des, b in bodies.items():
            if b[4] != side:
                continue
            x, y = px(b[0], b[3])
            out.append('<rect x="%.1f" y="%.1f" width="%.1f" height="%.1f" fill="#ffffff" stroke="#94a3b8" stroke-width="0.6"/>' % (x, y, (b[2] - b[0]) * s, (b[3] - b[1]) * s))
        for p in pads:
            if p["side"] not in (side, "Both"):
                continue
            b = p["box"]
            x, y = px(b[0], b[3])
            out.append('<rect x="%.1f" y="%.1f" width="%.1f" height="%.1f" rx="%.1f" fill="%s" opacity="%s"/>' % (x, y, (b[2] - b[0]) * s, (b[3] - b[1]) * s, p["radius"] * s, COLOR[group(p["net"])], "0.9" if p["side"] != "Both" or side == "Top" else "0.55"))
        for des, b in bodies.items():
            if b[4] != side:
                continue
            x, y = px((b[0] + b[2]) / 2, (b[1] + b[3]) / 2)
            out.append('<text x="%.1f" y="%.1f" font-size="%d" text-anchor="middle" fill="#0f172a">%s</text>' % (x, y + 3, 8 if b[2] - b[0] > 1.6 or b[3] - b[1] > 2.4 else 6, des))
    for i, (g, c) in enumerate(COLOR.items()):
        out.append('<rect x="%d" y="%d" width="14" height="14" fill="%s"/><text x="%d" y="%d" font-size="14">%s</text>' % (30 + i * 120, (BOARD[1] + 2 * pad + 1) * s, c, 50 + i * 120, (BOARD[1] + 2 * pad + 1) * s + 12, g))
    out.append("</svg>")
    (HERE / "placement.svg").write_text("\n".join(out))


def main():
    parts, placed = load()
    missing = sorted(set(parts) - set(placed))
    pads, bodies = layout(parts, placed)
    bad, worst = check(pads, bodies)
    bad += ["%s has no position" % d for d in missing]
    report(worst)
    draw(pads, bodies)
    for line in bad:
        print("FAIL", line)
    print("%d parts, %d pads, %d problems" % (len(placed), len(pads), len(bad)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())

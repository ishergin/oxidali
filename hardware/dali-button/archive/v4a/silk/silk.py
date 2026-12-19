import json
import math
import sys
from pathlib import Path

from shapely.geometry import LineString, Point, box
from shapely.ops import unary_union
from shapely import affinity
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).with_name("lib")))
import load

MM = 0.0254
SRC, DST = sys.argv[1], sys.argv[2]
load.SRC = SRC
import geom

W, H = 36.0, 31.5
LINE_W = 0.15
FONT_REF = 1.0
FONT_PIN = 1.0
FONT_BIG = 1.5
STROKE = 0.15
ADV = 0.60
CAP = 0.54
PAD_CLEAR = 0.16
TEXT_GAP = 0.12
EDGE = 0.40

BODY = {
    "DB4_0603": (1.6, 0.8), "DB4_0805": (2.0, 1.25), "DB4_1206": (3.2, 1.6),
    "DB4_AX10": (7.0, 2.6), "DB4_L3030": (3.0, 3.0), "DB4_LQFP48": (7.0, 7.0),
    "DB4_MBS": (3.9, 4.7), "DB4_SMA": (4.3, 2.6), "DB4_SO8": (3.9, 4.9),
    "DB4_SOD123F": (2.7, 1.6), "DB4_SOT23": (1.8, 2.9), "DB4_SOT23-5": (1.6, 2.9),
    "DB4_SOT23-6": (1.6, 2.9), "DB4_TSOT26": (1.6, 2.9), "DB4_TS8": (1.6, 2.9),
}
CHIPS = {"DB4_0603", "DB4_0805", "DB4_1206"}
CHIP_CLEAR = 0.08
OUTLINED = {"DB4_0603", "DB4_0805", "DB4_1206", "DB4_AX10", "DB4_L3030", "DB4_LQFP48", "DB4_MBS", "DB4_SMA", "DB4_SO8", "DB4_SOD123F",
            "DB4_SOT23", "DB4_SOT23-5", "DB4_SOT23-6", "DB4_TSOT26", "DB4_TS8", "DB4_RAD63"}
PIN1 = {"DB4_LQFP48", "DB4_SO8", "DB4_SOT23", "DB4_SOT23-5", "DB4_SOT23-6", "DB4_TSOT26", "DB4_TS8"}

C = geom.COMPS
PADS = geom.PADS

LEGEND_NETS = {
    "J1": {1: "DA_A", 2: "DA_B"},
    "J2": {1: "GND", 2: "SWCLK", 3: "SWDIO", 4: "NRST", 5: "3V3"},
    "J3": {1: "KEY4", 2: "KEY3", 3: "KEY2", 4: "KEY1", 5: "GND"},
    "J4": {1: "LED1", 2: "LED2", 3: "LED3", 4: "LED4", 5: "GND"},
    "J5": {1: "AC0", 2: "AC1"},
    "BR1": {1: "DA_B", 2: "DA_F", 3: "RECT", 4: "GND"},
    "C2": {1: "STORE", 2: "GND"},
    "D2": {1: "STORE", 2: "CHARGE"},
    "TP1": {1: "RECT"}, "TP2": {1: "STORE"}, "TP3": {1: "VDRV"}, "TP4": {1: "RX"},
    "TP5": {1: "TX"}, "TP6": {1: "GND"}, "TP7": {1: "3V3"}, "TP8": {1: "RUN"},
}
wrong = [f"{ref}.{num} is {p.net}, legend says {net}" for ref, pins in LEGEND_NETS.items() for num, net in pins.items()
         for p in C[ref]["pads"] if p.num == str(num) and p.net != net]
found = sum(1 for ref, pins in LEGEND_NETS.items() for num in pins for p in C[ref]["pads"] if p.num == str(num))
if wrong or found != sum(len(v) for v in LEGEND_NETS.values()):
    sys.exit("legend does not match the netlist: " + "; ".join(wrong or ["a labelled pad is missing"]))


def body_of(c):
    if c["fp"] == "DB4_RAD63":
        return Point(c["x"], c["y"]).buffer(3.15, quad_segs=24)
    if c["fp"] not in BODY:
        return None
    w, h = BODY[c["fp"]]
    if c["ang"] % 180:
        w, h = h, w
    return box(c["x"] - w / 2, c["y"] - h / 2, c["x"] + w / 2, c["y"] + h / 2)


for c in C.values():
    c["body"] = body_of(c)
    c["padenv"] = unary_union([p.g for p in c["pads"]])
    c["zone"] = c["padenv"] if c["body"] is None else unary_union([c["padenv"], c["body"]])

MASK_EXPANSION = 0.075
TOP_OPEN = unary_union([p.g.buffer(MASK_EXPANSION, join_style=2) for p in PADS if p.layer in (1, 12)])
BOT_OPEN = unary_union([p.g.buffer(MASK_EXPANSION, join_style=2) for p in PADS if p.layer in (2, 12)])
HOLES = unary_union([Point(p.x, p.y).buffer(p.hole / 2) for p in PADS if p.hole])
VIA_HOLES = unary_union([Point(v.x, v.y).buffer(v.hole / 2 + 0.03) for v in geom.VIAS])
BODIES = unary_union([c["body"] for c in C.values() if c["body"] is not None])
INSIDE = box(EDGE, EDGE, W - EDGE, H - EDGE)
LINE_EDGE = 0.40
LINE_AREA = box(LINE_EDGE, LINE_EDGE, W - LINE_EDGE, H - LINE_EDGE)


class Layer:
    def __init__(self, lid, openings, bodies, avoid_vias):
        self.lid = lid
        self.pads = unary_union([openings.buffer(PAD_CLEAR), HOLES.buffer(0.12)])
        self.tight = unary_union([openings.buffer(CHIP_CLEAR), HOLES.buffer(0.12)])
        self.hard = unary_union([self.pads, VIA_HOLES]) if avoid_vias else self.pads
        self.bodies = bodies
        self.items = []
        self.lines = []
        self.texts = []

    def free(self, g, under_body=False, over_vias=False):
        if not INSIDE.contains(g):
            return False
        if (self.pads if over_vias else self.hard).intersects(g):
            return False
        if not under_body and self.bodies is not None and self.bodies.intersects(g):
            return False
        return not any(g.intersects(o) for o in self.items)

    def add_line(self, a, b, w=LINE_W):
        self.lines.append((a, b, w))
        self.items.append(LineString([a, b]).buffer(w / 2 + TEXT_GAP / 2, quad_segs=4))

    def add_text(self, text, x, y, font, ang=0, ref=None):
        self.texts.append(dict(text=text, x=x, y=y, font=font, ang=ang, ref=ref))
        self.items.append(tbox(text, x, y, font, ang).buffer(TEXT_GAP / 2))


TOP = Layer(3, TOP_OPEN, BODIES, True)
BOT = Layer(4, BOT_OPEN, None, True)


def tsize(text, font):
    return ADV * font * len(text) + STROKE, CAP * font + STROKE


def tbox(text, x, y, font, ang=0):
    w, h = tsize(text, font)
    if ang % 180:
        w, h = h, w
    return box(x - w / 2, y - h / 2, x + w / 2, y + h / 2)


def spiral(cx, cy, rmax, step=0.1):
    n = int(rmax / step)
    pts = [(i * step, j * step) for i in range(-n, n + 1) for j in range(-n, n + 1)]
    pts = [p for p in pts if math.hypot(*p) <= rmax]
    pts.sort(key=lambda p: math.hypot(*p))
    return [(cx + dx, cy + dy) for dx, dy in pts]


def put_text(layer, text, anchors, font, rmax=0.0, angs=(0,), under_body=False, ref=None, own=None):
    best = None
    for rank, (ax, ay) in enumerate(anchors):
        for ang in angs:
            for x, y in spiral(ax, ay, rmax) if rmax else [(ax, ay)]:
                g = tbox(text, x, y, font, ang)
                if not layer.free(g.buffer(TEXT_GAP / 2), under_body):
                    continue
                if own is not None and not belongs(g, own):
                    continue
                cost = math.hypot(x - ax, y - ay) + 0.35 * rank + (0.25 if ang else 0)
                if best is None or cost < best[0]:
                    best = (cost, x, y, ang)
                break
    if best is None:
        return False
    layer.add_text(text, best[1], best[2], font, best[3], ref)
    return True


ZONES = [(r, c["zone"]) for r, c in C.items()]


def belongs(g, ref):
    d0 = g.distance(C[ref]["zone"])
    for r, z in ZONES:
        if r != ref and g.distance(z) < d0 - 0.02:
            return False
    return True


def around(zone, text, font, gap=0.22):
    x0, y0, x1, y1 = zone.bounds
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    w, h = tsize(text, font)
    return {
        0: [(cx, y1 + gap + h / 2), (cx, y0 - gap - h / 2), (x1 + gap + w / 2, cy), (x0 - gap - w / 2, cy)],
        90: [(x1 + gap + h / 2, cy), (x0 - gap - h / 2, cy), (cx, y1 + gap + w / 2), (cx, y0 - gap - w / 2)],
    }


def segments_clear(layer, a, b, w=LINE_W, min_len=0.8, tight=False):
    ko = (layer.tight if tight else layer.pads).buffer(w / 2)
    rest = LineString([a, b]).difference(ko)
    out = []
    for g in getattr(rest, "geoms", [rest]):
        if g.geom_type == "LineString" and g.length >= min_len:
            p = list(g.coords)
            out.append((p[0], p[-1]))
    return out


def outline(layer, c):
    if c["fp"] == "DB4_RAD63":
        r, n = 3.30, 40
        pts = [(c["x"] + r * math.cos(2 * math.pi * i / n), c["y"] + r * math.sin(2 * math.pi * i / n)) for i in range(n + 1)]
        for a, b in zip(pts, pts[1:]):
            for s in segments_clear(layer, a, b, min_len=0.2):
                if LINE_AREA.covers(LineString(s)):
                    layer.add_line(*s)
        return
    x0, y0, x1, y1 = c["body"].buffer(0.14, join_style=2).bounds
    if c["fp"] not in CHIPS:
        x0, x1 = max(x0, LINE_EDGE), min(x1, W - LINE_EDGE)
        y0, y1 = max(y0, LINE_EDGE), min(y1, H - LINE_EDGE)
    sides = [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))]
    if len(c["pads"]) == 2:
        horiz = abs(c["pads"][0].x - c["pads"][1].x) > abs(c["pads"][0].y - c["pads"][1].y)
        sides = [s for s in sides if (s[0][1] == s[1][1]) == horiz]
    chip = c["fp"] in CHIPS
    for a, b in sides:
        for s in segments_clear(layer, a, b, min_len=0.24 if chip else 0.35 if c["fp"] == "DB4_LQFP48" else 0.8,
                                tight=chip):
            if LINE_AREA.covers(LineString(s)):
                layer.add_line(*s)


def pin1_dot(layer, c, r=0.2):
    p1 = next(p for p in c["pads"] if p.num == "1")
    away = (p1.x - c["x"], p1.y - c["y"])
    norm = math.hypot(*away) or 1
    best = None
    for x, y in spiral(p1.x, p1.y, 1.7, 0.05):
        d = Point(x, y).buffer(r + 0.1)
        if not layer.free(d):
            continue
        others = min((d.distance(pp.g) for pp in PADS if pp is not p1), default=9)
        own = d.distance(p1.g)
        if others < own + 0.1:
            continue
        outward = ((x - p1.x) * away[0] + (y - p1.y) * away[1]) / norm
        cost = own - 0.3 * outward
        if best is None or cost < best[0]:
            best = (cost, x, y)
    if best is None:
        for x, y in spiral(p1.x, p1.y, 1.2, 0.05):
            d = Point(x, y).buffer(r + 0.06)
            if (c["body"].contains(d) and not layer.pads.intersects(d) and not any(d.intersects(o) for o in layer.items)
                    and all(d.distance(pp.g) > d.distance(p1.g) + 0.1 for pp in c["pads"] if pp is not p1)):
                best = (0, x, y)
                break
    if best is None:
        return False
    layer.add_line((best[1] - 0.02, best[2]), (best[1] + 0.02, best[2]), 2 * r)
    return True


report = {"no_ref": [], "no_pin1": [], "no_label": [], "over_via": []}

for ref, c in C.items():
    if c["fp"] in OUTLINED:
        outline(TOP, c)

d2 = C["D2"]
k = next(p for p in d2["pads"] if p.num == "1")
sx = 1 if k.x > d2["x"] else -1
TOP.add_line((d2["x"] + sx * 0.5, d2["y"] - 0.55), (d2["x"] + sx * 0.5, d2["y"] + 0.55))
kx = k.x + sx * (k.w / 2 + MASK_EXPANSION + PAD_CLEAR + LINE_W / 2)
for seg in segments_clear(TOP, (kx, d2["y"] - 0.8), (kx, d2["y"] + 0.8), min_len=1.0):
    TOP.add_line(*seg)

for ref, c in C.items():
    if c["fp"] in PIN1 and not pin1_dot(TOP, c):
        report["no_pin1"].append(ref)


def near_pad(layer, text, pad, font, rmax, under_body=False, ang=0):
    for x, y in spiral(pad.x, pad.y, rmax, 0.05):
        g = tbox(text, x, y, font, ang)
        if not layer.free(g.buffer(TEXT_GAP / 2), under_body):
            continue
        d0 = g.distance(pad.g)
        if any(g.distance(o.g) < d0 + 0.25 for o in PADS if o is not pad and abs(o.x - x) < 4 and abs(o.y - y) < 4):
            continue
        layer.add_text(text, x, y, font, ang)
        return True
    return False


def mark(layer, text, pad, font=FONT_PIN, rmax=2.2, ref=None):
    ok = near_pad(layer, text, pad, font, rmax) or near_pad(layer, text, pad, font, rmax, under_body=True)
    if not ok:
        report["no_label"].append(f"{ref or ''}{text}@{pad.name}")
    return ok


def pad(ref, num):
    return next(p for p in C[ref]["pads"] if p.num == str(num))


br = C["BR1"]
for num, text in ((1, "~"), (2, "~"), (3, "+"), (4, "-")):
    p = pad("BR1", num)
    inward = 1 if p.x < br["x"] else -1
    x = p.x + inward * (p.w / 2 + PAD_CLEAR + 0.12 + tsize(text, 1.3)[0] / 2)
    TOP.add_text(text, x, p.y, 1.3)
mark(TOP, "+", pad("C2", 1), 1.3, ref="C2")

PIN_TEXT_TOP = {
    "J2": {1: ["GND", "G"], 2: ["CLK", "C"], 3: ["DIO", "D"], 4: ["RST", "R"], 5: ["3V3", "V"]},
    "J4": {1: ["1"], 2: ["2"], 3: ["3"], 4: ["4"], 5: ["G"]},
}
for ref, pins in PIN_TEXT_TOP.items():
    for num, options in pins.items():
        p = pad(ref, num)
        for text in options:
            w, h = tsize(text, FONT_PIN)
            r = max(p.w, p.h) / 2
            near = [(p.x, p.y - r - 0.3 - h / 2), (p.x, p.y + r + 0.3 + h / 2),
                    (p.x - r - 0.3 - w / 2, p.y), (p.x + r + 0.3 + w / 2, p.y)]
            if put_text(TOP, text, near, FONT_PIN, rmax=0.5) or near_pad(TOP, text, p, FONT_PIN, 1.6):
                break
        else:
            report["no_label"].append(f"{ref}.{num}")

GROUP_TOP = [("J1", ["DALI"], (90, 0)), ("J2", ["SWD"], (0,)), ("J3", ["KEYS"], (90, 0)),
             ("J4", ["LED+", "LED"], (0,)), ("J5", ["NFC"], (90, 0))]
for ref, texts, angs in GROUP_TOP:
    z = C[ref]["zone"]
    for text in texts:
        cand = around(z, text, FONT_PIN)
        anchors = [(z.centroid.x, z.centroid.y)] + [p for a in angs for p in cand[a]]
        if put_text(TOP, text, anchors, FONT_PIN, rmax=2.5, angs=angs):
            break
    else:
        report["no_label"].append(ref + ":" + texts[0])

TP_NET = {"TP1": "RECT", "TP2": "STORE", "TP3": "VDRV", "TP4": "RX", "TP5": "TX", "TP6": "GND", "TP7": "3V3", "TP8": "RUN"}
for ref, net in TP_NET.items():
    z = C[ref]["zone"]
    cand = around(z, net, FONT_REF, gap=0.25)
    p = C[ref]["pads"][0]
    if not (put_text(TOP, net, cand[0] + cand[90], FONT_REF, rmax=0.6, angs=(0, 90), own=ref)
            or near_pad(TOP, net, p, FONT_REF, 2.0) or near_pad(TOP, net, p, FONT_REF, 2.0, ang=90)
            or near_pad(TOP, ref, p, FONT_REF, 1.2)):
        report["no_label"].append(ref + ":" + net)

HAND = ["U8", "U9", "U1", "U2", "U3", "U4", "U5", "U6", "U7", "BR1", "Q1", "D1", "D2", "F1", "L1", "C2", "C1",
        "R1", "R2", "R5", "R13", "C4", "C5", "C6", "C7", "C8", "C9", "R21", "R22", "R23", "R24", "C30"]
SKIP = {r for r in C if r.startswith(("J", "TP"))}
order = [r for r in HAND if r in C] + sorted((r for r in C if r not in HAND and r not in SKIP),
                                              key=lambda r: (r[0], int("".join(ch for ch in r if ch.isdigit()))))
for ref in order:
    c = C[ref]
    cand = around(c["zone"], ref, FONT_REF)
    ok = False
    for rmax in (0.0, 0.4, 0.9) + ((1.5,) if ref in HAND else ()):
        if put_text(TOP, ref, cand[0] + cand[90], FONT_REF, rmax=rmax, angs=(0, 90), ref=ref, own=ref):
            ok = True
            break
    if not ok and len(c["pads"]) > 2 or (not ok and c["fp"] in ("DB4_RAD63", "DB4_AX10", "DB4_SMA", "DB4_L3030")):
        for x, y in spiral(c["x"], c["y"], 1.5):
            hit = False
            for ang in (0, 90):
                g = tbox(ref, x, y, FONT_REF, ang)
                if (c["body"].contains(g) and not TOP.pads.intersects(g)
                        and not any(g.intersects(o) for o in TOP.items)):
                    TOP.add_text(ref, x, y, FONT_REF, ang, ref)
                    hit = True
                    break
            if hit:
                ok = True
                break
    if not ok:
        report["no_ref"].append(ref)

GROUPS = {"R21-24": ["R21", "R22", "R23", "R24"], "R17-20": ["R17", "R18", "R19", "R20"],
          "C26-29": ["C26", "C27", "C28", "C29"]}
for text, members in GROUPS.items():
    if all(m not in report["no_ref"] for m in members):
        continue
    for i in reversed(range(len(TOP.texts))):
        if TOP.texts[i]["ref"] in members:
            g = tbox(TOP.texts[i]["text"], TOP.texts[i]["x"], TOP.texts[i]["y"], TOP.texts[i]["font"], TOP.texts[i]["ang"])
            TOP.items = [o for o in TOP.items if not o.equals(g.buffer(TEXT_GAP / 2))]
            del TOP.texts[i]
    report["no_ref"] = [r for r in report["no_ref"] if r not in members]
    z = unary_union([C[m]["zone"] for m in members])
    cand = around(z, text, FONT_REF)
    if not put_text(TOP, text, cand[0] + cand[90], FONT_REF, rmax=2.0, angs=(0, 90)):
        report["no_ref"] += members

for text, font in (("DB4A", FONT_BIG),):
    spots = [(x / 2, y / 2) for x in range(2, 71) for y in range(2, 62)]
    spots = [s for s in spots if TOP.free(tbox(text, s[0], s[1], font).buffer(0.25))]
    if spots:
        s = max(spots, key=lambda s: min(tbox(text, s[0], s[1], font).distance(o) for o in TOP.items))
        TOP.add_text(text, s[0], s[1], font)
    else:
        report["no_label"].append(text)


def bot(text, x, y, font=FONT_PIN, ang=0, must=True):
    g = tbox(text, x, y, font, ang).buffer(TEXT_GAP / 2)
    if BOT.free(g):
        BOT.add_text(text, x, y, font, ang)
        return True
    if BOT.free(g, over_vias=True):
        BOT.add_text(text, x, y, font, ang)
        report["over_via"].append(text)
        return True
    if put_text(BOT, text, [(x, y)], font, rmax=1.5, angs=(ang,)):
        return True
    if must:
        report["no_label"].append("bottom:" + text)
    return False


for num, text in {1: "GND", 2: "CLK", 3: "DIO", 4: "RST", 5: "3V3"}.items():
    p = pad("J2", num)
    bot(text, p.x, p.y + 1.55)
bot("SWD", pad("J2", 3).x, pad("J2", 3).y + 2.75, 1.2)
for num, text in {1: "KEY4", 2: "KEY3", 3: "KEY2", 4: "KEY1", 5: "GND"}.items():
    p = pad("J3", num)
    bot(text, p.x - 1.25 - tsize(text, FONT_PIN)[0] / 2, p.y)
for num, text in {1: "L1", 2: "L2", 3: "L3", 4: "L4", 5: "GND"}.items():
    p = pad("J4", num)
    bot(text, p.x, p.y + 1.5)
bot("LED ANODES", 5.8, 3.8, 0.9)
bot("NFC", pad("J5", 1).x + 2.1, pad("J5", 1).y)
bot("COIL", pad("J5", 2).x + 2.4, pad("J5", 2).y)
bot("DALI", 1.61, 26.65, 1.3, 90)
bot("ANY POLARITY", 3.4, 24.6, 0.9, 90)
bot("F1 FUSE 3R3", 9.1, 29.74)
bot("+", pad("C2", 1).x, pad("C2", 1).y - 1.55, 1.4)
bot("-", pad("C2", 2).x, pad("C2", 2).y - 1.55, 1.4)
bot("C2 100u 35V", 32.0, 29.6, 0.9)

TITLE_X = 15.5
bot("DALI KEY INPUT", TITLE_X, 22.6, 1.6)
bot("DB4A  4 KEYS  4 LEDS  NFC", TITLE_X, 20.9, 1.0)
bot("NOT ISOLATED", TITLE_X, 19.0, 1.6)
bot("ALL PADS AT DALI BUS POTENTIAL", TITLE_X, 17.6, 0.9)
bot("3V3: FIT U3 (LDO) OR U4 (BUCK)", TITLE_X, 16.0, 0.9)


def frame(layer, x0, y0, x1, y1):
    for a, b in (((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))):
        layer.lines.append((a, b, LINE_W))
    layer.items.append(box(x0, y0, x1, y1).exterior.buffer(LINE_W / 2 + TEXT_GAP / 2))


y_opt = 14.3
x = 22.4
for text in ("LDO", "BUCK", "LED", "NFC"):
    frame(BOT, x - 0.9, y_opt - 0.45, x, y_opt + 0.45)
    w = tsize(text, 0.9)[0]
    bot(text, x - 1.25 - w / 2, y_opt, 0.9)
    x -= 1.25 + w + 1.1
frame(BOT, 6.5, 9.6, 22.4, 12.8)
bot("SN", 21.3, 11.2, 1.0)
bot("REV A  2026-12", TITLE_X, 8.4, 0.9)
bot("TP1 RECT  TP2 STORE  TP3 VDRV  TP4 RX", TITLE_X, 6.9, 0.8)
bot("TP5 TX  TP6 GND  TP7 3V3  TP8 RUN", TITLE_X, 5.8, 0.8)
bot("JLCJLCJLCJLC", TITLE_X, 4.3, 0.8, must=False)


def mil(v):
    return round(v / MM, 5)


lines = Path(SRC).read_text().split("\n")
start = max(i for i, l in enumerate(lines) if l.startswith('{"type":"DOCHEAD"'))
head, tail = lines[:start], lines[start:]
des_xy = {t["ref"]: t for t in TOP.texts if t["ref"]}
comp_ref = {}
for l in tail:
    if '"key":"Designator"' in l:
        b = json.loads(l.split("||", 1)[1].rstrip("|"))
        comp_ref[b["parentId"]] = b["value"]
out, maxticket = [], 0
for l in tail:
    if not l:
        continue
    a, b = l.split("||", 1)
    h = json.loads(a)
    maxticket = max(maxticket, h.get("ticket", 0))
    body = json.loads(b.rstrip("|")) if b.rstrip("|") else None
    if body and h["type"] in ("LINE", "POLY") and body["layerId"] in (3, 4):
        continue
    if body and h["type"] == "STRING" and body["layerId"] in (3, 4):
        continue
    if body and h["type"] == "ATTR" and body.get("key") == "Designator":
        t = des_xy.get(body["value"])
        body.update(layerId=3, fontFamily="default", bold=False, italic=False, origin="CENTER_MIDDLE",
                    reverse=False, expansion=0, mirror=False, keyVisible=False)
        if t:
            body.update(x=mil(t["x"]), y=mil(t["y"]), valueVisible=True, fontSize=mil(t["font"]),
                        strokeWidth=mil(STROKE), angle=t["ang"])
        else:
            body.update(valueVisible=False)
        l = a + "||" + json.dumps(body, separators=(",", ":"), ensure_ascii=False) + "|"
    out.append(l)

n = maxticket


def rec(kind, body):
    global n
    n += 1
    body["zIndex"] = n
    out.append(json.dumps({"type": kind, "ticket": n, "id": f"e{n}"}, separators=(",", ":")) + "||"
               + json.dumps(body, separators=(",", ":"), ensure_ascii=False) + "|")


for layer in (TOP, BOT):
    for a, b, w in layer.lines:
        rec("POLY", {"partitionId": "", "groupId": 0, "netName": "", "layerId": layer.lid, "width": mil(w),
                     "path": [mil(a[0]), mil(a[1]), "L", mil(b[0]), mil(b[1])], "locked": False,
                     "polyType": "NORMAL"})
    for t in layer.texts:
        if t["ref"]:
            continue
        rec("STRING", {"partitionId": "", "groupId": 0, "layerId": layer.lid, "x": mil(t["x"]), "y": mil(t["y"]),
                       "text": t["text"], "fontFamily": "default", "fontSize": mil(t["font"]),
                       "strokeWidth": mil(STROKE), "bold": False, "italic": False, "origin": "CENTER_MIDDLE",
                       "angle": t["ang"], "reverse": False, "expansion": 0, "mirror": layer.lid == 4,
                       "locked": False})

out = [l if l.endswith("|") else l + "|" for l in out]
out[-1] = out[-1][:-1]
Path(DST).write_text("\n".join(head + out))
plan = {"top": {"lines": TOP.lines, "texts": TOP.texts}, "bottom": {"lines": BOT.lines, "texts": BOT.texts}}
Path(DST).with_suffix(".silk.json").write_text(json.dumps(plan))
print(f"top: {len(TOP.lines)} lines, {len(TOP.texts)} texts ({len(des_xy)} designators of {len(C)})")
print(f"bottom: {len(BOT.lines)} lines, {len(BOT.texts)} texts")
for key, val in report.items():
    print(key, len(val), " ".join(val))
required = report["no_pin1"] + [x for x in report["no_label"] if x.startswith(("bottom:", "BR1", "C2"))]
if required:
    sys.exit("required marks not placed: " + " ".join(required))


from layout import parts, root
from shapely import Point, LineString, box, STRtree
import math

pads = []


def pad(n, l, g):
    pads.append((n, l, g))


for k, p in parts.items():
    for n, x, y, w, h, d in p["pads"]:
        pad(
            n,
            2 if d else 0,
            Point(x * 10, y * 10).buffer(w * 5)
            if d
            else box(x * 10 - w * 5, y * 10 - h * 5, x * 10 + w * 5, y * 10 + h * 5),
        )
tracks = []
for row in (root / "routes").read_text().splitlines():
    t, n, *a = row.split()
    if t == "V":
        pad(n, 2, Point(*map(float, a)).buffer(3))
        tracks.append((n, 2, 0, [tuple(map(float, a))]))
    else:
        l, w, x, y, u, v = map(float, a)
        if tracks and tracks[-1][:3] == (n, l, w) and tracks[-1][3][-1] == (x, y):
            tracks[-1][3].append((u, v))
        else:
            tracks.append((n, l, w, [(x, y), (u, v)]))


def direct(a, b):
    x, y = a
    u, v = b
    dx, dy = u - x, v - y
    d = min(abs(dx), abs(dy))
    if d == 0 or abs(dx) == abs(dy):
        yield [a, b]
        return
    m = math.copysign(d, dx)
    k = math.copysign(d, dy)
    yield [a, (x + m, y + k), b]
    yield [a, (u - m, v - k), b]


def obtuse(path):
    return all(
        (u - x) * (s - u) + (v - y) * (t - v) >= 0
        for (x, y), (u, v), (s, t) in zip(path, path[1:], path[2:])
    )


for r in range(2):
    for idx, (n, l, w, path) in enumerate(tracks):
        if l == 2 or n in {"DA_A", "DA_B", "DA_F", "SW"}:
            continue
        objs = pads + [
            (q, z, LineString(p).buffer(v / 2))
            for j, (q, z, v, p) in enumerate(tracks)
            if z != 2 and j != idx and len(p) > 1
        ]
        obst = [g for q, z, g in objs if z != 1 - l and q != n]
        own = [g for q, z, g in objs if z != 1 - l and q == n]
        tree = STRtree(obst)
        own_tree = STRtree(own)

        def clear(a, p):
            shape = LineString(p)
            if len(tree.query(shape, predicate="dwithin", distance=1.79999 + w / 2)):
                return False
            geo = LineString(a)
            return all(
                shape.distance(own[k]) < w / 2 - 0.2
                and (
                    not geo.intersects(own[k].buffer(-1.6))
                    or shape.intersects(own[k].buffer(-1.6))
                )
                for k in own_tree.query(geo, predicate="dwithin", distance=w / 2)
            )

        for i in range(len(path) - 2):
            for j in range(len(path) - 1, i + 1, -1):
                sl = path[i : j + 1]
                if len(sl) <= 2:
                    continue
                opts = sorted(
                    direct(sl[0], sl[-1]),
                    key=lambda p: -min(math.dist(a, b) for a, b in zip(p, p[1:])),
                )
                for opt in opts:
                    if len(opt) >= len(sl) or not obtuse(
                        path[max(i - 1, 0) : i] + opt + path[j + 1 : j + 2]
                    ):
                        continue
                    if not clear(sl, opt):
                        continue
                    path[i : j + 1] = opt
                    break
                else:
                    continue
                break
        for rot in (False, True):
            if rot:
                path.reverse()
            while len(path) > 1 and any(
                q == n
                and z != 1 - l
                and g.covers(LineString(path[:2]))
                and g.buffer(-1.6).covers(Point(path[1]))
                for q, z, g in pads
            ):
                path.pop(0)
            if rot:
                path.reverse()
with (root / "routes").open("w") as f:
    for n, l, w, p in tracks:
        if l == 2:
            print("V", n, *[f"{v:g}" for v in p[0]], file=f)
        else:
            for a, b in zip(p, p[1:]):
                print("T", n, int(l), f"{w:g}", *[f"{v:g}" for v in a + b], file=f)

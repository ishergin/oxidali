from layout import parts, root
from shapely import Point, LineString, box, STRtree

shapes = []
layers = []
nets = []
typ = []


def append(net, g, l, t):
    shapes.append(g)
    layers.append(l)
    nets.append(net)
    typ.append(t)


for k, p in parts.items():
    for n, x, y, w, h, d in p["pads"]:
        append(n, box(x - w / 2, y - h / 2, x + w / 2, y + h / 2), 2 if d else 0, "P")

routes = (root / "raw").read_text()
st = []
for line in routes.splitlines():
    t, n, *args = line.split()
    if t == "T":
        l, w, x, y, u, v = [float(a) / 10 for a in args]
        append(n, LineString([(x, y), (u, v)]).buffer(w / 2), int(l * 10), "T")
    else:
        x, y = [float(a) / 10 for a in args]
        append(n, Point(x, y).buffer(0.3), 2, "V")
        if n == "GND":
            st.append(Point(x, y))
tree = STRtree(shapes)
for k in [
    "C19",
    "C20",
    "C21",
    "C22",
    "C23",
    "C6",
    "C8",
    "U4",
    "C5",
    "C12",
    "C15",
    "C31",
    "C11",
    "Q1",
    "C2",
    "U2",
    "U9",
    "C24",
    "C32",
    "U7",
]:
    n, x, y, *_ = next(p for p in parts[k]["pads"] if p[0] == "GND")
    center = Point(x, y)
    if min(p.distance(center) for p in st) < 1.22:
        continue
    grid = sorted(
        (i * i + j * j, round(x * 10) + i, round(y * 10) + j)
        for i in range(-16, 17)
        for j in range(-16, 17)
        if i * i + j * j <= 265 and (i == 0 or j == 0 or abs(i) == abs(j))
    )
    for _, a, b in grid:
        if not (7 <= a <= 353 and 7 <= b <= 308):
            continue
        p = Point(a / 10, b / 10)
        if min(q.distance(p) for q in st) < 0.95:
            continue
        if any(
            shapes[i].distance(p)
            < (
                0.5
                if nets[i] != "GND" or typ[i] == "V"
                else 0.43
                if typ[i] == "P"
                else 0
            )
            for i in tree.query(p, predicate="dwithin", distance=0.51)
        ):
            continue
        line = LineString([center, p])
        if any(
            nets[i] != "GND" and layers[i] != 1
            for i in tree.query(line, predicate="dwithin", distance=0.30)
        ):
            continue
        print(k, a, b)
        routes += f"T GND 0 2.2 {round(x * 10, 4)} {round(y * 10, 4)} {a} {b}\nV GND {a} {b}\n"
        st.append(p)
        break
    else:
        print(k, "no")
(root / "routes").write_text(routes)

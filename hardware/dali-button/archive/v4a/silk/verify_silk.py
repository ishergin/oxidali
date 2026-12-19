import re, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import gbr
from shapely.geometry import Point, box
from shapely.ops import unary_union
G = sys.argv[1]
def holes():
    out = []
    for f in ("Drill_PTH_Through.DRL", "Drill_PTH_Through_Via.DRL"):
        tools, cur = {}, None
        for s in open(f"{G}/{f}"):
            s = s.strip()
            m = re.match(r"T(\d+)C([\d.]+)", s)
            if m: tools[int(m[1])] = float(m[2]); continue
            m = re.match(r"T(\d+)$", s)
            if m: cur = int(m[1]); continue
            m = re.match(r"X(-?[\d.]+)Y(-?[\d.]+)", s)
            if m and cur and ("Via" in f or tools[cur] > 0.31): out.append((f, Point(float(m[1]), float(m[2])).buffer(tools[cur] / 2)))
    return out
H = holes()
pth = unary_union([g for f, g in H if "Via" not in f]); via = unary_union([g for f, g in H if "Via" in f])
print("holes pth", sum("Via" not in f for f, _ in H), "via", sum("Via" in f for f, _ in H), "bounds", [round(v, 2) for v in pth.bounds])
board = box(0, 0, 36, 31.5)
bad = 0
res = {}
for side, silk, mask in (("top", "Gerber_TopSilkscreenLayer.GTO", "Gerber_TopSolderMaskLayer.GTS"),
                         ("bottom", "Gerber_BottomSilkscreenLayer.GBO", "Gerber_BottomSolderMaskLayer.GBS")):
    items = gbr.read(f"{G}/{silk}")
    s = unary_union([g for _, g, _ in items]); m = gbr.union(f"{G}/{mask}")
    widths = sorted({round(float(x), 4) for x in re.findall(r"%ADD\d+C,([\d.]+)\*%", open(f"{G}/{silk}").read())})
    d_mask, d_pth, d_via, d_edge = s.distance(m), s.distance(pth), s.distance(via), s.distance(board.exterior)
    over = s.intersection(m).area
    print(f"{side}: {len(items)} primitives, area {s.area:.2f} mm2, stroke widths {widths}")
    print(f"   to mask opening {d_mask:.3f}  overlap {over:.4f} mm2 | to PTH hole {d_pth:.3f} | to via hole {d_via:.3f} | to edge {d_edge:.3f} | inside board {board.contains(s)}")
    if over > 0 or d_mask < 0.075 or d_edge < 0.3 or d_pth < 0.1: bad += 1
    res[side] = (s, m)
import matplotlib; matplotlib.use("Agg")
import matplotlib.pyplot as plt
def poly(ax, g, **kw):
    for p in getattr(g, "geoms", [g]):
        if p.is_empty or p.geom_type != "Polygon": continue
        ax.fill(*p.exterior.xy, **kw)
        for r in p.interiors: ax.fill(*r.xy, fc="#1f6f43", ec="none")
for side, (s, m) in res.items():
    fig = plt.figure(figsize=(16.8, 14.8), dpi=100); ax = fig.add_axes([0, 0, 1, 1])
    ax.set_xlim(-0.3, 36.3); ax.set_ylim(-0.3, 31.8); ax.set_aspect("equal"); ax.axis("off")
    ax.fill([0, 36, 36, 0], [0, 0, 31.5, 31.5], fc="#1f6f43", ec="k")
    poly(ax, m, fc="#d9b44a", ec="none"); poly(ax, via if side == "top" else via, fc="#174f30", ec="none"); poly(ax, pth, fc="#222", ec="none")
    poly(ax, s, fc="white", ec="none")
    if side == "bottom": ax.invert_xaxis()
    fig.savefig(f"{sys.argv[2]}_{side}.{sys.argv[3] if len(sys.argv) > 3 else 'svg'}", dpi=100); plt.close(fig)
sys.exit(1 if bad else 0)

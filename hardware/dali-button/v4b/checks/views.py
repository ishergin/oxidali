from html import escape
import json
from shapely import shortest_line

from copper import ROOT, MM, place, read_board, read_pads

INK = "#173351"
LOCAL = "#16625d"
COPPER = "#be6233"
BLUE = "#28588f"
DANGER = "#08765d"
PALE = "#edf3f5"
GOLD = "#f6b73c"
NET = json.loads((ROOT / "checks/netlist.json").read_text())


def svg(w, h, lines):
    return '\n'.join([f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="Arial,sans-serif">',
                      '<rect width="100%" height="100%" fill="white"/>', *lines, '</svg>']) + '\n'


def text(x, y, size, label, color=INK, anchor="start", angle=0):
    return (f'<text x="{x:.2f}" y="{y:.2f}" font-size="{size}" font-weight="600" text-anchor="{anchor}" '
            f'transform="rotate({angle} {x:.2f} {y:.2f})" fill="{color}">{escape(label)}</text>')


def rect(x, y, w, h, fill, r=3):
    return f'<rect x="{x:.2f}" y="{y:.2f}" width="{w:.2f}" height="{h:.2f}" rx="{r}" fill="{fill}"/>'


def disk(x, y, r, fill):
    return f'<circle cx="{x:.2f}" cy="{y:.2f}" r="{r:.2f}" fill="{fill}"/>'


def line(a, b, w, color):
    x, y = a
    u, v = b
    return (f'<line x1="{x:.2f}" y1="{y:.2f}" x2="{u:.2f}" y2="{v:.2f}" stroke="{color}" '
            f'stroke-width="{w:.2f}" stroke-linecap="round"/>')


def clearance(pads):
    out = [text(35, 42, 24, "DB4B    /    Зазоры на верхнем слое меди"),
           text(35, 75, 16, "Масштаб одинаковый. Показаны расстояния между краями площадок. Порог проекта 2,50 мм.", LOCAL)]
    for ref, x0, caption, pairs in [('BR1', 35, "BR1    /    ABS10", [(1, 2), (4, 3)]),
                                    ('Q2', 642, "Q2    /    IPD95R1K2P7", [(1, 2), (3, 2)])]:
        shapes = {int(k.split('.')[1]): (n, p) for k, n, _, p in pads if k.startswith(ref+'.')}
        ax = min(p.bounds[0] for n, p in shapes.values())
        ay = max(p.bounds[3] for n, p in shapes.values())
        def xy(x, y):
            return (x0 + 36 + 44*(x-ax), 176 + 44*(ay-y))
        out.extend([text(x0, 126, 21, caption), rect(x0, 145, 577, 326, PALE, 12)])
        for pin, (net, p) in shapes.items():
            a, b, u, v = p.bounds
            x, y = xy((a+u)/2, (b+v)/2)
            out.append(rect(*xy(a,v), (u-a)*44, (v-b)*44, INK))
            out.append(text(x, y+4, 11, f"{pin}  {net}", "white", "middle"))
        for i, j in pairs:
            a, b = (shapes[k][1] for k in [i,j])
            length = shortest_line(a, b).length
            x, y = a.centroid.coords[0]
            if ref == 'BR1':
                p, q = xy(x,a.bounds[1]), xy(x,b.bounds[3])
                tx, ty = p[0]+13, (p[1]+q[1])/2+5
            else:
                p, q = xy(a.bounds[2],y), xy(b.bounds[0],y)
                tx, ty = p[0]+12, p[1]-11
            out.extend([line(p,q,3,DANGER), disk(*p,4,DANGER), disk(*q,4,DANGER),
                        text(tx,ty,14, f"{length:.3f} мм".replace(".",","),DANGER)])
    out.extend([text(71, 425, 15, "Мост MDD ABS10, расстояния по меди", DANGER),
                text(35, 515, 16, "Четыре зазора заданы посадочными местами. Перенос дорожек не увеличит расстояния между этими площадками."),
                text(35, 544, 15, "Требуемые пути утечки и воздушные зазоры для изделия определяются отдельно. Изображение не подтверждает стойкость к 230 В.", LOCAL)])
    return svg(1255, 577, out)


def trace_color(net):
    if net in {"DA_A","DA_F","DA_B","RECT","BRM","HVS","HVB","HVG"}:
        return "#fa8b5d"
    if net in {"3V3","VDRV","STORE","SW","FB","BST"}:
        return "#fbce6c"
    if net in {"RX","TX","GATE","DRV","GX","VIN_N","VIN_RX","VREF"}:
        return "#58e5c4"
    return "#526d8e" if net == "GND" else "#81acd7"


def routing(board, pads):
    out = [text(26, 40, 24, "DB4B    /    Сигнальная медь    •    вид сверху на все слои")]
    scale = 520 / place.BOARD[0]
    for i, (layer, title) in enumerate([(1,'Верх'),(16,'Внутренний 2'),(2,'Низ')]):
        x0 = 26 + i*550
        out.extend([text(x0, 82, 19, title), rect(x0, 100, 520, 520, "#10283f", 10)])
        def xy(x,y):
            return x0 + x * scale, 620 - y * scale
        for v in board["LINE"].values():
            if v["layerId"] == layer:
                ends = [xy(v[p+"X"]*MM,v[p+"Y"]*MM) for p in ("start","end")]
                out.append(line(*ends, v["width"]*MM*scale, trace_color(v["netName"])))
        for name, net, face, p in pads:
            if face in (layer, 12):
                a,b,u,v = p.bounds
                out.append(rect(*xy(a,v), (u-a)*scale, (v-b)*scale, trace_color(net), 1.8))
                if face == 12:
                    out.append(disk(*xy(*p.centroid.coords[0]), 5, "#10283f"))
        for v in board["VIA"].values():
            pt = xy(v["centerX"]*MM, v["centerY"]*MM)
            out.extend([disk(*pt,v["viaDiameter"]*MM*scale/2,trace_color(v["netName"])),disk(*pt,1.85,"#10283f")])
    for i, (net, name) in enumerate([("RECT","Вход и защита"),("3V3","Питание"),("RX","RX и TX"),("GND","GND"),("K1","Прочие цепи")]):
        out.extend([rect(26+240*i, 654, 20, 10, trace_color(net)), text(56+240*i,666,16,name)])
    out.append(text(26,705,16,"Показаны дорожки, площадки и переходы. Внутренний слой 1 с полигоном GND опущен. Цвета обозначают функции цепей."))
    return svg(1672,738,out)


if __name__ == "__main__":
    docs, board = read_board()
    pads = list(read_pads(docs, board))
    for name, view in [("gaps",clearance(pads)),("tracks",routing(board,pads))]:
        (ROOT / "previews" / (name+".svg")).write_text(view)

from csv import DictReader
from html import escape
from pathlib import Path

OUT = Path(__file__).with_name("tbu")
INK, GREY = "#112c43", "#52677b"
BLUE, RED, JADE = "#1b61ae", "#ca4137", "#087969"


def label(x, y, value, size=16, color=INK, anchor="start", weight=400):
    return (f'<text x="{x}" y="{y}" fill="{color}" text-anchor="{anchor}" font-size="{size}" '
            f'font-weight="{weight}">{escape(str(value))}</text>')


def stroke(x1, y1, x2, y2, color, width=1, dash="none"):
    return (f'<path d="M{x1},{y1}L{x2},{y2}" fill="none" stroke="{color}" '
            f'stroke-width="{width}" stroke-dasharray="{dash}"/>')


def read():
    data = {}
    with (OUT/"traces.csv").open() as stream:
        for row in DictReader(stream):
            data.setdefault(row.pop("case"), []).append({k:float(v) for k,v in row.items()})
    return data


def grid(y, title, xmax, ymax, step, legend):
    out = label(40,y-49,title,20,weight=700)
    for j, (key, color, item) in enumerate(legend):
        x = 438 + j*232
        out += stroke(x,y-55,x+24,y-55,color,4) + label(x+31,y-49,item,15,color)
    for n in range(6):
        x = 95+198*n
        out += stroke(x,y,x,y+166,"#dee6ee")+label(x,y+188,f"{xmax*n/5:g}",14,GREY,"middle")
    for v in range(0,ymax+1,step):
        h = y+166-v/ymax*166
        out += stroke(95,h,1085,h,"#dee6ee")+label(81,h+5,v,14,GREY,"end")
    return out + label(1127,y+188,"µs",14,GREY,"end")


def panel(data, y, title, limits, rule, column, legend):
    xmax, ymax, step, factor = limits
    out = grid(y,title,xmax,ymax,step,legend)
    for key,color,_ in legend:
        points = [(p['us']*990/xmax+95, y+166-p[column]*factor/ymax*166) for p in data[key] if p["us"]<=xmax]
        coords = " ".join(f"{x:.2f},{v:.2f}" for x,v in points)
        out += f'<polyline points="{coords}" fill="none" stroke="{color}" stroke-width="2.8"/>'
    h = y+166-rule/ymax*166
    return out + stroke(95,h,1085,h,INK,1.4,"5 5")+label(1091,h+5,f"{rule:g}",14,INK)


def chart():
    data = read()
    legend = [("normal",BLUE,"100 nF · typ"),("short",JADE,"47 nF · fast"),("fast",RED,"100 nF · fast")]
    surge = [("down",RED,"TBU → RV1"),("mov",BLUE,"RV1 → TBU"),("ak",JADE,"AK3 → TBU")]
    out = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1160 1275" width="1160" height="1275">'
    out += '<rect width="100%" height="100%" fill="#fff"/><g font-family="Arial, sans-serif">'
    out += label(40,48,"DALI Button V4B   /   TBU-CA065-500-WH",30,weight=700)
    out += label(40,82,"TX   ·   +85 °C    /    16 V    /    250 mA    /    C14 = 330 pF    /    ITRIP = 390 mA    /    30 ns",18,GREY)
    out += panel(data,169,"01    U(DALI)   [V]",(50,20,5,1),4.5,"bus_v",legend)
    out += panel(data,449,"02    I(TBU)   [mA]",(50,500,100,1000),390,"path_a",legend)
    out += panel(data,729,"03    RX (MCU)   [V]",(50,4,1,1),1.65,"rx_v_or_upstream_a",legend)
    out += panel(data,1017,"04    |U(TBU)|   [V]    ·    +1 kV / 2 Ω",(80,1000,250,1),650,"drop_v",surge)
    out += label(40,1253,"ngspice   /   H100    ·    TBU behavioural model    ·    AK3-380C proxy    ·    surge at +25 °C",15,GREY)
    return out+"</g></svg>"


if __name__ == "__main__":
    (OUT/"scope.svg").write_text(chart())

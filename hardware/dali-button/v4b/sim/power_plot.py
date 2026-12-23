import csv
from html import escape
from pathlib import Path


HERE = Path(__file__).resolve().parent
INK = "#193148"
MUTED = "#5b6b7b"
BLUE = "#12668a"
TEAL = "#138061"
AMBER = "#bd6427"


def read_values(path):
    cases = {}
    with path.open() as source:
        for row in csv.DictReader(source):
            cases[row["case"], row["quantity"]] = float(row["value"])
    return cases


def label(x, y, copy, size=16, shade=INK, align="start", weight=400):
    return (f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" fill="{shade}" '
            f'text-anchor="{align}" font-weight="{weight}">{escape(copy)}</text>')


def line(x1, y1, x2, y2, color, width=1, dash=""):
    return (f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" '
            f'stroke="{color}" stroke-width="{width}" stroke-dasharray="{dash}"/>')


def chart(left, top, width, height, xticks, yticks):
    scale_x = lambda q: left + width * (q - xticks[0]) / (xticks[-1] - xticks[0])
    scale_y = lambda q: top + height * (yticks[-1] - q) / (yticks[-1] - yticks[0])
    nodes = []
    for q in yticks:
        y = scale_y(q)
        nodes += [line(left, y, left + width, y, "#dce4eb"), label(left - 12, y + 4, f"{q:g}", 13, MUTED, "end")]
    for q in xticks:
        x = scale_x(q)
        y = top + height
        nodes += [line(x, y, x, y + 5, MUTED), label(x, y + 24, f"{q:g}", 13, MUTED, "middle")]
    return nodes, scale_x, scale_y


def series(nodes, x, y, data, color, dash=""):
    for (x1, y1), (x2, y2) in zip(data, data[1:]):
        nodes.append(line(x(x1), y(y1), x(x2), y(y2), color, 2.8, dash))
    for xx, yy in data:
        nodes.append(f'<circle cx="{x(xx):.1f}" cy="{y(yy):.1f}" r="4.6" fill="{color}" stroke="white" stroke-width="1.2"/>')


def rx_panel(values):
    nodes, x, y = chart(65, 179, 495, 286, (0.6, 0.8, 1, 1.2), (3.5, 4.5, 5.5, 6.5, 7.5))
    nodes += [label(65, 109, "Supply margin with continuous receive", 20, weight=700),
              label(65, 135, "Worst of both bucks · 176 µF effective · rare local TX", 14, MUTED),
              label(65, 159, "Minimum STORE (V)", 14, MUTED),
              label(313, 520, "Additional average 3.3 V load (mA)", 15, MUTED, "middle")]
    for resistor, voltage, color, dash in ((150, 10, BLUE, ""), (180, 10, TEAL, ""), (150, 9.5, BLUE, "5 4"), (180, 9.5, TEAL, "5 4")):
        data = [(load, min(values[f"energy_{v}_{resistor}_2200_176_mixed_{voltage:g}v_{load:g}ma", "store_min"]
                           for v in ("fixed", "adjustable"))) for load in (0.6, 0.8, 1, 1.2)]
        series(nodes, x, y, data, color, dash)
    nodes += [line(65, y(5.2), 560, y(5.2), AMBER, 1, "3 4"), label(555, y(5.2) - 8, "5.2 V STORE screen", 12, AMBER, "end"),
              label(65, 551, "150 Ω", 14, BLUE, weight=700), label(130, 551, "180 Ω", 14, TEAL, weight=700),
              label(201, 551, "Solid 10 V / 65% · dashed 9.5 V / 50%", 13, MUTED)]
    return nodes


def inrush_panel(values):
    resistances = (150, 160, 165, 174, 180)
    nodes, x, y = chart(690, 179, 496, 286, resistances, (1.6, 1.8, 2, 2.2, 2.4))
    nodes += [label(690, 109, "Startup current at 22.5 V", 20, weight=700),
              label(690, 135, "1 ms applied ramp · both buck power paths share the charger", 14, MUTED),
              label(690, 159, "Peak bus input (mA)", 14, MUTED),
              label(938, 520, "LT3092 R2 (Ω)", 15, MUTED, "middle")]
    for corner, color in (("nominal", BLUE), ("maximum", AMBER)):
        data = [(resistor, 1000 * values[f"inrush_{resistor}_1ms_{corner}", "bus_peak"]) for resistor in resistances]
        series(nodes, x, y, data, color)
    nodes += [line(690, y(2), 1186, y(2), TEAL, 1, "3 4"), label(1179, y(2) - 8, "2 mA target", 12, TEAL, "end"),
              label(690, 551, "Nominal", 14, BLUE, weight=700), label(777, 551, "Part corner + 80 µA", 14, AMBER, weight=700),
              label(690, 578, "Flat capacitance model only. See inrush_review.md for J1 peaks.", 13, MUTED)]
    return nodes


def main():
    values = read_values(HERE / "power_sweep_results.csv")
    nodes = ['<svg xmlns="http://www.w3.org/2000/svg" width="1250" height="615" viewBox="0 0 1250 615" role="img">',
             '<title>V4B bus-power operating margins</title>',
             '<desc>Simulated STORE minima during sustained mixed traffic and startup bus peak current by charge-set resistor.</desc>',
             '<rect width="1250" height="615" fill="white"/>',
             '<g font-family="system-ui, sans-serif">', label(65, 54, "V4B bus-power operating margins", 30, weight=700),
             *rx_panel(values), *inrush_panel(values), "</g></svg>"]
    (HERE / "power_operating_margin.svg").write_text("\n".join(nodes) + "\n")


if __name__ == "__main__":
    main()

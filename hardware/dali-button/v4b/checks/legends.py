from collections import Counter
import csv
from pathlib import Path

from copper import MM, ROOT, read_board


def component_labels(board):
    with (ROOT / "assembly/bom.csv").open() as stream:
        expected = {r["Reference"] for r in csv.DictReader(stream) if not r["Reference"].startswith(("J", "TP"))}
    labels = [v for v in board["STRING"].values() if v["text"] in expected]
    counts = Counter(v["text"] for v in labels)
    assert len(expected) == 114
    assert set(counts) == expected, sorted(expected - set(counts))
    assert all(n == 1 for n in counts.values()), counts.most_common(3)
    assert all(v["layerId"] in (3, 4) and v["strokeWidth"] * MM >= .14999 for v in labels)
    return {v["text"]: v for v in labels}


def verify_rows(positions, labels):
    for bank in (38, 41):
        column = [f"R{bank + i}" for i in range(3)]
        assert len({positions[r][0] for r in column}) == 1
        assert len({labels[r]["x"] for r in column}) == 1
        assert all(labels[r]["layerId"] == 3 and labels[r]["angle"] == 90 for r in column)
        assert all(abs(labels[r]["y"] * MM - positions[r][1]) < .001 for r in column)
        for i, ref in enumerate(column):
            assert positions[ref][1] == positions[f"R{38 + i}"][1]
            assert abs(positions[ref][1] - positions[column[0]][1] + 2.975 * i) < .001


def main():
    labels = component_labels(read_board()[1])
    with (ROOT / "placement/placement.csv").open() as stream:
        positions = {r["Designator"]: (float(r["X mm"]), float(r["Y mm"])) for r in csv.DictReader(stream)}
    verify_rows(positions, labels)
    sides = {3: "Top", 4: "Bottom"}
    with (Path(__file__).parent / "legends.csv").open("w") as stream:
        table = csv.writer(stream, lineterminator="\n")
        table.writerow(["Reference", "Side", "Component X mm", "Component Y mm", "Label X mm",
                        "Label Y mm", "Angle", "CAD font mm"])
        for ref, v in sorted(labels.items()):
            table.writerow([ref, sides[v["layerId"]], *positions[ref], round(v["x"] * MM, 4),
                            round(v["y"] * MM, 4), v["angle"], round(v["fontSize"] * MM, 3)])
    print("Component references", len(labels), dict(Counter(sides[v["layerId"]] for v in labels.values())))


if __name__ == "__main__":
    main()

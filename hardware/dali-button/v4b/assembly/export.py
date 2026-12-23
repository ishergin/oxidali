import csv
from collections import defaultdict
from pathlib import Path
import re
import sys
from xml.etree import ElementTree
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent


def sheet(path):
    with ZipFile(path) as data:
        index = ElementTree.fromstring(data.read("xl/sharedStrings.xml"))
        strings = ["".join(s.itertext()) for s in index]
        cells = ElementTree.fromstring(data.read("xl/worksheets/sheet1.xml"))
    rows = []
    for row in cells.findall(".//{*}row"):
        fields = {}
        for cell in row:
            value = cell.findtext("{*}v")
            column = re.match("[A-Z]+", cell.get("r"))[0]
            fields[column] = strings[int(value)] if cell.get("t") == "s" else value
        if not rows:
            headers = fields
        rows.append({headers[k]: v for k, v in fields.items()})
    return [r for r in rows[1:] if any(r.values())]


def by_key(path, key):
    with path.open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    result = {row[key]: row for row in rows}
    assert len(rows) == len(result) == 127
    return result


def check_native(native, parts):
    seen = set()
    for row in sheet(native / "BOM.xlsx"):
        refs = row["Designator"].split(",")
        assert len(refs) == int(row["Quantity"])
        for key in refs:
            assert key not in seen and parts[key]["MPN"] == row["Manufacturer Part"], key
            seen.add(key)
    assert seen == {k for k, v in parts.items() if v["LCSC"] and k != "U9"}
    positions = by_key(HERE.parent / "placement/placement.csv", "Designator")
    rows = sheet(native / "Placement.xlsx")
    placement = {r["Designator"]: r for r in rows}
    assert len(rows) == 127 and placement.keys() == positions.keys() == parts.keys()
    for key, r in placement.items():
        p = positions[key]
        assert r["Layer"] == "T" and p["Side"] == "Top"
        assert (float(p["Rotation"]) - float(r["Rotation"])) % 360 == 0, key
        for axis in "XY":
            assert abs(float(r["Ref " + axis].removesuffix("mm")) - float(p[axis + " mm"])) < 0.001, key
    return placement


def write(path, columns, rows):
    with path.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(columns)
        writer.writerows(rows)


def export(folder, plan, parts, placement):
    refs = plan["Factory fit"].split()
    hand = plan["Hand fit"].split()
    assert sorted(refs + hand) == sorted(r for r, p in parts.items() if p["LCSC"])
    assert plan["DNP"] == "C30" and {"C2", "D8", "F1", "RV1", "U9"} <= set(hand)
    groups = defaultdict(list)
    for ref in refs:
        p = parts[ref]
        assert p["Mount"] == "SMT" and placement[ref]["SMD"] == "Yes", ref
        groups[p["MPN"], p["PCB footprint"], p["LCSC"]].append(ref)
    folder.mkdir(parents=True, exist_ok=True)
    write(folder / "BOM.csv", ("Comment", "Designator", "Footprint", "LCSC Part #"),
          ((m, ",".join(v), f, code) for (m, f, code), v in groups.items()))
    columns = ("Designator", "Mid X", "Mid Y", "Layer", "Rotation")
    write(folder / "CPL.csv", columns, ([placement[ref][k] for k in columns] for ref in refs))
    write(folder / "Manual.csv", ("Reference", "MPN", "LCSC", "Source"),
          ((ref, parts[ref]["MPN"], parts[ref]["LCSC"], parts[ref]["Source"]) for ref in hand))
    print(plan["Plan"], len(refs), "factory", len(hand), "manual", len(groups), "groups")


def main(native, target):
    parts = by_key(HERE / "bom.csv", "Reference")
    placement = check_native(native, parts)
    with (HERE / "allocation.csv").open(newline="") as stream:
        plans = [p for p in csv.DictReader(stream) if p["Variant"] == "BUCK_ADJ+NFC+LED"
                 and p["Target boards"] == "10" and p["Plan"].startswith("Economic ")]
    assert len(plans) == 3
    for plan in plans:
        export(target / plan["Plan"].replace(" ", "-"), plan, parts, placement)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))

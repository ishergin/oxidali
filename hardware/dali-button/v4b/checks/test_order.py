import csv
from pathlib import Path
import re
import unittest
from xml.etree import ElementTree
from zipfile import ZipFile

from shapely import STRtree

import copper
import gbr

ROOT = Path(__file__).resolve().parents[1]
ORDER = ROOT / "jlcpcb"
GERBER, BOM, PLACES = (ORDER / ("DB4B_113_" + name) for name in ("Gerber.zip", "BOM.xlsx", "PickAndPlace.xlsx"))
NS = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
THROUGH_HOLE = {"C2", "F1", "RV1"}


def text(node):
    return "".join(t.text or "" for t in node.iter(NS + "t"))


def table(path):
    with ZipFile(path) as book:
        shared = [text(item) for item in ElementTree.fromstring(book.read("xl/sharedStrings.xml"))]
        sheet = ElementTree.fromstring(book.read("xl/worksheets/sheet1.xml"))
    lines = []
    for row in sheet.iter(NS + "row"):
        line = {}
        for cell in row:
            value = cell.findtext(NS + "v", "")
            line[re.match("[A-Z]+", cell.get("r")).group()] = shared[int(value)] if cell.get("t") == "s" else value
        lines.append(line)
    head, *body = lines
    return [r for r in ({name: line.get(col, "") for col, name in head.items()} for line in body) if any(r.values())]


def rows(path):
    with (ROOT / path).open() as stream:
        return list(csv.DictReader(stream))


class NativeOrder(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.parts = {p["Reference"]: p for p in rows("assembly/bom.csv")}
        cls.fitted = {ref for ref, p in cls.parts.items() if p["LCSC"]}

    def test_the_folder_holds_one_order(self):
        self.assertEqual({p for p in ORDER.iterdir() if not p.name.startswith(".")}, {GERBER, BOM, PLACES})

    def test_gerber_archive_is_the_checked_fabrication_folder(self):
        layers = {p.name: p.read_bytes() for p in (ROOT / "fabrication").iterdir() if not p.name.startswith(".")}
        with ZipFile(GERBER) as job:
            found = {name: job.read(name) for name in job.namelist() if name != "How-to-order-PCB.txt"}
        self.assertEqual(found.keys(), layers.keys())
        for name, data in layers.items():
            self.assertEqual(found[name], data, name)

    def test_bom_names_every_fitted_part_once(self):
        found = {}
        for line in table(BOM):
            refs = [ref.strip() for ref in line["Designator"].split(",")]
            self.assertEqual(len(refs), int(line["Quantity"]), refs)
            for ref in refs:
                self.assertNotIn(ref, found)
                found[ref] = line["LCSC Part #"], line["Manufacturer Part"], line["Footprint"]
        self.assertEqual(found, {ref: tuple(self.parts[ref][k] for k in ("LCSC", "MPN", "PCB footprint"))
                                 for ref in self.fitted})

    def test_positions_match_the_placement_table(self):
        found = {p["Designator"]: p for p in table(PLACES)}
        places = {p["Designator"]: p for p in rows("placement/placement.csv")}
        self.assertEqual(found.keys(), places.keys())
        for ref, place in places.items():
            for axis in "XY":
                self.assertAlmostEqual(float(found[ref][f"Mid {axis}"].removesuffix("mm")),
                                       float(place[f"{axis} mm"]), delta=.001, msg=ref)
            self.assertEqual((found[ref]["Layer"], float(found[ref]["Rotation"])), ("T", float(place["Rotation"])), ref)

    def test_paste_opens_only_the_reflow_pads(self):
        pads = list(copper.read_pads(*copper.read_board()))
        tree = STRtree([pad for *_, pad in pads])
        found = []
        for _, shape, _ in gbr.read(ROOT / "fabrication/Gerber_TopPasteMaskLayer.GTP"):
            index, = tree.query(shape.centroid, predicate="within")
            found.append(pads[index][0])
        reflow = self.fitted - THROUGH_HOLE
        self.assertCountEqual(found, [key for key, *_ in pads if key.split(".")[0] in reflow])

    def test_factory_plan_matches_the_order(self):
        plan, = [r for r in rows("assembly/allocation.csv") if r["Plan"] == "Economic Top"
                 and r["Target boards"] == "5" and r["Variant"] == "BUCK_ADJ+NFC+LED"]
        self.assertCountEqual(plan["Factory fit"].split(), self.fitted)
        self.assertEqual((plan["Hand fit"], plan["DNP"]), ("", "C30"))


if __name__ == "__main__":
    unittest.main()

import csv
import json
from pathlib import Path
import sys
import tempfile
import unittest
from zipfile import ZipFile

from shapely import box

import gbr

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "assembly"))
import jlcpcb


class FullAssembly(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        dest = Path(folder.name) / "order"
        jlcpcb.export(dest)
        with next(dest.glob("*BOM.csv")).open(encoding="utf-8-sig") as stream:
            cls.bom = list(csv.DictReader(stream))
        with next(dest.glob("*CPL.csv")).open() as stream:
            cls.cpl = list(csv.DictReader(stream))
        cls.archive = next(dest.glob("*.zip"))
        cls.output = dest

    def test_checked_in_order_is_the_reproducible_export(self):
        order = ROOT / "jlcpcb"
        self.assertEqual({p.name for p in order.iterdir() if not p.name.startswith(".")},
                         {jlcpcb.PREFIX + file for file in ("Gerber.zip", "BOM.csv", "CPL.csv")})
        for p in self.output.glob("*.csv"):
            self.assertEqual(p.read_bytes(), (order / p.name).read_bytes(), p.name)
        with ZipFile(self.archive) as generated, ZipFile(order / self.archive.name) as saved:
            self.assertCountEqual(generated.namelist(), saved.namelist())
            for name in generated.namelist():
                self.assertEqual(generated.read(name), saved.read(name), name)

    def test_u9_footprint_has_paste_in_both_native_documents(self):
        project = ROOT / "Dali_Button_V4B"
        for path in (next(project.rglob("*.epcb2")), project / "sch/Button/02_Digital.esch2"):
            with self.subTest(document=path.name):
                pads = []
                selected = False
                for line in path.read_text().splitlines():
                    header, body = line.split("||", 1)
                    kind = json.loads(header)["type"]
                    if kind == "META" and body.rstrip("|"):
                        selected = json.loads(body.rstrip("|")).get("title") == "SO-8_L4.9-W3.9-P1.27-LS6.0-BL"
                    if selected and kind == "PAD" and body.rstrip("|"):
                        pads.append(json.loads(body.rstrip("|")))
                self.assertCountEqual([p["num"] for p in pads], list("12345678"))
                self.assertTrue(all(p["topPasteExpansion"] == 0 for p in pads))

    def test_factory_allocation_matches_the_order(self):
        with (ROOT / "assembly/allocation.csv").open() as stream:
            plan, = [r for r in csv.DictReader(stream) if r["Plan"] == "Economic Top"
                     and r["Target boards"] == "5" and r["Variant"] == "BUCK_ADJ+NFC+LED"]
        self.assertCountEqual(plan["Factory fit"].split(), [p["Designator"] for p in self.cpl])
        self.assertEqual(plan["Hand fit"], "")
        self.assertEqual(plan["DNP"], "C30")

    def test_exactly_the_113_fitted_parts_are_in_both_files(self):
        with (ROOT / "assembly/bom.csv").open() as stream:
            expected = {p["Reference"]: p["LCSC"] for p in csv.DictReader(stream) if p["LCSC"]}
        refs = {}
        for row in self.bom:
            group = row["Designator"].split(",")
            self.assertEqual(len(group), int(row["Quantity"]))
            for ref in group:
                self.assertNotIn(ref, refs)
                refs[ref] = row["LCSC Part #"]
        self.assertEqual(len(self.bom), 63)
        self.assertEqual(refs, expected)
        self.assertEqual(len(self.cpl), 113)
        self.assertCountEqual((r["Designator"] for r in self.cpl), list(expected))
        self.assertTrue(all(r["Layer"] == "Top" for r in self.cpl))

    def test_u9_top_side_at_original_rotation(self):
        u9 = next(p for p in self.bom if p["Designator"] == "U9")
        self.assertEqual(u9["LCSC Part #"], "C3304275")
        self.assertEqual(u9["Manufacturer Part"], "ST25DV64KC-IE6S3")
        self.assertNotIn("NOPASTE", u9["Footprint"])
        pos = next(p for p in self.cpl if p["Designator"] == "U9")
        self.assertEqual([float(pos[k]) for k in ("Mid X", "Mid Y", "Rotation")], [7, 5.2, 270])

    def test_zip_matches_fabrication_and_includes_all_eight_u9_windows(self):
        fab = ROOT / "fabrication"
        paste = next(fab.glob("*.GTP"))
        with ZipFile(self.archive) as job:
            self.assertCountEqual(job.namelist(), [f.name for f in fab.iterdir() if not f.name.startswith(".")])
            for name in job.namelist():
                self.assertEqual(job.read(name), (fab / name).read_bytes(), name)
            path = Path(job.extract(paste.name, self.archive.parent))
        windows = gbr.read(path)
        mask = gbr.union(next(fab.glob("*.GTS")))
        self.assertEqual(len(windows), 305)
        for x in (4.54992, 9.45008):
            for y in (3.295, 4.565, 5.835, 7.105):
                land = box(x - .9, y - .3, x + .9, y + .3)
                self.assertEqual(sum(g.equals_exact(land, 1e-8) for _, g, _ in windows), 1)
                self.assertTrue(mask.covers(land))


if __name__ == "__main__":
    unittest.main()

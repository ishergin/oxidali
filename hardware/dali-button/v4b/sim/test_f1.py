import json
import unittest
from pathlib import Path


class H100Board(unittest.TestCase):
    def test_protection_path(self):
        parts = json.loads((Path(__file__).parents[1] / "checks/netlist.json").read_text())
        self.assertEqual(parts["C1"]["lcsc"], "C5375933")
        self.assertEqual(parts["F1"]["lcsc"], "C1741750")
        self.assertEqual(parts["R47"]["lcsc"], "C844642")
        self.assertEqual(parts["D10"]["lcsc"], "C478190")
        self.assertEqual(set(parts["R47"]["pins"].values()), {"RECT", "U1_IN"})
        self.assertEqual(parts["D10"]["pins"], {"1": "U1_IN", "2": "CHARGE"})
        self.assertEqual(parts["D2"]["pins"]["2"], "CHARGE")
        self.assertEqual([parts["U1"]["pins"][k] for k in "78"], ["U1_IN", "U1_IN"])

    def test_fitted_deck(self):
        from devices import BOARD
        from pulse_review import modify

        deck = Path(__file__).with_name("board_h100.inc").read_text()
        self.assertEqual(deck, modify(BOARD, "H100"))
        for element in ("C1 rect 0 220p", "Ru rect uin 100", "Dl chg lnode zcharge",
                        "Vl uin lnode 0", "Bchg uin chg"):
            self.assertEqual(deck.count(element), 1)

    def test_result_sets(self):
        import csv
        import math

        counts = dict(tx=72, step=12, line=24, mains_edge=64, short=8, surge=96, blocking=16, sensitivity=24)
        for name, size in counts.items():
            with (Path(__file__).parent / "f1" / (name + ".csv")).open() as table:
                rows = list(csv.DictReader(table))
            self.assertEqual(len(rows), size, name)
            for row in rows:
                self.assertTrue(all(value.lower() not in ("nan", "inf", "-inf") for value in row.values()))
                self.assertTrue(math.isfinite(float(row["rf"])))
                if name == "surge" and float(row["rf"]) != 3.3:
                    self.assertEqual(row["f1_ratio"], "")

    def test_resistance_effect(self):
        from f1_review import tx

        a = tx((.6, 25, 16))
        b = tx((12.2, 25, 16))
        self.assertAlmostEqual(b["low_v"] - a["low_v"], 2.9, delta=.06)
        self.assertLess(a["low_v"], 4.5)
        self.assertGreater(b["low_v"], 4.5)


if __name__ == "__main__":
    unittest.main()

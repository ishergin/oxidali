import csv
from pathlib import Path
import unittest

import h100_reserve as reserve

TABLE = Path(reserve.__file__).with_name("c315") / "reserve.csv"


class SupplyReserve(unittest.TestCase):
    def test_start_level_comes_from_the_firmware(self):
        self.assertEqual(reserve.start_volts(), 6)

    def test_verdict_tells_a_late_start_from_a_lost_rail(self):
        self.assertEqual(reserve.verdict(6, 3.3, 6), "ok")
        self.assertEqual(reserve.verdict(5.99, 3.3, 6), "FAIL")
        self.assertEqual(reserve.verdict(6.5, 2.9, 6), "COLLAPSE")

    def test_table_covers_every_case_and_its_verdicts(self):
        with TABLE.open() as stream:
            rows = [{k: v if k == "verdict" else float(v) for k, v in row.items()} for row in csv.DictReader(stream)]
        cases = {(row["load_ma"], row["efficiency"]) for row in rows}
        self.assertEqual(cases, {(load, eff) for load in reserve.LOADS_MA for eff in reserve.EFFICIENCIES})
        self.assertEqual(len(rows), len(cases))
        for row in rows:
            self.assertEqual(row["start_v"], reserve.start_volts())
            self.assertEqual(row["verdict"], reserve.verdict(row["store_v"], row["rail_v"], row["start_v"]))

    def test_one_case_is_reproduced(self):
        row = reserve.evaluate((1., .5))
        self.assertAlmostEqual(row["store_v"], 5.99057, places=4)
        self.assertEqual(row["verdict"], "FAIL")


if __name__ == "__main__":
    unittest.main()

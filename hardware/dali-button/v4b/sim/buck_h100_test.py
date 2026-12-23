import csv
import math
from pathlib import Path
import unittest

import buck_h100


class SwitchingScenarios(unittest.TestCase):
    def test_light_load_packets_regulate(self):
        row = buck_h100.single(buck_h100.Case("control", "fixed", 6, .0006))
        self.assertGreater(row["vout_mean"], 3.25)
        self.assertLess(row["vout_mean"], 3.4)
        self.assertGreater(row["pulses"], 0)
        self.assertGreater(row["peak_l_a"], .2)
        self.assertLess(row["peak_l_a"], .85)
        self.assertGreater(row["ls_time"], 0)
        self.assertGreater(row["idle_time"], 0)
        self.assertGreater(row["pin_w"], row["pout_w"])

    def test_cold_start_has_soft_start_and_valid_store_accounting(self):
        row = buck_h100.single(buck_h100.Case("cold", "cold", 0, .0006))
        self.assertGreater(row["startup_3v_s"], 0)
        self.assertGreater(row["vout_final"], 3.0)
        self.assertGreater(row["store_final"], 5.0)
        self.assertGreater(row["charge_in_j"], 0)

    def test_recorded_switch_stage_agrees_with_ngspice(self):
        path = Path(__file__).with_name("buck_h100_replay.csv")
        with path.open() as stream:
            [row] = list(csv.DictReader(stream))
        self.assertLess(float(row["max_rail_difference_mv"]), 1)
        self.assertLess(abs(float(row["ode_il_peak_a"]) - float(row["spice_il_peak_a"])), .005)

    def test_weak_start_depends_on_supervisor_delay(self):
        path = Path(__file__).with_name("buck_h100_corners.csv")
        with path.open() as stream:
            corner = {row["case"]: row for row in csv.DictReader(stream)}
        self.assertEqual(len(corner), len(list(buck_h100.corners())))
        self.assertEqual(float(corner["startup_weak_store"]["restarts"]), 1)
        self.assertLess(float(corner["startup_weak_store"]["enabled_rail_min"]), 3)
        self.assertEqual(float(corner["cold_weak_store"]["restarts"]), 0)
        self.assertGreater(float(corner["cold_weak_store"]["enabled_store_min"]), 4.6)
        self.assertGreater(float(corner["cold_weak_store"]["startup_3v_s"]), .31)
        self.assertLess(float(corner["cold_weak_store"]["startup_3v_s"]), .35)
        for name, cases in (("steady", buck_h100.steady_cases), ("transient", buck_h100.transient_cases)):
            with Path(__file__).with_name(f"buck_h100_{name}.csv").open() as stream:
                rows = list(csv.DictReader(stream))
            self.assertEqual(len(rows), len(list(cases())))
            for row in rows:
                self.assertTrue(all(math.isfinite(float(value)) for key,value in row.items()
                                    if key not in ("case", "mode")))

    def test_physical_parameters_are_separate_from_sensitivity(self):
        params = buck_h100.Case("control", "fixed", 6, .0006)
        self.assertEqual(params.inductance, 6.8e-6)
        self.assertEqual(params.cff, 100e-12)
        self.assertEqual(params.cboot, 100e-9)


if __name__ == "__main__":
    unittest.main()

import csv
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import numpy as np

import devices
import pulse_review as pulse


class ProtectionStudy(unittest.TestCase):
    def test_every_eft_pulse_keeps_its_polarity_through_the_tail(self):
        for volts in (-1000, 1000, -500):
            body, _, _ = pulse.stimulus(pulse.Stress("H100", "eft", volts=volts))
            rows = [line.split() for line in body.splitlines() if line.startswith("+ ") and len(line.split()) == 9]
            self.assertEqual(len(rows), 30)
            for row in rows:
                self.assertEqual(list(map(float, row[2::2])), [0, volts, volts / 2, 0])

    def test_local_tvs_only_protects_charger_and_keeps_d1(self):
        net = pulse.modify(devices.BOARD, "T100")
        self.assertIn("Ru rect uin 100\n", net)
        self.assertIn("Bchg uin chg", net)
        self.assertIn("Dl chg lnode zcharge", net)
        self.assertIn("Vit rect tx0 0", net)
        self.assertNotIn("v(rect,chg)", net)
        self.assertEqual(pulse.modify(devices.BOARD, "PCB"), devices.BOARD)

    def test_equal_area_is_not_a_single_pulse_rating(self):
        t = np.arange(6) * 1e-6
        row = pulse.fuse(t, np.array([0, 2, 2, 2, 2, 0]), 3.3)
        self.assertAlmostEqual(row["f1_peak_w"], 13.2)
        self.assertAlmostEqual(row["f1_energy_mj"], 0.0528)
        self.assertAlmostEqual(row["f1_equiv_us"], 4.0)
        self.assertGreater(row["f1_curve_w"], 370)
        self.assertEqual(pulse.fuse(t * 0.01, np.ones(6), 3.3)["f1_curve_w"], "")

    def test_heat_and_soas_use_simultaneous_channel_power(self):
        t = np.linspace(0, 1e-6, 501)
        row = pulse.mosfet(t, 500 * (t > 0.5e-6), 10 * (t < 0.5e-6), 85)
        self.assertEqual(row["q2_peak_w"], 0)
        self.assertEqual(row["q2_rise_k"], 0)
        self.assertFalse(row["q2_chart_covers_tc"])
        self.assertAlmostEqual(pulse.thermal(np.array([0., 1.]), np.ones(2)), 2.39991, places=3)


class GeneratorStudy(unittest.TestCase):
    def test_two_ohm_source_has_different_open_and_short_shapes(self):
        for case, peak, rise, duration in (("open", 1000, 1.2, 50), ("short", 500, 8, 20)):
            row = pulse.calibration(case)
            self.assertLess(abs(row["peak"] / peak - 1), 0.01)
            self.assertLess(abs(row["front_us"] / rise - 1), 0.05)
            self.assertLess(abs(row["duration_us"] / duration - 1), 0.03)
            self.assertLess(row["undershoot_pct"], 30)

    def test_smaller_capacitor_also_changes_the_measured_port(self):
        net = pulse.current_budget.terminal_case((120, 85, 30, "cold", -1, 22.5))[2]
        self.assertIn("C1 cp 0 105p", pulse.modify(net, "TlightLow"))
        self.assertIn("C1 rect 0 100p", pulse.modify(devices.BOARD, "Tlight"))
        self.assertIn("C1 rect 0 220p", devices.BOARD)

    def test_narrow_zener_uses_its_own_knee_and_capacitance(self):
        net = pulse.modify(devices.BOARD, "H100")
        self.assertIn("Ru rect uin 100", net)
        model = next(line for line in net.splitlines() if line.startswith(".model zcharge"))
        self.assertIn("bv=24.35", model)
        self.assertIn("tbv1=-0.022", model)
        self.assertIn("cjo=5.5e-11", model)

    def test_extreme_matrix_includes_both_q1_states(self):
        for generate in (pulse.extremes, pulse.edges, pulse.lines, pulse.impulses, pulse.narrow, pulse.extra):
            cases = list(generate())
            self.assertEqual(len(cases), len(set(cases)), generate.__name__)
        self.assertEqual({c.mode for c in pulse.extremes()}, {"active", "inert"})

    def test_lower_tvs_on_d1_needs_no_extra_parts(self):
        net = pulse.modify(devices.BOARD, "D24")
        self.assertIn("Dt1 tx tm tvs24", net)
        self.assertIn("Bchg rect chg", net)


class RecoveryPath(unittest.TestCase):
    def warm_retry(self, folder, sample=7137):
        row = dict(case="retry", first_us=1000, last_us=19869, fast_edges=47, margin_us=13,
                   low_v=3.01, high_v=9.51, rail_v=3.29, startup_ma=2.04, local="01A0",
                   line="01A0 008002", sent=1, received=1, collisions=1, errors=1, line_errors=1,
                   faults=0, dropped=0, resets=0, predicted=0, yielded=0, recovered=0)
        with (folder / "loopback.csv").open("w", newline="") as stream:
            writer = csv.DictWriter(stream, fieldnames=list(row))
            writer.writeheader()
            writer.writerow(row)
        (folder / "retry.csv").write_text(
            "time_us,event,value\n1000,state,1\n1649,state,3\n1936,adc,7145\n2945,state,4\n"
            f"3009,state,5\n3010,state,8\n16736,adc,{sample}\n16736,state,0\n19805,state,6\n19869,state,1\n")

    def test_h100_waits_for_store_without_changing_the_original_reference(self):
        import loopback
        import pulse_check
        with TemporaryDirectory() as tmp, patch.object(loopback, "EXAMPLES", [loopback.Example("retry")]):
            folder = Path(tmp)
            self.warm_retry(folder)
            pulse_check.comparison("H100", folder)
            with (folder / "gate.csv").open() as stream:
                gate = next(csv.DictReader(stream))
            self.assertEqual((gate["waited"], gate["same_as_reference"]), ("1", "0"))
            with self.assertRaises(AssertionError):
                loopback.check(folder)
            self.warm_retry(folder, 5999)
            with self.assertRaises(AssertionError):
                pulse_check.comparison("H100", folder)

    def test_retry_observes_the_conversion_that_arrives_during_recovery(self):
        import loopback
        import pulse_check
        with TemporaryDirectory() as tmp, patch.object(loopback, "EXAMPLES", [loopback.Example("retry")]):
            folder = Path(tmp)
            self.warm_retry(folder)
            path = folder / "retry.csv"
            text = path.read_text().replace("1936,adc,7145", "1936,adc,7200")
            path.write_text(text.replace("3010,state,8", "6136,adc,7125\n6136,state,8"))
            pulse_check.comparison("H100", folder)
            with (folder / "gate.csv").open() as stream:
                self.assertEqual(next(csv.DictReader(stream))["before_mv"], "7125")
            path.write_text(path.read_text().replace("6136,state,8", "6138,state,8"))
            with self.assertRaises(AssertionError):
                pulse_check.comparison("H100", folder)

    def test_deferred_retry_requires_fresh_store(self):
        from pulse_check import retry_gate
        with self.assertRaises(AssertionError):
            retry_gate(19000, 35700, [(18000, 7145)], True)
        with self.assertRaises(AssertionError):
            retry_gate(19000, 35700, [(18000, 7145), (33000, 5999)], True)
        self.assertEqual(retry_gate(19000, 35700, [(18000, 7145), (33000, 7137)], True), (7145, 7137))

    def test_eligibility_is_decided_at_recovery_entry(self):
        from pulse_check import retry_gate
        with self.assertRaises(AssertionError):
            retry_gate(19000, 22000, [(18000, 7199)], False)
        self.assertEqual(retry_gate(19000, 22000, [(18000, 7200)], False), (7200, 7200))


if __name__ == "__main__":
    unittest.main()

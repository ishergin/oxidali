import csv
import math
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import hvcheck


class ProtectionScenarios(unittest.TestCase):
    def test_recovery_uses_exact_fitted_board_and_duration(self):
        case = hvcheck.RECOVERIES[0]
        deck, trial = hvcheck.recovery_deck(case, 60, "60u")
        self.assertIn("Rf pl pfr {rf}", deck)
        self.assertIn("rf=3.3", deck)
        self.assertIn("Ru rect uin 100", deck)
        self.assertIn("C1 rect 0 220p", deck)
        self.assertIn("Dl chg lnode zcharge", deck)
        self.assertIn("Bmeteru1", deck)
        self.assertIn("abs(v(uin,chg))", deck)
        self.assertEqual(trial.duration, 60)

    def test_single_faults_change_only_named_part(self):
        net = hvcheck.fault_board("d10_open")
        self.assertNotIn("Dl chg lnode zcharge", net)
        for required in ("Ru rect uin 100", "Rf pl pfr {rf}", "Xq2 qd hvg"):
            self.assertIn(required, net)
        self.assertIn("Rfail qd src 0.02", hvcheck.fault_board("q2_short"))

    def test_fitted_fault_case_outcomes(self):
        with Path(__file__).with_name("hvcheck-fault.csv").open() as stream:
            rows = list(csv.DictReader(stream))
        expected = [case for case in hvcheck.fault_cases() if not case.warm]
        self.assertEqual(len(rows), len(expected))
        for row, case in zip(rows, expected):
            self.assertEqual((row["fault"], row["polarity"], row["source"], row["stop_us"]),
                             (case.fault, str(case.polarity), case.source, str(case.stop_us)))
            self.assertTrue(all(math.isfinite(float(value)) for key, value in row.items()
                                if key not in ("fault", "source") and value))
        select = {(row["fault"], row["polarity"], row["stop_us"]): row
                  for row in rows if row["source"] == "line"}
        self.assertLess(float(select["intact", "1", "120"]["f1_a"]), 3)
        self.assertGreater(float(select["q2_short", "1", "120"]["br1_fwd_a"]), 35)
        self.assertGreater(float(select["rv1_short", "1", "120"]["f1_a"]), 35)
        self.assertLess(float(select["rv1_short", "1", "120"]["br1_fwd_a"]), .01)
        self.assertGreater(float(select["br1_diode_short", "-1", "120"]["br1_fwd_a"]), 35)
        self.assertGreater(float(select["d5_open", "1", "10000"]["q2_channel_mj"]), 500)

    def test_warm_and_thermal_fault_oracles(self):
        here = Path(__file__).parent
        with (here / "hvcheck-fault-warm.csv").open() as stream:
            rows = {row["fault"]: row for row in csv.DictReader(stream)}
        self.assertEqual(len(rows), len([case for case in hvcheck.fault_cases() if case.warm]))
        self.assertLess(float(rows["intact"]["q2_soa_1us"]), 1)
        self.assertGreater(float(rows["q3_open"]["q2_soa_1us"]), 1)
        self.assertAlmostEqual(float(rows["d5_open"]["q2_channel_w"]),
                               float(rows["r34_open"]["q2_channel_w"]), delta=.1)
        with (here / "hvcheck-thermal.csv").open() as stream:
            data = {row["fault"]: row for row in csv.DictReader(stream)}
        self.assertEqual(data["intact"]["pass_tj_screen"], "True")
        self.assertEqual(data["d5_open"]["pass_tj_screen"], "False")
        self.assertGreater(float(data["d5_open"]["tj_est_c"]), 150)

    def test_inert_channel_discloses_clamp_failures(self):
        with Path(__file__).with_name("hvcheck-fault-surge-inert.csv").open() as stream:
            rows = list(csv.DictReader(stream))
        self.assertEqual(len(rows), 12)
        positive = {row["fault"]: row for row in rows if row["polarity"] == "1"}
        self.assertLess(float(positive["intact"]["u1_abs"]), 40)
        self.assertGreater(float(positive["d10_open"]["u1_abs"]), 40)
        self.assertGreater(float(positive["r47_short"]["u1_abs"]), 40)
        self.assertGreater(float(positive["d1_open"]["q1_vgs_abs"]), 20)
        self.assertGreater(float(positive["rv1_open"]["q2_vds_pk"]), 950)

    def test_ordinary_dali_single_faults_and_ideal_clamp_current(self):
        here = Path(__file__).parent
        with (here / "hvcheck-extra.csv").open() as stream:
            rows = list(csv.DictReader(stream))
        self.assertEqual(len(rows), len(list(hvcheck.extra_cases())))
        normal = {row["fault"]: row for row in rows if row["source"] == "dali"}
        self.assertLess(float(normal["intact"]["q2_vgs_abs"]), 20)
        self.assertGreater(float(normal["d4_open"]["q2_vgs_abs"]), 20)
        self.assertGreater(float(normal["r11_open"]["ninp_max"]), 6)
        with (here / "hvcheck-receiver.csv").open() as stream:
            clamp = list(csv.DictReader(stream))
        self.assertEqual(len(clamp), len(list(hvcheck.receiver_cases())))
        self.assertLess(max(float(row["clamp_peak_ma"]) for row in clamp), 10)

    def test_pulse_tolerance_and_step_controls(self):
        with Path(__file__).with_name("hvcheck-pulse.csv").open() as stream:
            rows = list(csv.DictReader(stream))
        self.assertEqual(len(rows), len(list(hvcheck.pulse_cases())))
        controls = rows[-3:]
        self.assertEqual([float(row["step_ns"]) for row in controls], [10, 5, 2])
        self.assertLess(max(float(row["f1_peak_a"]) for row in controls) -
                        min(float(row["f1_peak_a"]) for row in controls), .05)
        self.assertLess(max(float(row["u1_max_v"]) for row in controls) -
                        min(float(row["u1_max_v"]) for row in controls), .1)
        self.assertGreater(min(float(row["f1_ratio"]) for row in controls), 1)
        severe = [row for row in rows if abs(int(row["volts"])) == 4000]
        self.assertGreater(max(float(row["q2_vds_v"]) for row in severe), 885)

    def test_recoveries_restore_modeled_frame(self):
        here = Path(__file__).parent
        for name in ("hvcheck-recovery-short.csv", "hvcheck-recovery-one.csv",
                     "hvcheck-recovery-one-coarse.csv", "hvcheck-recovery.csv"):
            with (here / name).open() as stream:
                rows = list(csv.DictReader(stream))
            self.assertEqual(len(rows), len(hvcheck.RECOVERIES))
            for row in rows:
                self.assertTrue(all(math.isfinite(float(value)) for key, value in row.items()
                                    if key != "case"))
                self.assertGreaterEqual(float(row["rail_recovered"]), 3)
                self.assertEqual(int(row["rx_errors"]), 0)
                self.assertLessEqual(float(row["tx_low"]), 4.5)
                self.assertGreaterEqual(float(row["tx_high"]), 9.5)

    def test_streaming_progress_preserves_ngspice_measures(self):
        deck = """Streaming measurement
Vsrc feed 0 PWL(0 0 1m 1)
R1 feed out 1k
C1 out 0 1u
.save v(out)
.tran 10u 10m 0 10u uic
.meas tran peak max v(out)
.meas tran avg avg v(out) from=2m to=10m
.end
"""
        with TemporaryDirectory() as folder:
            path = Path(folder) / "probe.cir"
            path.write_text(deck)
            batch = hvcheck.execute_recovery(path, None, 60, False)
            stream = hvcheck.execute_recovery(path, path.with_suffix(".progress"), 60, True)
            self.assertAlmostEqual(hvcheck.raw_last_time(path.with_suffix(".raw")), .01)
            self.assertEqual(dict(hvcheck.fs.RESULT.findall(batch.stdout.lower())),
                             dict(hvcheck.fs.RESULT.findall(stream.stdout.lower())))

    def test_expected_matrix_contains_control_and_both_voltages(self):
        self.assertIn("intact", hvcheck.FAULTS)
        self.assertEqual({case.voltage for case in hvcheck.RECOVERIES}, {230, 253})
        self.assertEqual({case.warm for case in hvcheck.RECOVERIES}, {False, True})


class RecoveryMeasurements(unittest.TestCase):
    def test_peak_does_not_replace_waveform_before_average_and_late_gate(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / "recovery.cir"
            path.write_text("""H100 probe names
V1 p2 0 PWL(0 0 100m 4)
V2 vgs2 0 PWL(0 2 100m 0)
.save v(p2) v(vgs2)
.meas tran p2 max v(p2)
.meas tran vgs2 max v(vgs2)
.meas tran p_q2 avg v(p2) from=5m to=95m
.meas tran late_vgs max v(vgs2) from=80m to=100m
.tran 1m 100m
.end
""")
            output = hvcheck.stream_recovery(path, None, 20)
            self.assertEqual(output.returncode, 0)
            self.assertNotIn("failed!", output.stderr.lower())
            measures = dict(hvcheck.fs.RESULT.findall(output.stdout.lower()))
            for name, value in dict(p2=4, vgs2=2, p_q2=2, late_vgs=.4).items():
                self.assertAlmostEqual(float(measures[name]), value, delta=.025)


if __name__ == "__main__":
    unittest.main()

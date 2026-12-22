from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import numpy as np

import devices
import loopback
import mains
from contact_phase import filter_samples
from h100_traffic import edges
import run
from transient import binary, cross, simulate


class SolverTests(unittest.TestCase):
    def test_rc_charge_matches_analytic_solution(self):
        net = "Vdc supply 0 1\nR1 supply out 1k\nC1 out 0 1u ic=0\n"
        data = simulate({"unused": 0}, net, ["v(out)", "i(vdc)"], .005, 1e-6)
        t, v = data["time"], data["v(out)"]
        np.testing.assert_allclose(v, 1 - np.exp(-t/.001), atol=2e-5)
        np.testing.assert_allclose(data["i(vdc)"], (v-1)/1000, atol=1e-10)
        edges, up = cross(t, v, 0.5)
        self.assertEqual(up.tolist(), [True])
        self.assertAlmostEqual(edges[0], .001*np.log(2), places=8)

    def test_aborted_retry_cannot_publish(self):
        with TemporaryDirectory() as tmp, patch.object(run, "run_once", return_value={"_aborted": True}):
            path = Path(tmp) / "probe.cir"
            path.write_text(run.OPTS)
            with self.assertRaises(RuntimeError):
                run.run_deck(path)
            self.assertEqual(path.read_text(), run.OPTS)

    def test_no_recovery_edge_is_not_zero_blind_time(self):
        v = run.derive({"body": "t_back_abs"}, {"t_off_abs": .01})
        self.assertNotIn("t_blind", v)

    def test_partial_result_is_not_success(self):
        result = subprocess.CompletedProcess([], 1, stdout="v_min = 3.2", stderr="error")
        with patch.object(subprocess, "run", return_value=result):
            self.assertTrue(run.run_once(Path("missing"))["_aborted"])

    def test_incomplete_device_matrix_is_an_error(self):
        def aborted():
            raise RuntimeError("matrix failed")
        with self.assertRaises(RuntimeError):
            devices.guarded(aborted)

    def test_incomplete_mains_measurement(self):
        trial = mains.Trial("adj_120r", True, 253, 0, 1, 10)
        raw = "".join(f"bus{i} = 2.9\nrx{i} = 0\n" for i in range(len(mains.frame())))
        with self.assertRaisesRegex(ValueError, "rail_recovered"):
            mains.postprocess(trial, subprocess.CompletedProcess([], 0, stdout=raw, stderr=""))

    def test_capture_rejects_five_and_accepts_six_samples(self):
        pulses = np.repeat([True, False, True, False, True], [8, 5, 2, 6, 6])
        np.testing.assert_array_equal(filter_samples(pulses), np.repeat([True, False, True], [20, 6, 1]))

    def test_invalid_trace(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.raw"
            for times in ([0, .1, .05], [0, np.nan], []):
                path.write_bytes(b"Variables:\n0 time time\nBinary:\n" + np.array(times, dtype="=f8").tobytes())
                with self.assertRaises(ValueError):
                    binary(path)

    def test_slow_reference_holds_early_click(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "controller"
            loopback.compile_controller(path)
            raw = np.tile(np.array([5, 900, 1500], dtype=np.uint16), (2100000, 1))
            raw[40000:100000, 0] |= 2
            state = loopback.controller(path, raw.tobytes(), 2000000)
            counts = dict(zip(loopback.COUNTS, state["result"][0], strict=True))
            self.assertGreaterEqual(state["drive"][0][0], 2000000)
            half = [round((at - state["drive"][0][0]) / 417) for at, _ in state["drive"]]
            self.assertEqual(list(zip(half, (up for _, up in state["drive"]))), edges(24, 0x008002))
            self.assertEqual((counts["sent"], counts["dropped"]), (1, 0))


if __name__ == "__main__":
    unittest.main()

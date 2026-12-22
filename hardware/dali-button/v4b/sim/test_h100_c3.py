import unittest

class PrecisionDivider(unittest.TestCase):
    def test_normal_adc_network(self):
        import tx95
        from tx95_adc import INSTALLED
        self.assertEqual(INSTALLED.upper,470000)
        self.assertEqual(INSTALLED.lower,47000)
        self.assertLess(INSTALLED.rth,50000)
        _,body = tx95.fixture((-20,"p3",.8,6.1))
        self.assertIn("R14 store adc 470k",body)
        self.assertIn("R15 adc 0 47k",body)
        self.assertNotIn("Radc store",body)

    def test_acquisition_delay(self):
        from h100_c3 import waits
        self.assertAlmostEqual(waits(1)[1],4)
        self.assertAlmostEqual(waits(10)[0],24.225)
        self.assertAlmostEqual(waits(10)[2],66.4125)

    def test_fitted_values_follow_the_project(self):
        import json
        from pathlib import Path
        project = Path(__file__).resolve().parents[1]
        parts = json.loads((project / "checks/netlist.json").read_text())
        self.assertEqual([(parts[r]["value"], parts[r]["lcsc"]) for r in ("R14","R15","C3","C18")],
                         [("470k","C319591"),("47k","C5122071"),("15n","C501821"),("1n","C14442")])

    def test_short_and_long_delay_against_adverse_thresholds(self):
        from h100_c3 import build, replay, trial
        from pathlib import Path
        from tempfile import TemporaryDirectory
        trials = [trial(n,"independent",0,.009,cold=True) for n in (1,10,15)]
        with TemporaryDirectory() as work:
            binary = Path(work)/"cold"
            build(binary)
            short,medium,long = replay(binary,trials)
        self.assertEqual((short["dropout"],medium["dropout"],long["dropout"]),(1,0,0))
        self.assertGreater(medium["min_store"],4.55)
        self.assertGreater(long["min_store"],4.6)
        self.assertGreater(long["first_3v_ms"],medium["first_3v_ms"])
        self.assertGreater(long["end_rail"],3.)

    def test_delay_tracks_fitted_capacitor(self):
        import json
        import re
        from pathlib import Path
        from h100_c3 import waits
        import tx95
        root = Path(__file__).resolve().parent
        fitted = json.loads((root.parent/"checks/netlist.json").read_text())["C3"]["value"]
        ms = waits(float(fitted.removesuffix("n")))[1]
        self.assertEqual(ms, 60)
        _, circuit = tx95.fixture((-20,"p3",.8,6.1))
        self.assertIn("Cdelay delay 0 {tdelay*250n}", circuit)
        self.assertEqual(float(re.search(r"tdelay=([0-9.]+)m", circuit)[1]),ms)
        seconds = float(re.search(r"run_delay = ([.0-9]+)", (root/"buck_h100.cpp").read_text())[1])
        self.assertAlmostEqual(seconds*1000, ms)

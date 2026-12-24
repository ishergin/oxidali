import json
from pathlib import Path
import unittest

import tx95


class ElectricalCases(unittest.TestCase):
    def test_loaded_deck_uses_fitted_h100_and_empty_tx(self):
        params, body = tx95.fixture((-20, "p3", .8, 6.1))
        self.assertEqual(body.count("Bchg uin chg"), 1)
        self.assertIn("Vharvest", body)
        self.assertIn("9.506", body)
        self.assertIn("Bcpu load 0 V=0.8m", body)
        self.assertIn("R14 store adc 470k", body)
        self.assertEqual(params["vst0"], 6.1)
        self.assertLess(params["iset"], .002)

    def test_minimum_settling_pending_dali_data(self):
        wave = tx95.traffic("p3")
        gaps = [y[0]-x[0] for x,y in zip(wave, wave[1:]) if y[0]-x[0] > 1000]
        self.assertTrue(gaps)
        self.assertTrue(all(16300 <= t <= 17700 for t in gaps))

class AdcWindow(unittest.TestCase):
    def test_high_impedance_and_replacement(self):
        from tx95_adc import INSTALLED, LEGACY
        self.assertGreater(LEGACY.rth,50000)
        self.assertLess(INSTALLED.rth,50000)
        self.assertAlmostEqual(INSTALLED.factor,11)

    def test_real_gate_fails_closed(self):
        from tx95_adc import Gate
        with Gate() as gate:
            self.assertEqual(gate.read(0,0),(0,False))
            self.assertFalse(gate.read(674,1500)[1])
            self.assertTrue(gate.read(678,1500)[1])
            self.assertFalse(gate.read(678,1500,20000)[1])

    def test_storage_cap_retains_charge_on_slow_divider(self):
        from tx95_adc import INSTALLED, LEGACY, residue
        self.assertGreater(residue(LEGACY.rth,1e-9),residue(INSTALLED.rth,1e-9))
        self.assertLess(residue(INSTALLED.rth,1e-9),.003)

class Rearm(unittest.TestCase):
    def test_rearm_only_after_new_conversion(self):
        from arm_h100 import rearm
        points = [(131000,6150,1), (146000,5990,0), (162000,5980,0), (177000,6090,1)]
        self.assertEqual(rearm(points,129000),48000)
        self.assertIsNone(rearm(points[:-1],129000))
        self.assertEqual(rearm(points[:1],129000),0)

class CoupledRecords(unittest.TestCase):
    def test_the_quoted_margins_come_from_one_named_image(self):
        folder = Path(__file__).with_name("c315")
        text = (folder/"README.md").read_text()
        result, normal, low = (json.loads((folder/"arm"/f"{name}.json").read_text()) for name in ("result","normal","low"))
        self.assertEqual(len({r["image_sha256"] for r in (result,normal,low)}),1)
        self.assertEqual({(r["edges"],r["tx_hex"]) for r in (result,normal,low)},{(44,"828002")})
        self.assertIn(f"margin was {result['margin_us']:.2f} µs",text)
        self.assertIn(f"margins were {normal['margin_us']:.2f} and {low['margin_us']:.2f} µs",text)
        self.assertIn(f"{result['rearm_us_from_last_edge']/1000:.2f} ms after the last edge",text)

class ExtraLoad(unittest.TestCase):
    def test_additional_capacitor_leakage_is_opt_in(self):
        import linked_tx as tx
        self.assertEqual(tx.Trial(tx.CORNERS[3],"adj",-20,9.5,5.6).extra_leak_ua,0)

class LoadTrace(unittest.TestCase):
    def test_powered_adc_costs_current_without_dr_read(self):
        from h100_load import HANDLERS
        from tx95_power import estimate
        row = dict.fromkeys(HANDLERS,"0") | dict(foreground="1000",service_irq="500",sampler_irq="500",
                                                adc_powered_ticks="2000",adc_data="0",i2c_data="0")
        self.assertAlmostEqual(estimate(row,4000),.28+.72*.5+.08+.07*.5)
        for name in HANDLERS:
            with self.subTest(name=name), self.assertRaises(ValueError):
                estimate({k: v for k, v in row.items() if k != name},4000)

class Reserve(unittest.TestCase):
    def test_real_alternative_load(self):
        p,body = tx95.fixture((-20,"p3",1.,6.1),legacy=True)
        self.assertIn("R14 store adc 1meg",body)
        self.assertIn("R15 adc 0 100k",body)

    def test_weak_store_probes_enable_not_uvlo(self):
        import tx95_reserve as start
        c=start.at_voltage(5.65,10)
        self.assertEqual(c.mode, "start")
        self.assertEqual(c.vstart, 5.65)
        self.assertAlmostEqual(c.cbulk+c.ccer,87.3e-6)

class SwitchingControls(unittest.TestCase):
    def test_same_supervisor_threshold_for_both_edges(self):
        from tx95_policy import paired
        rise,fall=paired(.5,0)
        self.assertAlmostEqual(rise,5.66667,places=4)
        self.assertAlmostEqual(fall,4.27,places=2)
        self.assertLess(paired(.491,-110e-9)[1],fall)

    def test_initial_write_only_on_fresh_conversion(self):
        from tx95_policy import fixture, virtual_save
        with fixture() as solver:
            case=virtual_save(solver,13.5,6.337)
            self.assertLessEqual(case["writes"],1)
            self.assertFalse(case["committed"])

class Ripple(unittest.TestCase):
    def test_false_permission_changes_with_reference_phase(self):
        import numpy as np
        from tx95_adc import Gate, INSTALLED
        from tx95_ripple import bounds
        with Gate() as meter:
            aligned=bounds(meter,6.337,INSTALLED,np.array([3.30]),np.array([3.30]))
            late=bounds(meter,6.337,INSTALLED,np.array([3.34]),np.array([3.30]))
            self.assertLess(late[0],aligned[0])

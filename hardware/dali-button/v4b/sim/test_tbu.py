import unittest

import numpy as np

import devices
import pulse_review as pr
import tbu_study as tbu


class Protection(unittest.TestCase):
    def test_shunt_precedes_blocker_only_in_coordinated_cases(self):
        for topology in ("down", "mov", "ak"):
            net = tbu.insert(pr.modify(devices.BOARD, "H100"), tbu.Part(topology))
            self.assertIn("Vif tb daf 0", net)
            self.assertIn("Ru rect uin 100", net)
            self.assertIn("C1 rect 0 220p", net)
            self.assertIn("Llead daf" if topology == "down" else "Llead pri", net)

    def test_resets_only_when_drop_stays_low(self):
        for sign in (-1, 1):
            d = tbu.bench(sign, 40)
            self.assertGreater(np.interp(350e-6, d["time"], d["v(offb)"]), .99)
            self.assertLess(d["v(offb)"][-1], .01)

    def test_brief_overcurrent_is_not_automatically_harmless(self):
        self.assertGreater(max(tbu.bench(1, 40)["v(offb)"]), .99)
        self.assertLess(max(tbu.bench(1, 800)["v(offb)"]), .01)

    def test_hot_drop_and_minimum_trigger_move_oppositely(self):
        p = tbu.Part("ak", temp=85)
        self.assertGreater(p.resistance, 10)
        self.assertLess(p.trigger, .5)


def rows(name):
    import csv
    from pathlib import Path

    with (Path(__file__).with_name("tbu")/(name+".csv")).open() as stream:
        return list(csv.DictReader(stream))


class Records(unittest.TestCase):
    def test_tx_peak_excludes_initial_conditions(self):
        setup, on, off = rows("reference")
        self.assertLess(float(setup["time_us"]), 80)
        self.assertGreater(float(setup["peak_a"]), 1)
        self.assertLess(float(on["peak_a"]), .5)
        self.assertLess(float(off["peak_a"]), .5)

    def test_mcu_echo_can_disagree_with_external_line(self):
        cases = rows("critical")
        self.assertEqual(len(cases), 8)
        for case in cases:
            self.assertEqual(case["plan_agrees"], "True")
            self.assertEqual(int(case["rx_errors"]), 0)
            self.assertGreater(int(case["low_errors"]), 0)
            self.assertGreater(int(case["trip_count"]), 0)

    def test_both_eft_polarities_stress_the_blocker_alike(self):
        for name in ("extra", "bounds"):
            data = {(r["temp"], r["lead_nh"], r["shunt_pf"], float(r["volts"]) > 0): float(r["v_tbu"])
                    for r in rows(name) if r["source"] == "eft"}
            self.assertEqual(len(data), 8, name)
            for (*part, positive), volts in data.items():
                with self.subTest(table=name, part=part, positive=positive):
                    self.assertAlmostEqual(volts, data[(*part, not positive)], delta=.1 * volts)

    def test_nominal_tx_is_clean_at_room_temperature(self):
        cases = rows("frame")
        controls = [r for r in cases if int(r["temp"])==25 and float(r["bus"])>=16]
        self.assertEqual(len(controls), 12)
        for case in controls:
            self.assertEqual(int(case["trip_count"]), 0)
            self.assertEqual(case["plan_agrees"], "True")
            self.assertLess(float(case["low_v"]), 4.5)
            self.assertGreater(float(case["margin_us"]), 0)

    def test_primary_ovp_does_not_hide_source_stress(self):
        cases = [r for r in rows("pulse") if abs(float(r["volts"]))==1000 and int(r["ohm"])==2]
        self.assertEqual(len(cases), 18)
        for case in cases:
            if case["topology"]=="ak":
                self.assertLess(float(case["v_tbu"]), 650)
                self.assertGreater(float(case["input_a"]), 150)
                self.assertLess(float(case["load_a"]), 3)
            else:
                self.assertGreater(float(case["v_tbu"]), 650)

    def test_60s_equivalent_model_includes_blocked_and_rearmed_cases(self):
        cases = rows("envelope")
        self.assertEqual(len(cases), 8)
        self.assertTrue(any(float(r["blocked_s"])>59 for r in cases))
        self.assertTrue(any(float(r["blocked_s"])<.01 for r in cases))
        self.assertTrue(all(float(r["final_off"])<.1 for r in cases))

    def test_restart_starts_blocked_and_observes_recovery(self):
        cases = rows("locked")
        self.assertEqual(len(cases), 12)
        self.assertTrue(all(float(r["first_on_us"])>200 for r in cases))
        self.assertTrue(all(r["off_end"]=="False" for r in cases))

    def test_higher_shunt_capacitance_affects_startup(self):
        cases = [r for r in rows("start") if r["topology"]=="ak" and int(r["ramp_us"])==30]
        self.assertEqual(len(cases), 24)
        for case in cases:
            over = float(case["peak_ma"])>3
            self.assertEqual(over, float(case["shunt_pf"])>=500)

    def test_transient_and_batch_share_the_fitted_protection(self):
        import mains

        trial = mains.Trial("adj_120r", False, 230, 180, .1, 16)
        batch = tbu.deck(tbu.Part("ak"), trial)
        self.assertTrue(batch.rstrip().endswith(".end"))
        for line in ("Ru rect uin 100", "Dl chg lnode zcharge", ".model zcharge "):
            self.assertEqual(batch.split(".save ")[0].count(line), 1)

    def test_exported_decks_cover_60_seconds_and_reconnect(self):
        from pathlib import Path

        import mains

        for p,w,v,a,b,d in tbu.long_cases():
            trial = mains.Trial("adj_120r",w,v,a,d,b,load=".60m")
            path = Path(__file__).with_name("tbu")/f"ac{v}.cir"
            net = path.read_text()
            self.assertEqual(net, tbu.timed_deck(p, trial))
            self.assertIn("5.0002m 1 60.005 1", net)
            self.assertIn(".tran 60u 61.015", net)
            self.assertIn("Dl chg lnode zcharge", net.split("\n.end\n")[0])

    def test_steady_state_results_match_solver_controls(self):
        for a,b in zip(rows("short")[:2],rows("controls"),strict=True):
            for key in ("rail_final","tx_low","tx_high","bus_gap"):
                self.assertAlmostEqual(float(a[key]),float(b[key]),delta=.01)
            self.assertEqual(a["rx_errors"],b["rx_errors"])

    def test_fine_entry_preserves_local_protection(self):
        tests = rows("entry")
        self.assertEqual(len(tests),16)
        for case in tests:
            self.assertLessEqual(float(case["max_step_ns"]),1.02*float(case["ns"]))
            self.assertGreater(float(case["u1_v"]),1)
            self.assertLess(float(case["tbu_v"]),650)

    def test_full_ac_run_returns_to_dali(self):
        for label in ("recovery", "recovery253"):
            case, = rows(label)
            self.assertIn("_60s_",case["case"])
            self.assertGreater(float(case["block_in"]),.5)
            self.assertLess(float(case["block_bus"]),.5)
            self.assertLess(float(case["block_tx"]),.5)
            self.assertEqual(int(case["rx_errors"]),0)
            self.assertGreater(float(case["rail_recovered"]),3)
            self.assertLess(float(case["tx_low"]),4.5)
            self.assertGreater(float(case["tx_high"]),9.5)

    def test_charged_store_defers_firmware_transmission(self):
        cases = rows("reserve")
        self.assertEqual(len(cases),4)
        for case in cases:
            large = "176u" in case["case"]
            self.assertEqual(float(case["store_fast"]) >= 21, large)
            self.assertEqual(float(case["store_ready"]) > .95, large)
            self.assertGreater(float(case["allow_late"]),float(case["store_ready"]))
            self.assertEqual(int(case["rx_errors"]),0)

import csv
from itertools import product
from pathlib import Path
import unittest

import devices
import pulse_review as pulse
import r47_faults
import r47_power as power
import r47_protection as protection

HERE = Path(__file__).resolve().parent


def rows(name):
    with (HERE / name).open() as table:
        return list(csv.DictReader(table))


def groups(name, keys):
    data = rows(name)
    indexed = {tuple(r[k] for k in keys): r for r in data}
    if len(indexed) != len(data):
        raise ValueError(f"non-unique {keys} in {name}")
    return indexed


class R47Power(unittest.TestCase):
    def test_default_resistance_reproduces_all_twelve_old_runs(self):
        current = groups("r47/minimum.csv", ("r47", "load_ma", "eff"))
        for original in rows("c315/reserve.csv"):
            row = current["100", original["load_ma"], original["efficiency"]]
            for key in ("store_v", "rail_v"):
                self.assertAlmostEqual(float(row[key]), float(original[key]), places=4)
            self.assertEqual(original["verdict"], row["verdict"])

    def test_sweep_covers_both_parts_and_uses_firmware_gate(self):
        for name, efficiencies in (("minimum", power.EFF), ("query32", (.5, .75, .85))):
            data = rows(f"r47/{name}.csv")
            expected = set(product(power.OHMS, power.reserve.LOADS_MA, efficiencies))
            self.assertEqual(len(data), len(expected))
            for r in data:
                expected.remove((int(r["r47"]), float(r["load_ma"]), float(r["eff"])))
                self.assertEqual(int(r["frames"]), 256 if name == "minimum" else 512)
                verdict = power.reserve.verdict(float(r["store_v"]), float(r["rail_v"]), power.reserve.start_volts())
                self.assertEqual(r["verdict"], verdict)

    def test_iq_is_not_charged_twice(self):
        data = rows("r47/fixed.csv")
        self.assertEqual(len(data), len(list(power.fixed_cases())))
        for r in data:
            pin, pout = float(r["pin_mw"]), float(r["pout_mw"])
            self.assertEqual(float(r["pulses"]), 20)
            self.assertAlmostEqual(float(r["eff"]), pout / pin, places=7)
            self.assertAlmostEqual(float(r["eff_excl_iq"]), pout / (pin - .022 * float(r["vin"])), places=7)
            self.assertLess(float(r["eff_excl_iq"]), 1.)

    def test_replay_carries_recorded_local_edges_and_load(self):
        for profile in power.load.PROFILES:
            source = power.load.read(power.load.DATA / profile)
            series = list(power.wave(profile, 0))
            changed = [t for (t, _, previous, _), (_, _, drive, _) in zip(series, series[1:]) if previous != drive]
            self.assertEqual(len(changed), len(source.drive))
            for edge, (bus, _) in zip(changed, source.drive, strict=True):
                self.assertAlmostEqual(edge, bus - (source.busy.start - 150) * .001)
            self.assertTrue(all(level == .4 for _, level, drive, _ in series if drive))
            self.assertGreater(max(i for *_, i in series), .001)
        data = groups("r47/replay.csv", ("r47", "profile", "extra_ma", "corner"))
        self.assertEqual(len(data), 20)
        for key, baseline in data.items():
            if key[0] == "100":
                candidate = data[("68", *key[1:])]
                self.assertGreater(float(candidate["store_tx"]), float(baseline["store_tx"]))
                self.assertLess(float(candidate["store_tx_min"]), float(candidate["store_tx"]))


class Readme(unittest.TestCase):
    def setUp(self):
        self.text = (HERE / "r47/README.md").read_text()

    def test_replay_numbers_come_from_the_table(self):
        data = [r for r in rows("r47/replay.csv") if r["corner"] == "nominal"]
        for ohms in ("100", "68"):
            plain, extra = ([r for r in data if (r["r47"], r["extra_ma"]) == (ohms, more)] for more in ("0.0", "0.2"))
            at, more = ([float(r["store_tx"]) for r in part] for part in (plain, extra))
            low = min(float(r["store_tx_min"]) for r in plain)
            self.assertIn(f"| {ohms} Ω | {min(at):.3f}–{max(at):.3f} V | {low:.3f} V | {min(more):.3f}–{max(more):.3f} V |", self.text)

    def test_coupling_numbers_come_from_the_table(self):
        data = [r for r in rows("r47/pins.csv") if float(r["step_ns"]) == .05]
        for name, label in (("H100", "100 Ω"), ("H68", "68 Ω"), ("H68soft", "67.32 Ω, soft D10")):
            part = [r for r in data if r["variant"] == name]
            one, five, cross = (max(float(r[key]) for r in part) for key in ("set_out_1pf_v", "set_out_5pf_v", "cross_5pf_ma"))
            self.assertRegex(self.text, rf"\| {label} \| [\d.]+ \| {one:.2f} \| {five:.2f} \| {cross:.2f} \|")

    def test_burst_energies_come_from_the_table(self):
        data = rows("r47/eft.csv")
        clamp, resistor = (max(float(r[key]) for r in data) for key in ("clamp_uj", "ru_uj"))
        self.assertIn(f"{clamp:.3f} and {resistor:.3f} µJ", self.text)


class R47Protection(unittest.TestCase):
    def setUp(self):
        before = pulse.PARTS.copy()
        self.addCleanup(setattr, pulse, "PARTS", before)
        protection.variants()

    def test_only_the_series_resistor_changes_on_the_nominal_circuit(self):
        actual = pulse.modify(devices.BOARD, "H100")
        self.assertEqual(actual, (HERE / "board_h100.inc").read_text())
        self.assertEqual(pulse.modify(devices.BOARD, "H68"), actual.replace("Ru rect uin 100\n", "Ru rect uin 68\n"))

    def test_every_candidate_row_names_its_resistance(self):
        for name in ("cold", "warm", "extra", "surge", "inert", "thermal", "receiver"):
            self.assertEqual({r["r47"] for r in rows(f"r47/hv-{name}.csv")}, {"68"}, name)
        self.assertEqual({r["variant"] for r in rows("r47/tx.csv")}, {"H68"})
        self.assertEqual({r["variant"] for r in rows("r47/hv-pulse.csv")}, {"H68"})

    def test_every_case_has_a_result(self):
        for name, (_, cases) in protection.tasks().items():
            self.assertEqual(len(rows(f"r47/{name}.csv")), len(list(cases)), name)

    def test_current_and_clamp_comparisons_are_paired(self):
        keys = ("source", "temp", "volts", "ohms", "mode", "rf", "mov", "step_ns")
        candidates = groups("r47/surge.csv", keys)
        baseline = [r for r in rows("f1/surge.csv") if r["rf"] == "3.3"]
        self.assertEqual(len(baseline), 24)
        for old in baseline:
            trial = candidates[tuple(old[k] for k in keys)]
            self.assertGreater(float(trial["clamp_a"]), float(old["clamp_a"]))
            self.assertGreater(float(trial["u1_max_v"]), float(old["u1_max_v"]))
            self.assertAlmostEqual(float(trial["f1_peak_a"]), float(old["f1_peak_a"]), delta=.02)

    def test_single_faults_change_the_intended_component(self):
        for case in r47_faults.faults():
            deck, _, resistance = r47_faults.variant(case)
            self.assertIn(f"Ru rect uin {resistance}\n", deck)
            self.assertEqual("Rfail qd src" in deck, case.fault == "Q2_short")
            self.assertEqual("Rfault chg lnode" in deck, case.fault.startswith("D10_"))

    def test_loss_of_the_clamp_is_visible(self):
        for name in ("H100", "H68"):
            data = {r["fault"]: r for r in rows("r47/faults.csv")
                    if r["variant"] == name and r["source"] == "combo" and r["rf"] == "3.3"}
            self.assertLess(float(data["intact"]["u1_max_v"]), 40)
            for fault in ("D10_open", "R47_short"):
                self.assertGreater(float(data[fault]["u1_max_v"]), 40)
            self.assertGreater(float(data["D10_short"]["ru_w"]), float(data["intact"]["ru_w"]))

    def test_pin_model_sweeps_the_cross_pin_clamp(self):
        data = rows("r47/pins.csv")
        for r in data:
            for pf in (0, 1, 5):
                delta = float(r[f"set_out_{pf}pf_v"])
                actual_ma = float(r[f"cross_{pf}pf_ma"])
                self.assertAlmostEqual(actual_ma, max(0., delta - .65))
        self.assertGreater(max(float(r["cross_5pf_ma"]) for r in data), 0.)

    def test_inrush_and_tx_keep_distinct_limits(self):
        self.assertTrue(all(float(r["low_v"]) < 4.5 for r in rows("r47/tx.csv")))
        for r in rows("r47/fine.csv"):
            self.assertEqual(float(r["peak_ma"]) > 3, r["us"] == "10")

    def test_hv_deck_and_power_meter_share_the_selected_resistance(self):
        hv = protection.hv
        case = hv.RECOVERIES[0]
        for r in (68, 100):
            deck, _ = hv.recovery_deck(case, 1, "60u", r47=r)
            self.assertIn(f"Ru rect uin {r}\n", deck)
            self.assertIn(f"v(rect,uin)^2/{r}", deck)
            self.assertIn("Ru rect uin .02\n", hv.fault_board("r47_short", r))
            self.assertIn(f"Ru rect uin {r}\n", hv.fault_board("d10_open", r))

    def test_existing_protection_matrix_is_preserved(self):
        maps = {"cold": "fault", "warm": "fault-warm", "extra": "extra", "inert": "fault-surge-inert",
                "surge": "fault-surge", "thermal": "thermal", "receiver": "receiver", "pulse": "pulse"}
        keys = ("fault", "source", "polarity", "temp", "volts", "ohms", "stop_us", "step_ns", "mode", "rf", "mov")
        for name, original in maps.items():
            a = rows(f"hvcheck-{original}.csv")
            b = rows(f"r47/hv-{name}.csv")
            self.assertEqual([{k: r.get(k) for k in keys} for r in a], [{k: r.get(k) for k in keys} for r in b])

    def test_residual_charge_can_delay_the_first_frame(self):
        data = rows("r47/residual.csv")
        for r in data:
            self.assertLess(float(r["early_s"]), float(r["nominal_s"]))
            self.assertLess(float(r["nominal_s"]), float(r["late_s"]))
            self.assertEqual(float(r["store_950ms_v"]) > 21, float(r["nominal_s"]) > .95)
        self.assertEqual({float(r["nominal_s"]) > .95 for r in data}, {False, True})

    def test_q2_short_reduces_margin_and_depends_on_clamp_model(self):
        data = rows("r47/shorted.csv")
        worst = {row["variant"]: row for row in data if row["step_ns"] == "2"}
        for original, candidate in (("H100", "H68"), ("Hsoft", "H68soft"), ("Hlow", "H68low")):
            self.assertLess(float(worst[original]["u1_max_v"]), float(worst[candidate]["u1_max_v"]))
            self.assertLess(float(worst[original]["clamp_a"]), float(worst[candidate]["clamp_a"]))
        for name in ("H100", "H68"):
            self.assertLess(float(worst[name]["in_out_0pf_v"]), 40.)
        for name in ("Hsoft", "H68soft"):
            self.assertGreater(float(worst[name]["in_out_0pf_v"]), 40.)
            self.assertGreater(float(worst[name]["u1_above_40_ns"]), 100000)

    def test_same_line_trials_on_both_parts(self):
        reference = rows("r47/reference-cold.csv") + rows("r47/reference-warm.csv")
        candidate = rows("r47/recovery.csv") + rows("r47/recovery1.csv")
        self.assertEqual({r["case"] for r in reference}, {r["case"] for r in candidate})
        for row in reference + candidate:
            self.assertEqual(int(row["rx_errors"]), 0)
            self.assertGreater(float(row["rail_recovered"]), 3.)
            self.assertGreater(float(row["gate_recovered"]), 4.5)
            self.assertLess(float(row["tx_low"]), 4.5)

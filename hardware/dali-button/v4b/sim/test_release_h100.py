import subprocess
import sys
import unittest
from pathlib import Path

import inrush_screen
import run
from release_h100 import FIRMWARE

sys.path.insert(0, str(FIRMWARE))


class CurrentBoard(unittest.TestCase):
    def test_firmware_replay_uses_the_fitted_input_circuit(self):
        import spice_replay as replay
        net = replay.deck([], [], 1000, False, False)
        self.assertIn(f'.include "{run.HERE / "board_h100.inc"}"', net)

    def test_h100_input_probe_precedes_series_resistor(self):
        deck = (run.HERE / "board_h100.inc").read_text()
        actual = inrush_screen.protection_model(deck, inrush_screen.PROFILES["upper"])
        self.assertEqual(actual.count("Vharvest rect harvest 0\nRu harvest uin 100"), 1)
        self.assertEqual(actual.count("Bchg uin chg"), 1)
        self.assertEqual(actual.count("Dl chg lnode zcharge"), 1)

    def test_h100_measurement_uses_input_after_r47(self):
        from release_h100 import stage
        from tempfile import TemporaryDirectory
        with TemporaryDirectory() as folder:
            target = stage(Path(folder))
            self.assertEqual((target / "board.inc").read_bytes(), (run.HERE / "board_h100.inc").read_bytes())
            self.assertIn("v_u1_pk max par('v(uin)-v(chg)')", (target / "run.py").read_text())
            self.assertFalse((target / "results.csv").exists())

    def test_a_staged_copy_reads_the_firmware_sources_of_the_repository(self):
        from release_h100 import stage
        from tempfile import TemporaryDirectory
        with TemporaryDirectory() as folder:
            target = stage(Path(folder))
            subprocess.run([sys.executable, "-c", "import tx95_early"], cwd=target, check=True)


class FrameSchedule(unittest.TestCase):
    def test_update_capabilities_use_a_full_forward32_before_the_answer(self):
        from h100_traffic import HALF_US, packets, schedule
        pair = packets("query32", 1)
        self.assertEqual([(f.bits, f.word) for f in pair], [(32, 0x0ffb0500), (8, 1)])
        query, answer = schedule(pair)
        self.assertAlmostEqual(query[1], 66 * HALF_US)
        self.assertAlmostEqual(answer[0] - query[1], 5500)

    def test_unknown_profile_cannot_fall_back_to_minimum_traffic(self):
        from h100_traffic import packets
        with self.assertRaises(ValueError):
            packets("query23", 1)

    def test_settling_is_measured_from_last_rise(self):
        from h100_traffic import edges
        for word, halfbits in ((0xabcdef, 49), (0xabcdee, 50)):
            self.assertEqual(edges(24, word)[-1], (halfbits, 0))

    def test_response_is_eight_bits_only_and_stop_is_included(self):
        from h100_traffic import Frame, schedule
        pair = [Frame(24, 0x012030, 14900), Frame(8, 0xff, 5500), Frame(16, 0x01a0, 13500)]
        entries = list(schedule(pair))
        self.assertEqual([round(y[0]-x[1]) for x, y in zip(entries, entries[1:])], [5500, 13500])
        for gap in (2000, 5500, 9500, 13499):
            with self.assertRaises(ValueError):
                list(schedule([pair[0], Frame(24, 0x123456, gap)]))
        with self.assertRaises(ValueError):
            list(schedule(pair + [Frame(8, 0xff, 10501)]))
        with self.assertRaises(ValueError):
            list(schedule(pair[:2] + [pair[1]]))

    def test_priority_one_is_reserved_for_continuation(self):
        from h100_traffic import Frame, schedule
        with self.assertRaises(ValueError):
            list(schedule([Frame(24, 0, 13500, 1)]))

    def test_priority_windows(self):
        from h100_traffic import Frame, schedule
        initial = Frame(24, 0, 16300, 3, "a")
        for p, lo, hi in ((1,13500,14700),(2,14900,16100),(3,16300,17700),(4,17900,19300),(5,19500,21100)):
            for t in (lo, hi):
                self.assertEqual(len(list(schedule([initial,Frame(24,1,t,p,"a")]))), 2)
            with self.assertRaises(ValueError):
                list(schedule([initial,Frame(24,1,lo-1,p,"a")]))


class CoupledArm(unittest.TestCase):
    def test_input_delay_map_is_causal_and_complete(self):
        from arm_h100 import delays
        self.assertEqual(delays([(100,True),(517,False)],[(129,False),(543,True)]), [29,26])
        for captures in ([(110,False)],[(112,True),(543,False)],[(90,False),(542,True)]):
            with self.assertRaises(ValueError):
                delays([(100,True),(517,False)], captures)

    def test_replay_does_not_accept_seed_without_analog_feedback(self):
        from arm_h100 import converged
        drive = [(94.7,True),(510.2,False)]
        self.assertFalse(converged(None,drive))
        self.assertFalse(converged(drive,[(94.7,True),(521.5,False)]))
        self.assertTrue(converged(drive,drive))

    def test_initialized_board_has_one_clamp_and_real_adc(self):
        from arm_h100 import network
        import loopback
        params,net = network(loopback.Example("nominal"))
        self.assertEqual(net.count("Ru harvest uin 100"), 1)
        self.assertEqual(net.count("Dl chg lnode zcharge"), 1)
        self.assertIn("R14 store adc 470k",net)
        self.assertTrue(params["vst0"] > 6)


class BusLevels(unittest.TestCase):
    def test_finite_slew_preserves_settling_at_eight_volts(self):
        import h100_traffic as h
        import numpy as np
        from transient import cross
        text, _, _ = h.signal("query24", 2, h.HALF_US)
        t, values = np.array(text.split("PWL(")[1].split(")")[0].replace("+"," ").split(),float).reshape(-1,2).T
        times, rise = cross(t*1e6,9.5 - 9.1*values,8)
        gaps=np.diff(times)
        np.testing.assert_allclose(gaps[gaps>2000],[5500,14900,5500],atol=.002)

    def test_addressed_instance_count(self):
        from h100_traffic import packets
        self.assertEqual([f.word for f in packets("query24",1)],[0x0ffe35,4])


class Coverage(unittest.TestCase):
    def test_every_board_position_has_one_model_assignment(self):
        import json
        import release_h100 as r
        parts = json.loads((r.HERE.parent/"checks/netlist.json").read_text())
        modeled = r.positions(parts)
        self.assertEqual({x["ref"] for x in modeled},set(parts))
        self.assertEqual(len(modeled),127)
        self.assertEqual(next(x["resolution"] for x in modeled if x["ref"]=="C30"),"DNP")
        with self.assertRaises(ValueError):
            r.positions(dict(parts,C500=parts["C1"]))

    def test_partial_or_mixed_checks_cannot_pass(self):
        from release_h100 import validate_record
        expected={("base","v_u1_pk",0,40)}
        row = dict(case="base",quantity="v_u1_pk",value="10",min="0",max="40",verdict="ok")
        self.assertEqual(validate_record([row],expected),[])
        both = expected | {("base","v_u1_pk",0,8)}
        second = dict(row,max="8",verdict="FAIL")
        self.assertEqual(validate_record([row,second],both),[second])
        for sample in ([],[row,row],[dict(row,value="nan")],[dict(row,value="43")],[dict(row,max="45")]):
            with self.assertRaises(ValueError):
                validate_record(sample,expected)


class DynamicLoad(unittest.TestCase):
    def test_busy_current_uses_adc_and_bus_activity(self):
        import h100_load as h
        record = h.read()
        self.assertEqual(len(record.drive),44)
        self.assertEqual(sum(int(r["i2c_data"]) for r in record.bins),161)
        light, active = h.series(record,0), h.series(record,.4)
        self.assertLess(max(light),.95)
        self.assertGreater(max(active),1.)
        self.assertEqual(light[950],active[950])

    def test_work_of_the_service_interrupt_draws_current(self):
        import h100_load as h
        row = dict.fromkeys((*h.HANDLERS, "adc_data", "i2c_data", "timer_ms"), "0")
        idle, busy = h.series(h.Recording([row, row | {"service_irq": str(h.CYCLES_MS/2)}], [], [0]), 0)
        self.assertAlmostEqual(busy - idle, .53/2)

    def test_the_recorded_captures_fall_into_the_replayed_traffic(self):
        import h100_load as h
        for folder in (None, h.DATA.parent/"h100/dali-4194304", h.DATA.parent/"h100/dali-3788800"):
            record = h.read(folder)
            for start in map(int, record.frames_ms):
                busy = [ms for ms in range(start-4, start+4) if float(record.bins[ms]["timer_irq"]) > 300]
                with self.subTest(folder=folder, start=start):
                    self.assertAlmostEqual(busy[0], start, delta=1)

    def test_a_record_with_a_gap_or_without_the_observed_window_or_work_is_refused(self):
        import h100_load as h
        from dataclasses import replace
        record = h.read(h.DATA.parent/"h100/dali-4194304")
        times = [str(ms) for ms in range(len(record.bins))]
        self.assertIs(h.verify(record, times), record)
        end = int(record.frames_ms[0]) + h.OBSERVED_MS
        idle = [replace(record, bins=[row | {name: "0"} for row in record.bins])
                for name in ("timer_irq", "wire_service")]
        damaged = {"no time": (record, []), "a gap": (record, times[:500] + times[501:]),
                   "a late start": (record, times[1:]), "cut": (replace(record, bins=record.bins[:end]), times),
                   "no edges": (idle[0], times), "no wire service": (idle[1], times)}
        for name, (broken, stamps) in damaged.items():
            with self.subTest(name=name), self.assertRaises(ValueError):
                h.verify(broken, stamps)

    def test_a_record_without_a_handler_is_refused(self):
        import h100_load as h
        from load_measure import OWNERS
        self.assertEqual(h.HANDLERS, OWNERS)
        whole = dict.fromkeys(h.HANDLERS, "1")
        self.assertEqual(h.cycles(whole), len(h.HANDLERS))
        for name in h.HANDLERS:
            for damaged in ({k: v for k, v in whole.items() if k != name}, whole | {name: ""}):
                with self.subTest(name=name), self.assertRaises(ValueError):
                    h.cycles(damaged)

    def test_power_cannot_be_inferred_after_an_injected_brownout(self):
        import arm_h100 as a
        with self.assertRaises(ValueError):
            a.power_check({"v(rail)": [3.31, 2.97, 3.31]})

class Transaction(unittest.TestCase):
    def test_other_master_cannot_claim_priority_one(self):
        from h100_traffic import Frame, schedule
        start = Frame(24, 0, 16000, 2, "A")
        with self.assertRaises(ValueError):
            list(schedule([start, Frame(24, 0, 13500, 1, "B")]))
        self.assertEqual(len(list(schedule([start, Frame(24, 0, 13500, 1, "A")]))), 2)

    def test_backward_waveform_rejects_extra_edges_or_timing_errors(self):
        import numpy as np
        from h100_reply import decode
        from h100_traffic import edges
        t = np.array([i*417. for i,_ in edges(8,4)])
        self.assertEqual(decode(t)[0], 4)
        with self.assertRaises(ValueError):
            decode(np.insert(t,2,t[1]+10))
        with self.assertRaises(ValueError):
            decode(t*1.25)

class Acceptance(unittest.TestCase):
    def test_loose_transmitter_window_cannot_hide_multimaster_failure(self):
        from h100_reply import strict
        self.assertLess(strict([0, 389, 833]), 0)
        self.assertGreater(strict([0, 415, 1245]), 0)

    def test_nonfinite_sweep_is_never_verified(self):
        from release_h100 import numbers
        with self.assertRaises(ValueError):
            numbers([{"value":"NaN"}],"value")

class LongReplay(unittest.TestCase):
    def test_stream_start_and_query_reply_length(self):
        import h100_stream as s
        frames = s.packets("query24", 2)
        samples = s.encode(frames, 400)
        self.assertEqual(samples[:4000],b"1"*4000)
        self.assertEqual(samples[4000:4400],b"0"*400)
        self.assertEqual(samples[4000+49*400+5500],ord("0"))

class StopCondition(unittest.TestCase):
    def test_truncated_or_disturbed_stop_is_rejected(self):
        from h100_gaps import terminal_idle
        self.assertEqual(terminal_idle([100,510], 100, 1, 2960), 2450)
        with self.assertRaises(ValueError):
            terminal_idle([100,510], 100, 1, 2959)
        with self.assertRaises(ValueError):
            terminal_idle([100,510,2880], 100, 1, 4000)

class BusyStart(unittest.TestCase):
    def test_bus_activity_starts_while_store_is_empty(self):
        from h100_boot import cold
        _, _, deck = cold(("query24", 10, 128, .8))
        self.assertIn("0.0020", deck)
        self.assertIn("1m 10)", deck)
        self.assertIn("when v(rail)=3 rise=1", deck)

class ReturnToBus(unittest.TestCase):
    def test_uses_residual_store_and_the_fitted_clamp(self):
        from h100_discharge import deck
        _, params, model = deck((-20, 88, 100))
        self.assertEqual(params["vst0"], 22.7345)
        self.assertIn("Ru rect uin 100", model)
        self.assertIn("16-v(pa,pb)", model)


class MainsAudit(unittest.TestCase):
    def test_short_or_repeated_exposure_cannot_pass_for_two_conditions(self):
        from release_h100 import recovery_checks, table
        here = Path(__file__).parent
        rows = table(here / "hvcheck-recovery.csv", 2)
        recovery_checks(rows)
        for invalid in (rows[:1], [rows[0], rows[0]], table(here / "hvcheck-recovery-short.csv", 2)):
            with self.assertRaises(ValueError):
                recovery_checks(invalid)

    def test_failed_readback_or_missing_power_observation_rejects_release(self):
        from release_h100 import recovery_checks, table
        rows = table(Path(__file__).with_name("hvcheck-recovery.csv"), 2)
        for key, value in dict(p_q2="nan", late_vgs="", rx_errors="1", rail_recovered="2.9",
                               tx_high="9.49", tx_low="4.51", temp_c="25", mov_v="430").items():
            with self.subTest(field=key), self.assertRaises(ValueError):
                recovery_checks([dict(rows[0], **{key: value}), rows[1]])

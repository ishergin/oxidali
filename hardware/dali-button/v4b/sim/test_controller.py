from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import numpy as np

import sys
import loopback
import scope

sys.path.insert(0, str(loopback.FW))
from emulate import platform_text, speeds, MSI_HZ
from contact_phase import filter_samples
from emulate_tx import SHORT_PRESS, verify_press
import cycle_budget


class ControllerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = TemporaryDirectory()
        cls.binary = Path(cls.folder.name) / "controller"
        loopback.compile_controller(cls.binary)

    @classmethod
    def tearDownClass(cls):
        cls.folder.cleanup()

    def test_partial_sample_is_rejected(self):
        with self.assertRaises(subprocess.CalledProcessError):
            loopback.controller(self.binary, b"\x00" * 5)

    def test_adc_cadence_and_sample_hold(self):
        raw = np.tile(np.array([5, 900, 1500], dtype=np.uint16), (37000, 1))
        raw[3620:3640, 1] = 0
        raw[14300:14700, 1] = 0
        raw[24400:, 2] = 4095
        state = loopback.controller(self.binary, raw.tobytes())
        self.assertEqual(state["adc"], [(3794, 7978), (14761, 0), (25728, 0), (36695, 0)])

    def test_adc_power_cycle(self):
        raw = np.tile(np.array([5, 900, 1500], dtype=np.uint16), (10000, 1))
        raw[3300:4000, 0] = 0
        state = loopback.controller(self.binary, raw.tobytes())
        self.assertEqual(state["adc"], [(7794, 7978)])

    def test_missing_arm_runs(self):
        with TemporaryDirectory() as workspace, patch.object(cycle_budget, "report_trace"):
            (Path(workspace) / "rx-app.trace").touch()
            with self.assertRaisesRegex(SystemExit, "tx-clean"):
                cycle_budget.report(workspace)

    def test_trace_without_bus_activity(self):
        with patch.object(cycle_budget, "measure", return_value=cycle_budget.Measurement()):
            with self.assertRaisesRegex(ValueError, "TIM2"):
                cycle_budget.report_trace(Path("rx-app.trace"), [])

    def test_a_jump_into_another_function_is_rejected(self):
        listing = ("08001000 <one>:\n 8001000: f000 f801     \tbl\t0x8001006 <one+0x6>\n"
                   " 8001004: 4770         \tbx\tlr\n")
        code, symbols = cycle_budget.parse_listing(listing)
        self.assertEqual((symbols, code[0x8001000][1]), ({"one": 0x8001000}, "one"))
        self.assertFalse(cycle_budget.calls(code[0x8001000][0]))
        call = cycle_budget.parse_listing(listing.replace("<one+0x6>", "<two>"))[0][0x8001000][0]
        self.assertTrue(cycle_budget.calls(call))
        with self.assertRaisesRegex(ValueError, "middle of two"):
            cycle_budget.parse_listing(listing.replace("<one+0x6>", "<two+0x6>"))

    def invocations(self, count, gap, cycles):
        start = [cycle_budget.Invocation("timer_irq", cycles, symbols={cycle_budget.COMPARE}, captured=index * gap,
                                         start=index * gap, dated=True) for index in range(count)]
        return [*start, cycle_budget.Invocation("wire_service", cycles, start=count * gap, dated=True)]

    def test_transmit_load_of_a_fragment_counts_the_time_its_queue_covers(self):
        window = cycle_budget.cycles_in(cycle_budget.LOAD_WINDOW_US)
        half = cycle_budget.cycles_in(cycle_budget.TX_HALF_US)
        share, edges = cycle_budget.transmit_load(self.invocations(2, half, 1500))
        self.assertAlmostEqual(share, 3 * 1500 / window)
        self.assertEqual(edges, 2)
        share, _ = cycle_budget.transmit_load(self.invocations(40, half, round(.95 * half)))
        self.assertGreater(share, cycle_budget.LOAD_LIMIT)

    def test_recharge_checks_every_received_frame(self):
        import emulate_tx as tx
        scenario = next(s for s in tx.SCENARIOS if s.name == "busy-recharge")
        counters = scenario.expected + (2, 0x123456, 24)
        history = (2, 0, 0, 0x01A0, 16, 0x123456, 24)
        tx.verify_registers(scenario, counters + history)
        for index in range(len(history)):
            damaged = list(history)
            damaged[index] ^= 1
            with self.subTest(index=index), self.assertRaises(ValueError):
                tx.verify_registers(scenario, counters + tuple(damaged))
        with self.assertRaises(ValueError):
            tx.verify_registers(scenario, counters)

    def test_real_timer_plan(self):
        from tx_timer import compile_plan, schedule, HZ
        import linked_tx

        target = Path(self.folder.name) / "plan"
        compile_plan(target)
        raw = schedule(target, 122)
        self.assertEqual(len(raw), 46)
        cmd = linked_tx.commands(0x008002, 0)
        self.assertLess(max(abs((time - linked_tx.TX) * HZ - tick)
                            for tick, (time, _) in zip(raw, cmd, strict=True)), 25)
        self.assertEqual(schedule(target, 123)[1] - raw[1], 1)
        with self.assertRaises(subprocess.CalledProcessError):
            schedule(target, 300)

    def test_renode_timer_binding(self):
        template = Path(self.folder.name) / "chip.repl"
        speed = speeds(MSI_HZ)[0]
        other = "timer3: Timers.STM32_Timer @ sysbus 0x40000400\n    frequency: 10000000\n"
        clocked = [other.replace("timer3", name).replace("0400", base)
                   for name, base in (("timer2", "0000"), ("timer6", "1000"))]
        template.write_text("".join(clocked) + other)
        scaled = "".join(clocked).replace("10000000", str(speed.timer_hz))
        self.assertEqual(platform_text(template, speed), scaled + other)
        for wrong in (other, clocked[0] + other, clocked[1] + other, "".join(clocked) + clocked[1]):
            template.write_text(wrong)
            with self.assertRaises(ValueError):
                platform_text(template, speed)

    def test_scope_preserves_controller_events(self):
        records = [dict(event=k, time_us=str(t), value=str(v)) for k, t, v in
                   [("boot", 10, 1), ("adc", 3610, 6155), ("capture", 4110, 0), ("adc", 19410, 5980)]]
        samples = scope.register_trace(records, "adc", "STORE", 10, "V")
        self.assertEqual(samples["data"][:10], [0, 0, 3610 * 10**8, 0, 3610 * 10**8, 61550,
                                              19410 * 10**8, 61550, 19410 * 10**8, 59800])
        capture = scope.register_trace(records, "capture", "TIM2", 10000, "bit")
        self.assertEqual(capture["data"][-3], 0)
        self.assertEqual(capture["hi"], 1)

    def test_tim2_filter(self):
        for origin in (0, 271544):
            raw = np.tile(np.array([5, 900, 1500], dtype=np.uint16), (origin + 6000, 1))
            raw[:origin, 0] = 0
            for i in range(48):
                at = origin + 17 + i * 111
                raw[at:at + 15 + i % 16, 0] = 4
                if i % 2:
                    raw[at + 12, 0] = 5
            t = origin + np.floor(np.arange(1, 1500) * 16e6 / 4194304).astype(int)
            levels = filter_samples(raw[t, 0] == 5)
            changed = np.flatnonzero(np.diff(levels)) + 1
            edges = list(zip(t[changed].tolist(), levels[changed].astype(int).tolist()))
            result = loopback.controller(self.binary, raw.tobytes())
            self.assertGreater(len(edges), 30)
            self.assertEqual(result["capture"], edges)

    def test_no_spurious_replay_edge(self):
        levels = [x for bit in "1" + f"{SHORT_PRESS[0]:024b}" for x in (bit == "1", bit == "0")]
        edges = [(i * 417, x) for i, x in enumerate(levels + [False]) if i == 0 or levels[i-1] != x]
        verify_press(edges)
        with self.assertRaises((AssertionError, ValueError)):
            verify_press(edges + [(edges[-1][0] + 417, False)])


if __name__ == "__main__":
    unittest.main()

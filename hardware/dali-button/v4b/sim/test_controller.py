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
        raw[3380:3400, 1] = 0
        raw[14300:14700, 1] = 0
        raw[24400:, 2] = 4095
        state = loopback.controller(self.binary, raw.tobytes())
        self.assertEqual(state["adc"], [(3600, 7978), (14600, 0), (25600, 0), (36600, 0)])

    def test_adc_power_cycle(self):
        raw = np.tile(np.array([5, 900, 1500], dtype=np.uint16), (10000, 1))
        raw[3300:4000, 0] = 0
        state = loopback.controller(self.binary, raw.tobytes())
        self.assertEqual(state["adc"], [(7600, 7978)])

    def test_missing_arm_runs(self):
        with TemporaryDirectory() as workspace, patch.object(cycle_budget, "report_trace"):
            (Path(workspace) / "rx-app.trace").touch()
            with self.assertRaisesRegex(SystemExit, "tx-clean"):
                cycle_budget.report(workspace)

    def test_trace_without_bus_activity(self):
        with patch.object(cycle_budget, "measure", return_value=cycle_budget.Measurement()):
            with self.assertRaisesRegex(ValueError, "TIM2"):
                cycle_budget.report_trace(Path("rx-app.trace"), [])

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
        template.write_text(other)
        with self.assertRaises(ValueError):
            platform_text(template, speed)
        timer = other.replace("timer3", "timer2").replace("0400", "0000")
        template.write_text(timer + other)
        self.assertEqual(platform_text(template, speed), timer.replace("10000000", str(speed.timer_hz)) + other)
        template.write_text(timer + timer)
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

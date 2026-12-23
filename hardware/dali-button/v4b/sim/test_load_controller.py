from pathlib import Path
import re
import sys
from tempfile import TemporaryDirectory
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "firmware"))

from emulate import MSI_HZ, speeds
from load_emulate import TEST_FRAMES, after_provision, fixture_platform, stimulus, supply, validate, validate_clock, verify_supply
from load_measure import Timeline, breaches, reduce_bins, capture_latency


class LoadControllerTests(unittest.TestCase):
    def setUp(self):
        self.speed = speeds(MSI_HZ)[0]
        n = len(TEST_FRAMES)
        self.state = (1, 0, 0, 0, n, *TEST_FRAMES[-1], n, 0, 0,
                      *(word for frame in TEST_FRAMES for word in frame),
                      0, 8192, 7978, 1, 800, 1, 2, 154, 27, 0, 161, 59, 48, 100,
                      0x1300, 0xD000, 0x1000, 0x300, 0, 8, 0)

    def test_production_coverage_oracle(self):
        self.assertEqual(validate(self.state, self.speed), (0, 8192, 7978, 1, 800, 1, 2))
        for index in (0, 4, 7, 9, 11, 17, 18, 19, 22, 25, 28, 29):
            invalid = list(self.state)
            invalid[index] = 999
            with self.subTest(index=index), self.assertRaises(ValueError):
                validate(tuple(invalid), self.speed)

        for index in (20, 23, 24, 26, 27):
            missing = list(self.state)
            missing[index] = 0
            with self.subTest(index=index), self.assertRaises(ValueError):
                validate(tuple(missing), self.speed)

    def test_only_the_filtered_echo_drives_the_receive_capture(self):
        chip = ("timer2: Timers.STM32_Timer @ sysbus 0x40000000\n    frequency: 10000000\n"
                "timer6: Timers.STM32_Timer @ sysbus 0x40001000\n    frequency: 10000000\n"
                "gpioPortA:\n    0 -> timer2@00\n    1 -> timer2@01\n")
        with TemporaryDirectory() as folder:
            template = Path(folder) / "chip.repl"
            template.write_text(chip)
            text = fixture_platform(template, self.speed)
            self.assertEqual(re.findall(r"(\w+) -> timer2@0?0\b", text), ["Capture"])
            template.write_text(chip.replace("    0 -> timer2@00\n", ""))
            with self.assertRaises(ValueError):
                fixture_platform(template, self.speed)

    def test_separate_provisioning_must_finish_before_the_first_button(self):
        self.assertEqual(after_provision((1, 2, 48, *self.state)), self.state)
        for invalid in ((0, 2, 48), (1, 8, 0), (1, 2, 0)):
            with self.assertRaises(ValueError):
                after_provision((*invalid, *self.state))

    def test_dali_only_rejects_unrequested_tag_activity(self):
        plain = list(self.state)
        for i in (21,22,26,27,28):
            plain[i] = 0
        self.assertEqual(validate(tuple(plain), self.speed, False)[-2:], (0,0))
        for i in (21,22,26,27,28):
            plain[i] = 1
            with self.assertRaises(ValueError):
                validate(tuple(plain), self.speed, False)
            plain[i] = 0

    def test_clock_range_and_ready_flags_are_required(self):
        clock = self.state[-7:]
        validate_clock(clock)
        for index, value in ((0, 0x1100), (1, 0xb000), (2, 0x1800), (3, 0x100),
                             (4, 0x80), (5, 0x10), (6, 1)):
            bad = list(clock)
            bad[index] = value
            with self.subTest(index=index), self.assertRaises(ValueError):
                validate_clock(bad)

    def test_reference_and_adc_are_counted_in_timeline_across_wrap(self):
        t = Timeline()
        t.counts["timer_irq"] = 50000
        t.record([("Read", 0x40000024, 65000)])
        t.counts["timer_irq"] = 200
        t.counts["reference_irq"] = 60
        t.counts["foreground"] = 180
        t.record([("Read", 0x40010834, 1000), ("Read", 0x40012440, 900)])
        t.record([("Read", 0x40000024, 500)])
        bins = reduce_bins(t.intervals, MSI_HZ)
        self.assertEqual(sum(v["timer_irq"] for v in bins.values()), 200)
        self.assertEqual(sum(v["reference_irq"] for v in bins.values()), 60)
        self.assertEqual(sum(v["adc_data"] for v in bins.values()), 1)
        self.assertEqual(sum(v["reference_capture"] for v in bins.values()), 1)

    def test_latency_hooks_require_every_trace_read(self):
        timeline = Timeline()
        timeline.capture_values = [65530, 700]
        self.assertEqual(capture_latency(timeline, [6, 712], 4000000), [3, 3])
        with self.assertRaises(ValueError):
            capture_latency(timeline, [6], 4000000)
        with self.assertRaises(ValueError):
            capture_latency(timeline, [6, 2700], 4000000)

    def log(self, stamps, gates=(0, 1, 1)):
        return "".join([f"ADCREAD {at:.9f}\n" for at in stamps] + [f"PERMIT 0.100000000 {gate}\n" for gate in gates])

    def test_every_run_needs_fresh_samples_and_an_open_gate(self):
        fresh = (0, .0002, .008, .0082)
        gap, closures = supply(self.log(fresh), 2)
        self.assertAlmostEqual(gap, 16)
        self.assertEqual(closures, 0)
        self.assertEqual(supply(self.log((*fresh, .016)), 2), (gap, closures))
        verify_supply(self.log(fresh), 2)
        for log in (self.log((0, .0002, .011, .0112)), self.log((0, .0002, .0082, .016, .0162)), self.log(fresh, (0, 1, 0, 1)), self.log(fresh, (0, 0)),
                    self.log(fresh, ()), self.log(fresh[:3]), self.log(())):
            with self.assertRaises(ValueError):
                verify_supply(log, 2)

    def test_the_traffic_phase_moves_the_bus_and_not_the_reference_fault(self):
        def timeline(phase_s):
            now, found = 0., {}
            for line in stimulus(self.speed, phase_s):
                if match := re.fullmatch(r'emulation RunFor "(.+)"', line):
                    now += float(match[1]) * self.speed.dilation
                else:
                    found[line] = now
            return found

        still, moved = timeline(0.), timeline(.02)
        self.assertEqual(still.keys(), moved.keys())
        self.assertEqual(len(still), 7)
        for line, at in still.items():
            self.assertAlmostEqual(moved[line] - at, 0. if "ClockSpan" in line else .02, places=6)

    def test_each_limit_of_a_run_is_enforced(self):
        good = dict(tim2_response_cycles=766, tim2_response_limit_cycles=1238, adc_exact_pair_gap_ms=12.9,
                    gate_closures=0, adc_freshness_ok=True, transmit_load=.6, receive_load=.8)
        self.assertEqual(breaches(good), [])
        for name, value in (("tim2_response_cycles", 1238), ("adc_freshness_ok", False), ("transmit_load", .91),
                            ("receive_load", .91)):
            with self.subTest(name=name):
                self.assertEqual(len(breaches(good | {name: value})), 1)


if __name__ == "__main__":
    unittest.main()

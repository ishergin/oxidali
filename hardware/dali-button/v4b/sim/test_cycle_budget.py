from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "firmware"))

import cycle_budget


class CycleBudgetTests(unittest.TestCase):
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

    def test_receive_load_counts_only_the_work_between_the_first_and_the_last_edge(self):
        half = cycle_budget.cycles_in(cycle_budget.RX_HALF_MIN_US)
        edges = [cycle_budget.Invocation("timer_irq", 100, captured=index * half, start=index * half, dated=True)
                 for index in range(1, 6)]
        before = cycle_budget.Invocation("wire_service", half, start=half // 2, dated=True)
        after = cycle_budget.Invocation("wire_service", 1000, start=5 * half - 300, dated=True)
        share, count = cycle_budget.receive_load([edges[0], before, *edges[1:], after])
        self.assertAlmostEqual(share, (4 * 100 + half // 2 + 300) / (4 * half), delta=1e-3)
        self.assertEqual(count, 5)

    def test_an_image_without_a_handler_is_refused(self):
        symbols = {name: index for index, name in enumerate(cycle_budget.HANDLERS)}
        with TemporaryDirectory() as folder:
            trace = Path(folder) / "empty.trace"
            trace.touch()
            with patch.object(cycle_budget, "disassemble", return_value=({}, symbols)):
                self.assertEqual(cycle_budget.measure(trace, trace).invocations, [])
            for name in cycle_budget.HANDLERS:
                left = {k: v for k, v in symbols.items() if k != name}
                with self.subTest(name=name), patch.object(cycle_budget, "disassemble", return_value=({}, left)):
                    with self.assertRaisesRegex(ValueError, name):
                        cycle_budget.measure(trace, trace)

    def masked_sections(self, *listing):
        mask = cycle_budget.Mask()
        instructions = [cycle_budget.Instruction(2, *line.split(" ", 1)) for line in listing]
        return [mask.step(instruction, 10) for instruction in instructions]

    def test_a_nested_mask_does_not_end_the_section_around_it(self):
        alone = ("mrs r0, primask", "cpsid i", "ldr r1, [r2]", "msr primask, r0")
        self.assertEqual(self.masked_sections(*alone), [0, 0, 0, 30])
        self.assertEqual(self.masked_sections("cpsid i", *alone, "cpsie i"), [0, 0, 0, 0, 0, 60])
        inner = ("mrs r0, primask", "cpsid i", *alone, "msr primask, r0")
        self.assertEqual(self.masked_sections(*inner)[-1], 60)


if __name__ == "__main__":
    unittest.main()

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import verify_log_targets as gate

LEVELS = {"one::told": {"info"}, "one::quiet": {"info"}, "one::debugging": {"debug"}}


class LogTargetsTest(unittest.TestCase):
    def test_a_file_is_named_as_the_compiler_names_its_module(self):
        for inside, module in (("lib.rs", "a_b"), ("log/mod.rs", "a_b::log"), ("log/line.rs", "a_b::log::line")):
            self.assertEqual(gate.module_path("a-b", Path(inside)), module)

    def test_every_informing_module_is_in_exactly_one_list(self):
        self.assertEqual(gate.problems(LEVELS, ["one::told", "one::debugging"], ["one::quiet"]), [])
        self.assertIn("one::quiet logs at info", gate.problems(LEVELS, ["one::told"], [])[0])
        self.assertIn("both", gate.problems(LEVELS, ["one::told", "one::quiet"], ["one::quiet"])[0])

    def test_a_name_without_a_logging_module_is_dropped(self):
        listed = ["one::told", "one::quiet", "one::gone"]
        self.assertIn("one::gone logs nothing below a warning", gate.problems(LEVELS, listed, [])[0])
        self.assertIn("one::debugging logs nothing at info", gate.problems(LEVELS, listed[:2], ["one::debugging"])[0])


if __name__ == "__main__":
    unittest.main()

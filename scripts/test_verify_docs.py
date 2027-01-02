import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import verify_docs as docs

TARGET = "# A title\n\n## Off the HTTP task — `GET /x`\n\n## Twice\n\n## Twice\n\n```\n## Fenced\n```\n"
KNOWN = "a_test_that_still_exists"


def link_errors(source):
    with tempfile.TemporaryDirectory() as root:
        Path(root, "target.md").write_text(TARGET, encoding="utf-8")
        Path(root, "source.md").write_text(source, encoding="utf-8")
        errors = []
        with mock.patch.object(docs, "ROOT", Path(root)):
            docs.check_links("source.md", source, errors)
        return errors


def name_errors(source):
    errors = []
    docs.check_test_names("source.md", source, {KNOWN}, errors)
    return errors


class Anchors(unittest.TestCase):
    def test_a_heading_of_the_target_resolves(self):
        self.assertEqual(link_errors("[a](target.md#off-the-http-task--get-x) [b](target.md#twice-1)"), [])

    def test_an_anchor_that_is_no_heading_fails(self):
        self.assertEqual(len(link_errors("[a](target.md#on-the-http-task)")), 1)

    def test_a_heading_inside_a_fence_is_none(self):
        self.assertEqual(len(link_errors("[a](target.md#fenced)")), 1)

    def test_an_anchor_of_the_same_document_is_checked(self):
        self.assertEqual(link_errors("# Here\n\n[a](#here)"), [])
        self.assertEqual(len(link_errors("# Here\n\n[a](#there)")), 1)


class CitedTests(unittest.TestCase):
    def test_a_name_the_code_spells_passes(self):
        self.assertEqual(name_errors(f"`{KNOWN}` and `a/file.rs::{KNOWN}`"), [])

    def test_a_long_name_the_code_lacks_fails(self):
        self.assertEqual(len(name_errors("`a_test_that_was_renamed`")), 1)
        self.assertEqual(len(name_errors("`module::a_test_that_was_renamed`")), 1)

    def test_a_short_name_and_an_esp_idf_symbol_are_not_tests(self):
        self.assertEqual(name_errors("`four_words_only_here` `httpd_ws_send_frame_async`"), [])


if __name__ == "__main__":
    unittest.main()

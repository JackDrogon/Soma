import contextlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
import time
import unittest
from unittest import mock

import check

TMP_ROOT = Path(__file__).resolve().parents[2] / "_ref/tmp"


class NormalizationTests(unittest.TestCase):
    def test_locations_do_not_change_finding_identity(self):
        samples = {
            "mod-tests-last": "src/a.rs:{line}: `mod tests` followed by production code (line {next})\n",
            "cfg-test-on-mod-only": "src/a.rs\t{line}\titem\tfn helper() {{}}\n",
            "no-for-test-names": "src/a.rs:{line}:{column}: foo_for_test\n",
            "test-backdoors": "src/a.rs:{line}: impl: mod tests: impl Example\n",
            "prefixed-free-fns": "src/a.rs\t{line}\tpane_example\tPane\tpub\t2\tcross\n",
            "dead-fns": "src/a.rs:{line} helper\n",
            "path-attributes": 'src/a.rs:{line}: #[path = "x.rs"]\n',
        }
        for rule, sample in samples.items():
            with self.subTest(rule=rule):
                first = check.normalize(rule, sample.format(line=12, column=3, next=19))
                second = check.normalize(rule, sample.format(line=300, column=20, next=900))
                self.assertEqual(first, second)
                self.assertEqual(len(first), 1)
                self.assertTrue(next(iter(first)).startswith("src/a.rs\t"))

    def test_typos_drop_line_and_byte_offsets(self):
        record = {"type": "typo", "path": "./src/a.rs", "line_num": 12,
                  "byte_offset": 3, "typo": "word", "corrections": ["words"]}
        first = check.normalize("typos", json.dumps(record))
        record.update(line_num=300, byte_offset=20)
        self.assertEqual(first, check.normalize("typos", json.dumps(record)))
        self.assertEqual(first, {"src/a.rs\tword"})

    def test_only_non_module_cfg_and_cross_prefix_rows_are_findings(self):
        self.assertEqual(check.normalize("cfg-test-on-mod-only", (
            "src/a.rs\t1\tmodule\tmod tests {\n"
            "src/a.rs\t2\tinline\tfield: 1,\n"
        )), {"src/a.rs\tinline\tfield: 1,"})
        self.assertEqual(check.normalize("prefixed-free-fns", (
            "src/a.rs\t1\tpane_example\tPane\tprivate\t0\tprivate\n"
            "src/a.rs\t2\tpane_exec\tPane\tpub\t1\tcallback\n"
            "src/a.rs\t3\tpane_other\tPane\tpub\t1\tcross\n"
        )), {"src/a.rs\tpane_other\tPane\tpub\t1\tcross"})

    def test_unsafe_counts_preserve_categories_and_paths(self):
        output = (
            "    2  production\n    1  test\n    3  lint-attr\n"
            "    0  comment\n    0  other\n    6  total (= rg unsafe src | wc -l)\n"
            "--- production lines by file (top 100)\n    2  app/a.rs\n"
            "--- test lines by file (top 100)\n    1  app/a.rs\n"
        )
        self.assertEqual(check.normalize("unsafe-allowlist", output), {
            "production\tsrc/app/a.rs\t2", "test\tsrc/app/a.rs\t1",
        })
        with self.assertRaisesRegex(ValueError, "incomplete"):
            check.normalize("unsafe-allowlist", output.replace("    2  app/a.rs\n", ""))


class RatchetTests(unittest.TestCase):
    def test_new_finding_fails(self):
        new, stale = check.ratchet("dead-fns", {"src/a.rs\thelper"}, set())
        self.assertEqual(new, {"src/a.rs\thelper"})
        self.assertFalse(stale)

    def test_stale_allowance_passes(self):
        new, stale = check.ratchet("dead-fns", set(), {"src/a.rs\thelper"})
        self.assertFalse(new)
        self.assertEqual(stale, {"src/a.rs\thelper"})

    def test_comments_and_blank_lines_are_ignored(self):
        self.assertEqual(check.known_entries(
            "# reason\n\n  # another reason\nsrc/a.rs\thelper\n\n"
        ), {"src/a.rs\thelper"})

    def test_unsafe_count_rise_and_new_file_fail(self):
        allowed = {"production\tsrc/a.rs\t2"}
        new, stale = check.ratchet("unsafe-allowlist", {
            "production\tsrc/a.rs\t3", "test\tsrc/new.rs\t1",
        }, allowed)
        self.assertEqual(new, {"production\tsrc/a.rs\t3", "test\tsrc/new.rs\t1"})
        self.assertFalse(stale)

    def test_unsafe_drop_and_disappeared_file_are_stale(self):
        allowed = {"production\tsrc/a.rs\t2", "test\tsrc/a.rs\t1"}
        new, stale = check.ratchet("unsafe-allowlist", {"production\tsrc/a.rs\t1"}, allowed)
        self.assertFalse(new)
        self.assertEqual(stale, allowed)


class RunnerTests(unittest.TestCase):
    def setUp(self):
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        self.work = tempfile.TemporaryDirectory(prefix="soma-source-unit-", dir=TMP_ROOT)
        self.addCleanup(self.work.cleanup)
        self.root = Path(self.work.name)
        (self.root / "src").mkdir()
        self.source = self.root / "runner"
        (self.source / "known").mkdir(parents=True)
        self.patch = mock.patch.object(check, "SOURCE", self.source)
        self.patch.start()
        self.addCleanup(self.patch.stop)

    def run_rule(self, output=b"", returncode=0, known="", stderr=b"", error=None):
        (self.source / "known/dead-fns.txt").write_text(known)
        run = self.root / "evidence"
        run.mkdir()
        completed = subprocess.CompletedProcess(["scanner"], returncode, output, stderr)
        with mock.patch.object(check.subprocess, "run", return_value=completed, side_effect=error) as scan:
            result = check.check_rule(self.root, run, "dead-fns", time.monotonic() + 115)
        self.assertLessEqual(scan.call_args.kwargs["timeout"], 60)
        self.assertEqual(scan.call_args.kwargs["cwd"], self.root)
        return result, run

    def test_rule_fail_writes_new_and_raw_log(self):
        result, run = self.run_rule(b"src/a.rs:12 helper\n", stderr=b"TRACE done\n")
        self.assertEqual(result, ("FAIL", 1, 1, 0))
        self.assertEqual((run / "dead-fns.new").read_text(), "src/a.rs\thelper\n")
        self.assertEqual((run / "dead-fns.found").read_bytes(), (run / "dead-fns.new").read_bytes())
        self.assertEqual((run / "dead-fns.log").read_bytes(), b"src/a.rs:12 helper\nTRACE done\n")

    def test_rule_stale_passes_and_is_reported_in_log(self):
        result, run = self.run_rule(known="# reason\nsrc/a.rs\thelper\n")
        self.assertEqual(result, ("PASS", 0, 0, 1))
        self.assertIn("STALE", (run / "dead-fns.log").read_text())
        self.assertFalse((run / "dead-fns.new").exists())

    def test_scanner_crash_is_error(self):
        result, run = self.run_rule(returncode=1, stderr=b"Traceback (most recent call last):\n")
        self.assertEqual(result, ("ERROR", 0, 0, 0))
        self.assertIn("scanner exit 1", (run / "dead-fns.log").read_text())

    def test_scanner_timeout_preserves_partial_output(self):
        error = subprocess.TimeoutExpired(["scanner"], 60, output=b"partial\n", stderr=b"trace\n")
        result, run = self.run_rule(error=error)
        self.assertEqual(result, ("ERROR", 0, 0, 0))
        self.assertIn("partial\ntrace\n", (run / "dead-fns.log").read_text())

    def test_missing_typos_is_error_not_a_clean_scan(self):
        with mock.patch.object(check.shutil, "which", return_value=None), \
                mock.patch.object(check.Path, "home", return_value=self.root):
            with self.assertRaisesRegex(FileNotFoundError, "typos missing"):
                check.scanner_command("typos")

    def test_run_root_is_fresh_absolute_and_contained(self):
        run = check.new_run(self.root, None)
        self.assertRegex(run.name, r"^soma-source-[a-f0-9]{8}$")
        self.assertEqual(run.parent, self.root / "_ref/tmp")
        for requested in (str(run), "relative", str(self.root / "outside")):
            with self.subTest(requested=requested), self.assertRaises(ValueError):
                check.new_run(self.root, requested)
        nested = run / "child"
        self.assertEqual(check.new_run(self.root, str(nested)), nested)
        link = run / "escape"
        link.symlink_to(self.root, target_is_directory=True)
        with self.assertRaises(ValueError):
            check.new_run(self.root, str(link / "child"))

    def test_builtin_rules_read_only_the_fixture(self):
        fixture = self.root / "src/a.rs"
        fixture.write_text('#[path = "x.rs"]\nfn foo_for_test() {}\nfn _for_test() {}\n')
        deadline = time.monotonic() + 5
        self.assertEqual(check.normalize("no-for-test-names", check.scan_source(
            self.root, "no-for-test-names", deadline
        )), {"src/a.rs\tfoo_for_test", "src/a.rs\t_for_test"})
        self.assertEqual(check.normalize("path-attributes", check.scan_source(
            self.root, "path-attributes", deadline
        )), {'src/a.rs\t#[path = "x.rs"]'})

    def test_error_deps_flags_paths_outside_the_kernel(self):
        (self.root / "Cargo.toml").write_text(
            '[dependencies]\nbstr = "1"\nxerror = "1"\nnix = "0.31"\nunicode-width = "0.2"\n'
        )
        (self.root / "src/error.rs").write_text(
            "use std::{fmt, io};\nuse bstr::BString;\nuse crate::platform::bytes::ByteWriter;\n"
            "type E = xerror::Error<crate::error::Code>;\n// crate::mux::Pane in a comment\n"
            "use crate::mux::Pane;\nuse crate::{platform::bytes::ByteWriter};\nuse regex::bytes::Regex;\n"
            "fn f() { nix::unistd::getpid(); unicode_width::UnicodeWidthChar::width('a'); }\n"
            "mod tests { use super::*; }\n"
        )
        self.assertEqual(check.normalize("error-deps", check.scan_error_deps(self.root)), {
            "src/error.rs\tcrate::mux::Pane", "src/error.rs\tcrate::{", "src/error.rs\tuse regex",
            "src/error.rs\tnix::", "src/error.rs\tunicode_width::",
        })

    def test_stringly_errors_skip_test_modules(self):
        (self.root / "src/a.rs").write_text(
            "fn a() -> Result<(), BString> {}\nfn b() -> Result<u8, ()> {}\n"
            "fn c() -> std::result::Result<u8, &'static str> {}\n"
            "fn d() -> Result<u8, Error> {}  // Result<u8, String>\n"
            "#[cfg(test)]\nmod tests {\n    fn t() -> Result<u8, String> {}\n}\n"
            "fn e() -> Result<Vec<u8>, Vec<u8>> {}\n"
        )
        found = check.normalize("stringly-errors", check.scan_stringly_errors(self.root, time.monotonic() + 5))
        self.assertEqual(found, {
            "src/a.rs\tResult<_, BString>", "src/a.rs\tResult<_, ()>", "src/a.rs\tResult<_, &'static str>",
            "src/a.rs\tResult<_, Vec<u8>>",
        })

    def test_result_exit_codes_and_error_precedence(self):
        for statuses, expected in ((["PASS", "PASS"], 0), (["PASS", "FAIL"], 1), (["FAIL", "ERROR"], 2)):
            with self.subTest(statuses=statuses), \
                    mock.patch.object(check.sys, "argv", ["check.py", "--only", "dead-fns,typos"]), \
                    mock.patch.object(check, "new_run", return_value=self.root), \
                    mock.patch.object(check, "check_rule", side_effect=[(s, 0, 0, 0) for s in statuses]), \
                    contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertEqual(check.main(), expected)
                self.assertEqual(len(output.getvalue().splitlines()), 3)
                self.assertIn(f"RESULT {('PASS', 'FAIL', 'ERROR')[expected]} rules=2", output.getvalue())


if __name__ == "__main__":
    unittest.main()

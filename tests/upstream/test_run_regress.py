import pathlib
import shutil
import subprocess
import tempfile
import unittest


ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNNER = ROOT / "tests/upstream/run-regress.sh"
OLD_SOURCE = ROOT / "_ref/progress/tmux-rust-port/tmp/20260912T041457Z/tmux-source"
NEW_SOURCE = ROOT / "_ref/progress/upstream-sync/tmux-source-95c1c3d7"
TMP_ROOT = ROOT / "_ref/tmp"


class RunRegressTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="upstream-runner-tests-", dir=TMP_ROOT)
        self.addCleanup(temporary.cleanup)
        self.work = pathlib.Path(temporary.name)

    def list_cases(self, source):
        return subprocess.run(
            ["bash", str(RUNNER), "--source", str(source), "--binary", "/bin/true",
             "--run-root", str(self.work / "run"), "--list"],
            capture_output=True, text=True, timeout=5, check=False,
        )

    def copy_source(self, source):
        copied = self.work / "source"
        shutil.copytree(source / "regress", copied / "regress")
        (copied / "regress").chmod(0o755)
        shutil.copyfile(source / "tmux.c", copied / "tmux.c")
        if (source / "tmux-protocol.h").exists():
            shutil.copyfile(source / "tmux-protocol.h", copied / "tmux-protocol.h")
        return copied

    def test_old_suite_keeps_the_original_manifest_and_151_cases(self):
        result = self.list_cases(OLD_SOURCE)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(result.stdout.splitlines()), 151)
        self.assertIn("screen-redraw-popups.sh", result.stdout.splitlines())
        self.assertIn("manifest=" + str(ROOT / "tests/upstream/tmux-regress.sha256"),
                      (self.work / "run/trace.log").read_text())

    def test_new_suite_selects_the_target_manifest_and_216_cases(self):
        result = self.list_cases(NEW_SOURCE)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(result.stdout.splitlines()), 216)
        self.assertNotIn("screen-redraw-popups.sh", result.stdout.splitlines())
        self.assertIn("manifest=" + str(ROOT / "tests/upstream/tmux-regress-95c1c3d7.sha256"),
                      (self.work / "run/trace.log").read_text())

    def test_modified_regress_content_is_rejected_even_with_matching_counts(self):
        source = self.copy_source(NEW_SOURCE)
        target = source / "regress/tty-keys.sh"
        target.chmod(0o644)
        target.write_bytes(target.read_bytes() + b"# changed\n")
        result = self.list_cases(source)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("source input validation failed", result.stderr)
        self.assertFalse((self.work / "run/inputs").exists())

    def test_modified_tmux_c_is_rejected(self):
        source = self.copy_source(NEW_SOURCE)
        target = source / "tmux.c"
        target.write_bytes(target.read_bytes() + b"/* changed */\n")
        result = self.list_cases(source)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("source input validation failed", result.stderr)

    def test_missing_case_is_rejected_before_inputs_are_prepared(self):
        source = self.copy_source(NEW_SOURCE)
        (source / "regress/tty-keys.sh").unlink()
        result = self.list_cases(source)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("source inventory", result.stderr)
        self.assertFalse((self.work / "run").exists())

    def test_missing_protocol_header_is_rejected_before_inputs_are_prepared(self):
        source = self.copy_source(NEW_SOURCE)
        (source / "tmux-protocol.h").unlink()
        result = self.list_cases(source)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("missing required tmux-protocol.h", result.stderr)
        self.assertFalse((self.work / "run").exists())

    def test_modified_protocol_header_is_rejected(self):
        source = self.copy_source(NEW_SOURCE)
        target = source / "tmux-protocol.h"
        target.write_bytes(target.read_bytes() + b"/* changed */\n")
        result = self.list_cases(source)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("source input validation failed", result.stderr)

    def test_mixed_source_identities_are_rejected(self):
        source = self.copy_source(NEW_SOURCE)
        shutil.copyfile(OLD_SOURCE / "tmux.c", source / "tmux.c")
        result = self.list_cases(source)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("source inventory", result.stderr)


if __name__ == "__main__":
    unittest.main()

"""prune-target.py against small fake target directories; `du -sB1` is the size oracle."""

import fcntl
import json
import os
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT = REPO_ROOT / "tests/lib/prune-target.py"
OUTPUT_ROOT = REPO_ROOT / "_ref/tmp"
BLOCK = 64 * 1024
HOUR = 3600


class PruneTargetTest(unittest.TestCase):
    def setUp(self):
        OUTPUT_ROOT.mkdir(parents=True, exist_ok=True)
        self.target = Path(tempfile.mkdtemp(prefix="prune-target-test-", dir=OUTPUT_ROOT))
        self.addCleanup(shutil.rmtree, self.target)
        (self.target / ".rustc_info.json").write_text("{}\n")

    def profile(self, relative="debug"):
        profile = self.target / relative
        profile.mkdir(parents=True)
        for name in (".cargo-lock", ".cargo-build-lock"):
            (profile / name).touch()
        return profile

    def unit(self, path, age_hours, size=2 * BLOCK, fingerprint=None, deps=()):
        """A unit directory whose newest entry was written age_hours ago; random bytes defeat compression.

        With a fingerprint it gets Cargo's fingerprint files: the u64 as the hex of its little-endian bytes,
        and a record naming the fingerprints of deps.
        """
        (path / "out").mkdir(parents=True)
        (path / "out/artifact").write_bytes(os.urandom(size))
        if fingerprint is not None:
            (path / "fingerprint").mkdir()
            (path / "fingerprint/lib-x").write_text(fingerprint.to_bytes(8, "little").hex())
            records = [[0, f"dep{dep}", False, dep] for dep in deps]
            (path / "fingerprint/lib-x.json").write_text(json.dumps({"rustc": 0, "deps": records}))
        return self.age(path, age_hours)

    def age(self, path, hours):
        """Sets every entry of path to have been written hours ago (adding an entry renews its directory)."""
        stamp = time.time() - hours * HOUR
        entries = [Path(directory) / name for directory, names, files in os.walk(path) for name in names + files]
        for entry in [*entries, path]:
            os.utime(entry, (stamp, stamp))
        return path

    def hold(self, lock):
        descriptor = os.open(lock, os.O_RDONLY)
        self.addCleanup(os.close, descriptor)
        fcntl.flock(descriptor, fcntl.LOCK_EX)

    def du(self):
        output = subprocess.run(["du", "-sB1", str(self.target)], capture_output=True, text=True, check=True).stdout
        return int(output.split()[0])

    def prune(self, *arguments):
        return subprocess.run(
            ["/usr/bin/python3", "-B", str(SCRIPT), *arguments, str(self.target)],
            capture_output=True, text=True, timeout=30, check=False,
        )

    def assert_exit(self, result, code):
        self.assertEqual(result.returncode, code, f"stdout:\n{result.stdout}\nstderr:\n{result.stderr}")

    def test_within_budget_removes_nothing(self):
        unit = self.unit(self.profile() / "build/pkg/aaaa", 48)
        result = self.prune("--max-size", str(self.du()))
        self.assert_exit(result, 0)
        self.assertTrue(unit.exists())
        self.assertIn("within the budget", result.stdout)

    def test_within_budget_needs_no_cargo_marker(self):
        # verify.sh prunes before its first build, when Cargo may not have written the directory yet.
        (self.target / ".rustc_info.json").unlink()
        (self.target / "debug").mkdir()
        result = self.prune()
        self.assert_exit(result, 0)
        self.assertIn("within the budget", result.stdout)

    def test_over_budget_removes_least_recently_built_first_until_within(self):
        profile = self.profile()
        # Names sort the other way round, so only the build time can order them.
        oldest = self.unit(profile / "incremental/soma_unit-zzzz", 72)
        middle = self.unit(profile / "build/pkg/bbbb", 48)
        newest = self.unit(profile / "build/pkg/aaaa", 24)
        result = self.prune("--max-size", str(self.du() - BLOCK))
        self.assert_exit(result, 0)
        self.assertFalse(oldest.exists())
        self.assertTrue(middle.exists())
        self.assertTrue(newest.exists())

    def test_unit_built_against_by_a_recent_build_is_in_use(self):
        profile = self.profile()
        base = self.unit(profile / "build/libc/aaaa", 96, fingerprint=1)
        self.unit(profile / "build/soma/bbbb", 1, fingerprint=2, deps=(1,))
        abandoned = self.unit(profile / "build/soma/cccc", 48, fingerprint=3)
        result = self.prune("--max-size", str(self.du() - BLOCK))
        self.assert_exit(result, 0)
        self.assertFalse(abandoned.exists())
        self.assertTrue(base.exists())

    def test_dependent_goes_before_what_it_was_built_against(self):
        profile = self.profile()
        # Both were last used 72 hours ago; names sort the dependency first, so only the edge orders them.
        dependency = self.unit(profile / "build/aaa/aaaa", 96, fingerprint=1)
        dependent = self.unit(profile / "build/zzz/zzzz", 72, fingerprint=2, deps=(1,))
        self.unit(profile / "build/pkg/cccc", 1)
        result = self.prune("--max-size", str(self.du() - BLOCK))
        self.assert_exit(result, 0)
        self.assertFalse(dependent.exists())
        self.assertTrue(dependency.exists())

    def test_refuses_an_unreadable_fingerprint(self):
        unit = self.unit(self.profile() / "build/pkg/aaaa", 48, fingerprint=1)
        (unit / "fingerprint/lib-x.json").write_text('{"rustc": 0}')
        result = self.prune("--max-size", "0")
        self.assert_exit(result, 2)
        self.assertTrue(unit.exists())
        self.assertIn("unreadable fingerprint", result.stderr)

    def test_unit_whose_artifact_is_also_uplifted_frees_nothing(self):
        profile = self.profile()
        uplifted = self.unit(profile / "build/tmux/aaaa", 72)
        os.link(uplifted / "out/artifact", profile / "tmux")
        next_oldest = self.unit(profile / "build/pkg/bbbb", 48)
        newest = self.unit(profile / "build/pkg/cccc", 24)
        result = self.prune("--max-size", str(self.du() - BLOCK))
        self.assert_exit(result, 0)
        self.assertFalse(uplifted.exists())
        self.assertTrue((profile / "tmux").exists())
        self.assertFalse(next_oldest.exists())
        self.assertTrue(newest.exists())

    def test_hard_links_inside_a_unit_are_freed_with_it(self):
        profile = self.profile()
        oldest = self.unit(profile / "build/pkg/aaaa", 72)
        os.link(oldest / "out/artifact", oldest / "out/artifact-copy")
        self.age(oldest, 72)
        newer = self.unit(profile / "build/pkg/bbbb", 48)
        self.unit(profile / "build/pkg/cccc", 24)
        result = self.prune("--max-size", str(self.du() - BLOCK))
        self.assert_exit(result, 0)
        self.assertFalse(oldest.exists())
        self.assertTrue(newer.exists())

    def assert_busy_profile_kept(self, lock_name):
        busy = self.profile("debug")
        free = self.profile("probe/debug")
        busy_unit = self.unit(busy / "build/pkg/aaaa", 72)
        free_unit = self.unit(free / "build/pkg/bbbb", 24)
        self.hold(busy / lock_name)
        result = self.prune("--max-size", "0")
        self.assert_exit(result, 0)
        self.assertTrue(busy_unit.exists())
        self.assertFalse(free_unit.exists())
        self.assertIn("WARN", result.stdout)

    def test_profile_whose_cargo_lock_is_held_is_skipped(self):
        self.assert_busy_profile_kept(".cargo-lock")

    def test_profile_whose_build_lock_is_held_is_skipped(self):
        self.assert_busy_profile_kept(".cargo-build-lock")

    def test_refuses_a_directory_that_is_not_a_cargo_target(self):
        (self.target / ".rustc_info.json").unlink()
        unit = self.unit(self.profile() / "build/pkg/aaaa", 48)
        result = self.prune("--max-size", "0")
        self.assert_exit(result, 2)
        self.assertTrue(unit.exists())
        self.assertIn("not a Cargo target directory", result.stderr)

    def test_refuses_the_old_build_dir_layout(self):
        profile = self.profile()
        (profile / ".fingerprint").mkdir()
        build_script = self.unit(profile / "build/pkg-0123456789abcdef", 48)
        result = self.prune("--max-size", "0")
        self.assert_exit(result, 2)
        self.assertTrue((build_script / "out/artifact").exists())
        self.assertIn("old build-dir layout", result.stderr)

    def test_dry_run_removes_nothing(self):
        unit = self.unit(self.profile() / "build/pkg/aaaa", 48)
        result = self.prune("--dry-run", "--max-size", "0")
        self.assert_exit(result, 0)
        self.assertTrue(unit.exists())
        self.assertIn(f"would remove {unit.resolve()}", result.stdout)

    def test_rejects_a_malformed_size(self):
        result = self.prune("--max-size", "4.5G")
        self.assert_exit(result, 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)

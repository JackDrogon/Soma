import hashlib
import os
import shutil
import stat
import subprocess
import tempfile
import textwrap
import time
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
OUTPUT_ROOT = REPO_ROOT / "_ref/tmp"
VERIFY = REPO_ROOT / "tests/verify.sh"
WRITEBACK_CHECK = REPO_ROOT / "tests/lib/check-writeback.py"
PRUNE_TARGET = REPO_ROOT / "tests/lib/prune-target.py"
SANDBOX = REPO_ROOT / "tests/lib/sandbox.sh"
BINARY_A = b"#!/usr/bin/env bash\nprintf 'A\\n'\n"
BINARY_B = b"#!/usr/bin/env bash\nprintf 'B\\n'\n"


class VerifySnapshotTest(unittest.TestCase):
    def make_project(
        self, snapshot_failure: bool = False, stalled: bool = False
    ) -> tuple[Path, Path]:
        harness_root = Path(
            tempfile.mkdtemp(prefix="verify-snapshot-harness-", dir=OUTPUT_ROOT)
        )
        project = harness_root / "project"
        source = project / "_ref/progress/upstream-sync/tmux-source-95c1c3d7"
        for directory in (
            project / "tests/e2e",
            project / "tests/upstream",
            project / "tests/lib",
            project / "fake-bin",
            source / "regress",
        ):
            directory.mkdir(parents=True, exist_ok=True)
        shutil.copy2(VERIFY, project / "tests/verify.sh")
        shutil.copy2(WRITEBACK_CHECK, project / "tests/lib/check-writeback.py")
        shutil.copy2(PRUNE_TARGET, project / "tests/lib/prune-target.py")
        shutil.copy2(SANDBOX, project / "tests/lib/sandbox.sh")
        (source / "tmux.c").write_text("mock source\n")
        noop_test = (
            "import unittest\n\n"
            "class NoopTest(unittest.TestCase):\n"
            "    def test_noop(self):\n"
            "        pass\n"
        )
        (project / "tests/upstream/test_noop.py").write_text(noop_test)
        (project / "tests/lib/test_noop.py").write_text(noop_test)
        # The static stages (rustfmt, typos, typecheck, Clippy) run through the fake `just` and are not under test.
        just = project / "fake-bin/just"
        just.write_text("#!/usr/bin/env bash\nexit 0\n")
        just.chmod(0o755)

        tmp = project / "_ref/tmp"
        tmp.mkdir(parents=True, exist_ok=True)
        cargo = project / "fake-bin/cargo"
        (tmp / "mock-tmux-a").write_bytes(BINARY_A)
        (tmp / "mock-tmux-b").write_bytes(BINARY_B)
        cargo.write_text(
            textwrap.dedent(
                """\
                #!/usr/bin/env bash
                set -eu
                case $1 in
                    build)
                        # The glob also lists the descriptor that read /proc, gone by the time readlink runs.
                        for fd in /proc/$$/fd/*; do readlink "$fd" || :; done >_ref/tmp/cargo-build-fds.txt
                        mkdir -p target/debug
                        rm -rf target/debug/tmux
                        if [[ -e _ref/tmp/failure-mode ]]; then
                            mkdir target/debug/tmux
                        else
                            cp _ref/tmp/mock-tmux-a target/debug/tmux
                            chmod 0755 target/debug/tmux
                        fi
                        ;;
                    test | nextest)
                        if [[ -e _ref/tmp/stall-mode ]]; then
                            printf '%s\\n' "$$" >_ref/tmp/owned-cargo.pid
                            while [[ ! -e _ref/tmp/owned-cli.pid ||
                                     ! -e _ref/tmp/owned-pty.pid ||
                                     ! -e _ref/tmp/owned-lifecycle.pid ||
                                     ! -e _ref/tmp/owned-upstream.pid ]]; do
                                sleep 0.01
                            done
                            : >_ref/tmp/stalled-ready
                            IFS= read -r _ <_ref/tmp/stall-cargo.fifo
                        fi
                        if [[ ! -e _ref/tmp/failure-mode ]]; then
                            cp _ref/tmp/mock-tmux-b target/debug/tmux.relinked
                            chmod 0755 target/debug/tmux.relinked
                            mv -f target/debug/tmux.relinked target/debug/tmux
                            : >_ref/tmp/cargo-test-relinked
                            for role in cli pty lifecycle upstream; do
                                printf 'relinked\\n' >"_ref/tmp/relink-$role.fifo"
                            done
                        fi
                        ;;
                    *)
                        printf 'unexpected cargo command: %s\\n' "$*" >&2
                        exit 2
                        ;;
                esac
                """
            )
        )
        cargo.chmod(0o755)

        consumer = textwrap.dedent(
            """\
            #!/usr/bin/env bash
            set -eu
            SCRIPT=$(readlink -f "$0")
            ROOT=$(readlink -f "$(dirname "$SCRIPT")/../..")
            case $SCRIPT in
                */e2e/cli-smoke.sh) role=cli ;;
                */e2e/run-pty.sh) role=pty ;;
                */e2e/lifecycle-contracts.sh) role=lifecycle ;;
                */upstream/run-regress.sh) role=upstream ;;
                *) exit 2 ;;
            esac
            binary=
            run_root=
            while [[ $# -gt 0 ]]; do
                case $1 in
                    --binary) binary=$2; shift 2 ;;
                    --run-root) run_root=$2; shift 2 ;;
                    --source | --jobs) shift 2 ;;
                    --all) shift ;;
                    *) shift ;;
                esac
            done
            printf '%s\\n' "$$" >"$ROOT/_ref/tmp/owned-$role.pid"
            if [[ -e $ROOT/_ref/tmp/failure-mode ]]; then
                : >$ROOT/_ref/tmp/runtime-ran
                exit 88
            fi
            IFS= read -r marker <"$ROOT/_ref/tmp/relink-$role.fifo"
            [[ $marker == relinked ]]
            identity=$($binary)
            mode=$(stat -c '%a' "$binary")
            digest=$(sha256sum "$binary")
            printf 'binary=%s\nidentity=%s\nmode=%s\nsha256=%s\n' \
                "$binary" "$identity" "$mode" "${digest%% *}" \
                >"$ROOT/_ref/tmp/observed-$role.txt"
            [[ $identity == A ]]
            if [[ $role == upstream ]]; then
                mkdir -p "$run_root"
                printf 'selected\t4\ncompleted\t4\npending\t0\npass\t4\nfail\t0\ntimeout\t0\n' \
                    >"$run_root/summary.tsv"
            fi
            """
        )
        for relative in (
            "tests/e2e/cli-smoke.sh",
            "tests/e2e/run-pty.sh",
            "tests/e2e/lifecycle-contracts.sh",
            "tests/upstream/run-regress.sh",
        ):
            script = project / relative
            script.write_text(consumer)
            script.chmod(0o755)

        if snapshot_failure:
            (tmp / "failure-mode").touch()
        else:
            for role in ("cli", "pty", "lifecycle", "upstream"):
                os.mkfifo(tmp / f"relink-{role}.fifo")
        if stalled:
            (tmp / "stall-mode").touch()
            os.mkfifo(tmp / "stall-cargo.fifo")
        return harness_root, project

    def run_verify(
        self, project: Path, limit_seconds: int = 15, args: tuple[str, ...] = ()
    ) -> tuple[subprocess.CompletedProcess[str], Path]:
        env = os.environ.copy()
        env["PATH"] = f"{project / 'fake-bin'}:/usr/bin:/bin"
        result = subprocess.run(
            [
                "/usr/bin/timeout",
                "--kill-after=1s",
                f"{limit_seconds}s",
                "/bin/bash",
                "tests/verify.sh",
                "--jobs",
                "1",
                *args,
            ],
            cwd=project,
            env=env,
            text=True,
            capture_output=True,
            timeout=limit_seconds + 5,
            check=False,
        )
        runs = list((project / "_ref/tmp").glob("verify-*"))
        self.assertEqual(len(runs), 1, result.stdout + result.stderr)
        return result, runs[0]

    def owned_processes_still_running(self, project: Path) -> list[int]:
        lingering = []
        project_bytes = os.fsencode(project)
        for record in (project / "_ref/tmp").glob("owned-*.pid"):
            pid = int(record.read_text())
            try:
                command = Path(f"/proc/{pid}/cmdline").read_bytes()
            except FileNotFoundError:
                continue
            if project_bytes in command:
                lingering.append(pid)
        return lingering

    def test_runtime_stages_use_read_only_snapshot_after_cargo_test_relinks(self) -> None:
        harness_root, project = self.make_project()
        result, run_root = self.run_verify(project)
        self.assertEqual(
            result.returncode,
            0,
            f"harness: {harness_root}\nstdout:\n{result.stdout}\nstderr:\n{result.stderr}",
        )

        expected_snapshot = run_root / "bin/tmux"
        expected_hash = hashlib.sha256(BINARY_A).hexdigest()
        config = dict(
            line.split("=", 1)
            for line in (run_root / "config.txt").read_text().splitlines()
        )
        self.assertEqual(config["build_binary"], str(project / "target/debug/tmux"))
        self.assertEqual(config["binary"], str(expected_snapshot))
        self.assertEqual(config["binary_sha256"], expected_hash)
        self.assertEqual(stat.S_IMODE(expected_snapshot.stat().st_mode), 0o555)
        self.assertEqual(
            (run_root / "binary.sha256").read_text().split()[0], expected_hash
        )
        self.assertTrue((project / "_ref/tmp/cargo-test-relinked").exists())

        for role in ("cli", "pty", "lifecycle", "upstream"):
            observed = dict(
                line.split("=", 1)
                for line in (project / f"_ref/tmp/observed-{role}.txt")
                .read_text()
                .splitlines()
            )
            self.assertEqual(observed["binary"], str(expected_snapshot))
            self.assertEqual(observed["identity"], "A")
            self.assertEqual(observed["mode"], "555")
            self.assertEqual(observed["sha256"], expected_hash)

        writeback = (run_root / "stages/writeback.tsv").read_text().split("\t")
        self.assertEqual(writeback[1], "PASS")
        # The target directory was bounded before the first stage; a tiny one is within the budget.
        self.assertIn("within the budget", (run_root / "logs/prune-target.log").read_text())
        # Only the writeback check holds the descriptors verify.sh opened on the filesystems it writes to.
        inherited = (project / "_ref/tmp/cargo-build-fds.txt").read_text().splitlines()
        self.assertNotIn(str(project / "target"), inherited)
        self.assertNotIn(str(run_root), inherited)

    def test_writeback_check_fails_when_syncfs_fails(self) -> None:
        directory = Path(tempfile.mkdtemp(prefix="verify-writeback-", dir=OUTPUT_ROOT))
        open_fd = os.open(directory, os.O_RDONLY)
        # Far above anything the child interpreter opens for itself, and not passed to it.
        closed_fd = 999
        try:
            healthy = subprocess.run(
                ["/usr/bin/python3", str(WRITEBACK_CHECK), f"{open_fd}={directory}"],
                pass_fds=(open_fd,), capture_output=True, text=True, timeout=30, check=False,
            )
            # A descriptor the check cannot sync takes the same branch as a writeback error (EIO).
            failing = subprocess.run(
                ["/usr/bin/python3", str(WRITEBACK_CHECK), f"{open_fd}={directory}", f"{closed_fd}={directory}"],
                pass_fds=(open_fd,), capture_output=True, text=True, timeout=30, check=False,
            )
        finally:
            os.close(open_fd)
            directory.rmdir()
        self.assertEqual(healthy.returncode, 0, healthy.stdout + healthy.stderr)
        self.assertIn(f"OK no writeback error on the filesystem of {directory}", healthy.stdout)
        self.assertEqual(failing.returncode, 1, failing.stdout + failing.stderr)
        self.assertIn(f"ERROR syncfs on the filesystem of {directory} (fd {closed_fd}) failed", failing.stdout)

    def test_failed_writeback_stands_for_later_invocations_into_the_run_root(self) -> None:
        harness_root, project = self.make_project()
        run_root = project / "_ref/tmp/verify-staged"
        staged = ("--run-root", str(run_root))
        diagnostic = f"harness: {harness_root}"

        first, _ = self.run_verify(project, args=("--only", "static,check", *staged))
        self.assertEqual(first.returncode, 0, diagnostic + first.stdout)
        record = run_root / "stages/writeback.tsv"
        fields = record.read_text().split("\t")
        self.assertEqual(fields[1], "PASS")
        # What a write lost during the first invocation would have recorded.
        fields[1:3] = ["FAIL", "1"]
        record.write_text("\t".join(fields))

        second, _ = self.run_verify(project, args=("--only", "test,runtime", *staged))
        self.assertNotEqual(second.returncode, 0, diagnostic + second.stdout)
        self.assertIn("FAILED writeback", second.stdout)
        self.assertEqual(record.read_text().split("\t")[1], "FAIL")
        report, _ = self.run_verify(project, args=("--report", *staged))
        self.assertNotEqual(report.returncode, 0, diagnostic + report.stdout)

    def test_snapshot_failure_blocks_runtime_stages_and_fails_the_run(self) -> None:
        harness_root, project = self.make_project(snapshot_failure=True)
        result, run_root = self.run_verify(project)
        self.assertNotEqual(
            result.returncode,
            0,
            f"harness unexpectedly passed: {harness_root}\n{result.stdout}",
        )
        self.assertFalse((project / "_ref/tmp/runtime-ran").exists())
        cargo_build = (run_root / "stages/cargo-build.tsv").read_text().split("\t")
        self.assertEqual(cargo_build[1], "FAIL")
        for stage in ("cli-smoke", "pty-32-facts", "lifecycle-contracts", "upstream-regress"):
            fields = (run_root / f"stages/{stage}.tsv").read_text().split("\t")
            self.assertEqual(fields[1], "SKIP")

    def test_staged_run_passes_only_once_every_stage_has_run(self) -> None:
        harness_root, project = self.make_project()
        run_root = project / "_ref/tmp/verify-staged"
        staged = ("--run-root", str(run_root))
        diagnostic = f"harness: {harness_root}"

        first, _ = self.run_verify(project, args=("--only", "static,check", *staged))
        self.assertEqual(first.returncode, 0, diagnostic + first.stdout)
        self.assertIn("NOT_RUN", first.stdout)

        incomplete, _ = self.run_verify(project, args=("--report", *staged))
        self.assertNotEqual(incomplete.returncode, 0, diagnostic + incomplete.stdout)
        self.assertIn("MISSING", incomplete.stdout)

        second, _ = self.run_verify(project, args=("--only", "test,runtime", *staged))
        self.assertEqual(second.returncode, 0, diagnostic + second.stdout)

        complete, _ = self.run_verify(project, args=("--report", *staged))
        self.assertEqual(complete.returncode, 0, diagnostic + complete.stdout)
        self.assertIn("VERIFY PASS", complete.stdout)

    def test_a_run_root_serves_one_invocation_at_a_time(self) -> None:
        harness_root, project = self.make_project()
        run_root = project / "_ref/tmp/verify-staged"
        staged = ("--run-root", str(run_root))
        diagnostic = f"harness: {harness_root}"

        first, _ = self.run_verify(project, args=("--only", "static,check", *staged))
        self.assertEqual(first.returncode, 0, diagnostic + first.stdout)
        self.assertFalse((run_root / "verify.lock").exists())

        # A report started while another invocation's stages are still writing must not judge them.
        owner = subprocess.Popen(["/bin/sleep", "30"])
        try:
            (run_root / "verify.lock").mkdir()
            (run_root / "verify.lock/pid").write_text(f"{owner.pid}\n")
            busy, _ = self.run_verify(project, args=("--report", *staged))
        finally:
            owner.kill()
            owner.wait()
        self.assertEqual(busy.returncode, 2, diagnostic + busy.stdout + busy.stderr)
        self.assertIn(f"verify {owner.pid} is still using", busy.stderr)
        self.assertNotIn("VERIFY", busy.stdout)

        # Once the owner is gone its lock is stale: the next invocation takes it over and releases it on exit.
        stale, _ = self.run_verify(project, args=("--report", *staged))
        self.assertIn("removing stale lock", stale.stderr)
        self.assertIn("MISSING", stale.stdout)
        self.assertFalse((run_root / "verify.lock").exists())

    def test_reused_run_root_refuses_a_changed_build(self) -> None:
        harness_root, project = self.make_project()
        run_root = project / "_ref/tmp/verify-staged"
        staged = ("--run-root", str(run_root))
        diagnostic = f"harness: {harness_root}"

        frozen, _ = self.run_verify(project, args=("--only", "test,runtime", *staged))
        self.assertEqual(frozen.returncode, 0, diagnostic + frozen.stdout)

        (project / "_ref/tmp/mock-tmux-a").write_bytes(BINARY_B)
        changed, _ = self.run_verify(project, args=("--only", "cargo-build", *staged))
        self.assertNotEqual(changed.returncode, 0, diagnostic + changed.stdout)
        cargo_build = (run_root / "stages/cargo-build.tsv").read_text().split("\t")
        self.assertEqual(cargo_build[1], "FAIL")
        expected_hash = hashlib.sha256(BINARY_A).hexdigest()
        self.assertEqual((run_root / "binary.sha256").read_text().split()[0], expected_hash)

    def test_stalled_mock_tree_times_out_without_lingering_children(self) -> None:
        harness_root, project = self.make_project(stalled=True)
        result, run_root = self.run_verify(project, limit_seconds=2)

        deadline = time.monotonic() + 2
        while (lingering := self.owned_processes_still_running(project)):
            if time.monotonic() >= deadline:
                break
            time.sleep(0.01)

        pid_records = sorted((project / "_ref/tmp").glob("owned-*.pid"))
        evidence = OUTPUT_ROOT / f"verify-snapshot-timeout-control-{harness_root.name}.log"
        evidence.write_text(
            f"harness={harness_root}\n"
            f"run_root={run_root}\n"
            f"status={result.returncode}\n"
            f"pid_records={','.join(record.name for record in pid_records)}\n"
            f"lingering={lingering}\n"
            f"stdout:\n{result.stdout}\n"
            f"stderr:\n{result.stderr}\n"
        )

        diagnostic = f"harness: {harness_root}\nevidence: {evidence}"
        self.assertEqual(result.returncode, 124, diagnostic)
        self.assertTrue((project / "_ref/tmp/stalled-ready").exists(), diagnostic)
        self.assertEqual(len(pid_records), 5, diagnostic)
        self.assertEqual(lingering, [], diagnostic)


if __name__ == "__main__":
    unittest.main(verbosity=2)

import hashlib
import os
import pathlib
import re
import subprocess
import tempfile
import unittest

import adapt_tty_keys

ROOT = pathlib.Path(__file__).resolve().parents[2]
FIXED_TTY_KEYS = (
    ROOT
    / "_ref/progress/tmux-rust-port/tmp/20260912T041457Z"
    / "tmux-source/regress/tty-keys.sh"
)
TMP_ROOT = ROOT / "_ref/tmp"
UPSTREAM_TTY_KEYS = (
    ROOT / "_ref/progress/upstream-sync/tmux-source-95c1c3d7/regress/tty-keys.sh"
)


FAKE_TMUX = r"""#!/bin/sh
set -u

role=$1
action=$2
shift 2

case "$role:$action" in
    inner:command-prompt)
        marker=
        while [ "$#" -gt 0 ]; do
            if [ "$1" = -p ]; then
                marker=$2
                break
            fi
            shift
        done
        [ -n "$marker" ] || exit 12
        printf '%s\n' "$marker" >>"$FAKE_STATE/markers.log"
        printf '%s\n' "$marker" >"$FAKE_STATE/pending"
        if [ "${FAKE_PUBLISH_PROMPT:-1}" -eq 1 ]; then
            sleep 0.08
            printf '%s\n' "$marker" >"$FAKE_STATE/visible"
            printf 'visible\t%s\n' "$marker" >>"$FAKE_STATE/events.log"
            deadline=$(( $(date +%s) + 3 ))
            while ! grep -Fxq "$marker" "$FAKE_STATE/sent" 2>/dev/null; do
                [ "$(date +%s)" -lt "$deadline" ] || exit 13
                sleep 0.01
            done
        else
            sleep 2.5
        fi
        ;;
    outer:capture-pane)
        [ "${FAKE_CAPTURE_ERROR:-0}" -eq 0 ] || exit 9
        [ ! -f "$FAKE_STATE/visible" ] || cat "$FAKE_STATE/visible"
        ;;
    outer:send-keys)
        marker=$(cat "$FAKE_STATE/pending") || exit 14
        printf 'send\t%s\n' "$marker" >>"$FAKE_STATE/events.log"
        printf '%s\n' "$marker" >>"$FAKE_STATE/sent"
        ;;
    *)
        exit 15
        ;;
esac
"""


class AdaptTtyKeysTests(unittest.TestCase):
    def setUp(self):
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        self.source = FIXED_TTY_KEYS.read_bytes()

    def test_fixed_source_is_unchanged_and_injection_is_exactly_reversible(self):
        before_hash = hashlib.sha256(self.source).hexdigest()
        adapted = adapt_tty_keys.transform(self.source)

        self.assertEqual(before_hash, adapt_tty_keys.FIXED_SOURCE_SHA256)
        self.assertEqual(FIXED_TTY_KEYS.read_bytes(), self.source)
        self.assertEqual(adapted.count(adapt_tty_keys.ADAPTER_BLOCK), 1)
        self.assertEqual(adapted.count(adapt_tty_keys.ORIGINAL_BLOCK), 0)
        self.assertEqual(
            adapted.replace(
                adapt_tty_keys.ADAPTER_BLOCK, adapt_tty_keys.ORIGINAL_BLOCK
            ),
            self.source,
        )

    def test_upstream_fixed_source_is_unchanged_and_unknown_edits_are_rejected(self):
        source = UPSTREAM_TTY_KEYS.read_bytes()
        self.assertEqual(hashlib.sha256(source).hexdigest(), adapt_tty_keys.UPSTREAM_FIXED_SHA256)
        self.assertEqual(adapt_tty_keys.transform(source), source)
        self.assertNotIn(adapt_tty_keys.ADAPTER_BLOCK, source)
        with tempfile.TemporaryDirectory(dir=TMP_ROOT) as temporary:
            regress = pathlib.Path(temporary)
            target = regress / "tty-keys.sh"
            target.write_bytes(source)
            adapt_tty_keys.adapt(regress)
            self.assertEqual(target.read_bytes(), source)
            changed = source + b"# changed\n"
            target.write_bytes(changed)
            with self.assertRaises(ValueError):
                adapt_tty_keys.adapt(regress)
            self.assertEqual(target.read_bytes(), changed)

    def test_key_cases_comparisons_recursion_and_other_waits_are_preserved(self):
        adapted = adapt_tty_keys.transform(self.source)

        call_line = re.compile(rb"^[ \t]*(?:# )?assert_(?:extended_)?key(?: | \(\)).*$")
        original_calls = [
            line for line in self.source.splitlines() if call_line.match(line)
        ]
        adapted_calls = [line for line in adapted.splitlines() if call_line.match(line)]
        self.assertEqual(adapted_calls, original_calls)

        for exact_line in (
            b'\tactual_name=$(tr -d \'[:space:]\' < "$TMP")\n',
            b'\tif [ "$actual_name" = "$expected_name" ]; then\n',
            b'\t\tassert_key "$@"\n',
            b"\twait\n",
            b"sleep 1\n",
        ):
            self.assertEqual(adapted.count(exact_line), self.source.count(exact_line))
        self.assertEqual(self.source.count(b"\tsleep 0.05\n"), 1)
        self.assertEqual(adapted.count(b"\tsleep 0.05\n"), 0)

    def test_unexpected_duplicate_and_already_adapted_shapes_fail_before_write(self):
        cases = {
            "unexpected": self.source.replace(b"\tsleep 0.05\n", b"\tsleep 0.06\n"),
            "duplicate": self.source.replace(
                adapt_tty_keys.ORIGINAL_BLOCK,
                adapt_tty_keys.ORIGINAL_BLOCK + adapt_tty_keys.ORIGINAL_BLOCK,
            ),
            "already adapted": self.source.replace(
                adapt_tty_keys.ORIGINAL_BLOCK, adapt_tty_keys.ADAPTER_BLOCK
            ),
        }
        for expected_error, changed in cases.items():
            with self.subTest(shape=expected_error), tempfile.TemporaryDirectory(
                dir=TMP_ROOT
            ) as temporary:
                regress = pathlib.Path(temporary)
                target = regress / "tty-keys.sh"
                target.write_bytes(changed)

                with self.assertRaisesRegex(ValueError, expected_error):
                    adapt_tty_keys.adapt(regress)
                self.assertEqual(target.read_bytes(), changed)

    def test_generated_fixed_script_parses_as_posix_shell(self):
        with tempfile.TemporaryDirectory(dir=TMP_ROOT) as temporary:
            regress = pathlib.Path(temporary)
            target = regress / "tty-keys.sh"
            target.write_bytes(self.source)
            adapt_tty_keys.adapt(regress)

            result = subprocess.run(
                ["/bin/sh", "-n", str(target)],
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                timeout=5,
                check=False,
            )
            self.assertEqual(result.returncode, 0, result.stdout)

    def test_current_marker_must_be_visible_before_each_of_two_sends(self):
        result, state = self.run_fake_semantics(invocations=2)
        self.assertEqual(result.returncode, 0, result.stdout)

        markers = (state / "markers.log").read_text().splitlines()
        events = (state / "events.log").read_text().splitlines()
        self.assertEqual(len(markers), 2)
        self.assertEqual(len(set(markers)), 2)
        self.assertRegex(markers[0], r"^[ -~]+$")
        self.assertEqual(
            events,
            [
                f"visible\t{markers[0]}",
                f"send\t{markers[0]}",
                f"visible\t{markers[1]}",
                f"send\t{markers[1]}",
            ],
        )

    def test_capture_error_fails_nonzero_without_sending(self):
        result, state = self.run_fake_semantics(
            invocations=1, extra_env={"FAKE_CAPTURE_ERROR": "1"}
        )
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("prompt readiness capture failed", result.stdout)
        self.assertEqual((state / "sent").read_text(), "")

    def test_absent_current_marker_fails_nonzero_without_sending(self):
        result, state = self.run_fake_semantics(
            invocations=1, extra_env={"FAKE_PUBLISH_PROMPT": "0"}
        )
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("prompt readiness timed out", result.stdout)
        self.assertEqual((state / "sent").read_text(), "")

    def run_fake_semantics(self, invocations, extra_env=None):
        temporary = tempfile.TemporaryDirectory(dir=TMP_ROOT)
        self.addCleanup(temporary.cleanup)
        work = pathlib.Path(temporary.name)
        state = work / "state"
        state.mkdir()
        fake_tmux = work / "fake-tmux.sh"
        fake_tmux.write_text(FAKE_TMUX)
        fake_tmux.chmod(0o755)
        (state / "sent").write_text("")

        calls = "\n".join(
            f"assert_key key-{index} expected-{index}"
            for index in range(1, invocations + 1)
        )
        script = work / "exercise.sh"
        script.write_bytes(
            b"#!/bin/sh\n"
            b'TMUX="$FAKE_TMUX outer"\n'
            b'TMUX2="$FAKE_TMUX inner"\n'
            b'TMP="$FAKE_STATE/result"\n'
            b"assert_key () {\n"
            b"\tkeys=$1\n"
            b"\texpected_name=$2\n"
            b"\tformat_string=\"'%%%%'\"\n\n"
            + adapt_tty_keys.ADAPTER_BLOCK
            + b"\t$TMUX send-keys $keys\n\n"
            b"\twait\n"
            b"}\n"
            + calls.encode()
            + b"\n"
        )

        environment = os.environ.copy()
        environment.update(
            {
                "FAKE_TMUX": str(fake_tmux),
                "FAKE_STATE": str(state),
                "PATH": "/bin:/usr/bin",
            }
        )
        if extra_env:
            environment.update(extra_env)
        result = subprocess.run(
            ["/bin/sh", str(script)],
            cwd=work,
            env=environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=5,
            check=False,
        )
        return result, state


if __name__ == "__main__":
    unittest.main()

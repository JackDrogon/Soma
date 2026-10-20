import hashlib
import os
import pathlib
import subprocess
import tempfile
import unittest

import adapt_prompt_history as adapter

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "_ref/progress/tmux-rust-port/tmp/20260912T041457Z/tmux-source/regress/prompt-words-history.sh"
TMP_ROOT = ROOT / "_ref/tmp"
UPSTREAM_SOURCE = ROOT / "_ref/progress/upstream-sync/tmux-source-95c1c3d7/regress/prompt-words-history.sh"

FAKE_TMUX = r"""#!/usr/bin/env sh
set -eu
role=$1 action=$2
shift 2
case "$role:$action" in
    inner:show-option)
        [ "$FAKE_MODE" != save-error ] || exit 9
        printf '%s\n' 'original status format'
        ;;
    inner:set-option)
        for value do :; done
        if [ "$value" = 'original status format' ]; then
            [ "$FAKE_MODE" != restore-error ] || exit 9
            printf 'restore\n' >>"$FAKE_STATE/events"
        else
            [ "$FAKE_MODE" != setup-error ] || exit 9
            printf '%s\n' "$value" >"$FAKE_STATE/marker"
            printf 'setup\n' >>"$FAKE_STATE/events"
        fi
        ;;
    outer:send-keys)
        [ "$1" = Escape ] || exit 12
        printf 'escape\n' >>"$FAKE_STATE/events"
        ;;
    outer:capture-pane)
        [ "$FAKE_MODE" != capture-error ] || exit 9
        count=0
        [ ! -f "$FAKE_STATE/captures" ] || count=$(cat "$FAKE_STATE/captures")
        count=$((count + 1))
        printf '%s\n' "$count" >"$FAKE_STATE/captures"
        marker=$(cat "$FAKE_STATE/marker")
        case "$FAKE_MODE" in
            stuck) printf '(word) show-\n'; exit 0 ;;
            wrong-marker) printf 'unrelated status\n'; exit 0 ;;
            marker-and-prompt) printf '%s (word) show-\n' "$marker"; exit 0 ;;
        esac
        if [ "$count" = 1 ]; then
            printf '(word) show-\n'
            printf 'capture-word\n' >>"$FAKE_STATE/events"
        else
            printf '%s\n' "$marker"
            touch "$FAKE_STATE/cleared"
            printf 'capture-clear\n' >>"$FAKE_STATE/events"
        fi
        ;;
    *) exit 13 ;;
esac
"""

FAKE_DATE = r"""#!/usr/bin/env sh
set -eu
[ "$1" = +%s%N ] || exit 14
count=0
[ ! -f "$FAKE_STATE/clock" ] || count=$(cat "$FAKE_STATE/clock")
printf '%s\n' "$((count + 1))" >"$FAKE_STATE/clock"
if [ "$count" -lt 3 ]; then printf '0\n'; else printf '3000000000\n'; fi
"""


class AdaptPromptHistoryTests(unittest.TestCase):
    def setUp(self):
        self.source = SOURCE.read_bytes()

    def test_exact_reversible_change_preserves_keys_assertions_and_existing_waits(self):
        adapted = adapter.transform(self.source)
        self.assertEqual(SOURCE.read_bytes(), self.source)
        self.assertEqual(adapted.count(adapter.ADAPTER_BLOCK), 1)
        self.assertEqual(
            adapted.replace(adapter.ADAPTER_BLOCK, adapter.ORIGINAL_BLOCK), self.source
        )
        for token in (b"send-keys", b"wait_result", b"grep -Fq", b"sleep 0.7", b"sleep 0.2"):
            self.assertEqual(
                [line for line in adapted.splitlines() if token in line],
                [line for line in self.source.splitlines() if token in line],
            )

    def test_unexpected_inputs_fail_without_writing(self):
        for source in (
            self.source.replace(adapter.ORIGINAL_BLOCK, b""),
            self.source.replace(adapter.ORIGINAL_BLOCK, adapter.ORIGINAL_BLOCK * 2),
            adapter.transform(self.source),
            self.source + b"# changed\n",
        ):
            with self.subTest(source_length=len(source)), tempfile.TemporaryDirectory(dir=TMP_ROOT) as work:
                target = pathlib.Path(work) / "prompt-words-history.sh"
                target.write_bytes(source)
                with self.assertRaises(ValueError):
                    adapter.adapt(pathlib.Path(work))
                self.assertEqual(target.read_bytes(), source)

    def test_upstream_fixed_source_is_unchanged_and_unknown_edits_are_rejected(self):
        source = UPSTREAM_SOURCE.read_bytes()
        self.assertEqual(hashlib.sha256(source).hexdigest(), adapter.UPSTREAM_FIXED_SHA256)
        self.assertEqual(adapter.transform(source), source)
        self.assertNotIn(adapter.ADAPTER_BLOCK, source)
        with tempfile.TemporaryDirectory(dir=TMP_ROOT) as temporary:
            regress = pathlib.Path(temporary)
            target = regress / "prompt-words-history.sh"
            target.write_bytes(source)
            adapter.adapt(regress)
            self.assertEqual(target.read_bytes(), source)
            changed = source + b"# changed\n"
            target.write_bytes(changed)
            with self.assertRaises(ValueError):
                adapter.adapt(regress)
            self.assertEqual(target.read_bytes(), changed)

    def test_adapted_script_is_valid_posix_shell(self):
        result = subprocess.run(
            ["sh", "-n"], input=adapter.transform(self.source),
            capture_output=True, timeout=5, check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)

    def run_block(self, mode, block=adapter.ADAPTER_BLOCK):
        with tempfile.TemporaryDirectory(dir=TMP_ROOT) as temporary:
            work = pathlib.Path(temporary)
            commands = work / "commands"
            commands.mkdir()
            fake = commands / "fake-tmux"
            fake.write_text(FAKE_TMUX)
            fake.chmod(0o755)
            date = commands / "date"
            date.write_text(FAKE_DATE)
            date.chmod(0o755)
            script = b"""set -u
fail() { printf '%s\\n' "$*" >&2; exit 1; }
INNER="fake-tmux inner"
OUTER="fake-tmux outer"
""" + block + b"""
[ -f "$FAKE_STATE/cleared" ] || fail "history key sent before prompt cleared"
printf 'after\\n' >>"$FAKE_STATE/events"
"""
            env = dict(os.environ, FAKE_STATE=str(work), FAKE_MODE=mode)
            env["PATH"] = str(commands) + os.pathsep + env["PATH"]
            result = subprocess.run(
                ["sh"], input=script, capture_output=True, env=env,
                timeout=5, check=False,
            )
            events = work / "events"
            return result, events.read_text().splitlines() if events.exists() else []

    def test_original_block_has_no_clear_handshake(self):
        result, events = self.run_block("ready", adapter.ORIGINAL_BLOCK)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"history key sent before prompt cleared", result.stderr)
        self.assertEqual(events, ["escape"])

    def test_clear_is_observed_before_status_restore_and_next_key(self):
        result, events = self.run_block("ready")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            events, ["setup", "escape", "capture-word", "capture-clear", "restore", "after"]
        )

    def test_capture_and_setup_failures_block_continuation(self):
        for mode in ("save-error", "setup-error", "capture-error", "restore-error"):
            with self.subTest(mode=mode):
                result, events = self.run_block(mode)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b"failed", result.stderr)
                self.assertNotIn("after", events)

    def test_missing_or_ambiguous_clear_marker_times_out(self):
        for mode in ("stuck", "wrong-marker", "marker-and-prompt"):
            with self.subTest(mode=mode):
                result, events = self.run_block(mode)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b"synchronization timed out", result.stderr)
                self.assertNotIn("restore", events)
                self.assertNotIn("after", events)


if __name__ == "__main__":
    unittest.main()

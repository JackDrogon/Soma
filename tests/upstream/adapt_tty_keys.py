"""Replace tty-keys' fixed prompt delay in a validated disposable copy."""

import pathlib
import sys

from frozen_adapter import replace_sync_block

FIXED_SOURCE_SHA256 = (
    "53909ef664b55815128ba3d3f5abc15708246d112b0beac6d19849f7a6296980"
)
UPSTREAM_FIXED_SHA256 = (
    "53ecb6d7bf26a7fb0051ecd1d8154b27974ce94c2da11e7dbf6c8778b1fc8558"
)
ORIGINAL_BLOCK = b"""\
\t$TMUX2 command-prompt -k 'display-message -pl '"$format_string" > "$TMP" &
\tsleep 0.05
"""
ADAPTER_BLOCK = b"""\
\ttty_keys_prompt_sequence=$(( ${tty_keys_prompt_sequence:-0} + 1 ))
\ttty_keys_prompt_marker=$(printf 'TTY_KEYS_PROMPT_READY_%03d>' \\
\t    "$tty_keys_prompt_sequence")
\t$TMUX2 command-prompt -k -p "$tty_keys_prompt_marker" 'display-message -pl '"$format_string" > "$TMP" &
\ttty_keys_prompt_ready=0
\ttty_keys_prompt_deadline=$(( $(date +%s%N) + 2000000000 ))
\twhile [ "$(date +%s%N)" -lt "$tty_keys_prompt_deadline" ]; do
\t\ttty_keys_prompt_capture=$(
\t\t\t/usr/bin/timeout --foreground -k 0.1s 1s \\
\t\t\t    $TMUX capture-pane -p
\t\t) || {
\t\t\techo "[FAIL] prompt readiness capture failed" >&2
\t\t\texit 1
\t\t}
\t\tcase $tty_keys_prompt_capture in
\t\t\t*"$tty_keys_prompt_marker"*)
\t\t\t\ttty_keys_prompt_ready=1
\t\t\t\tbreak
\t\t\t\t;;
\t\tesac
\t\tsleep 0.02
\tdone
\tif [ "$tty_keys_prompt_ready" -ne 1 ]; then
\t\techo "[FAIL] prompt readiness timed out" >&2
\t\texit 1
\tfi
"""


def transform(source):
    return replace_sync_block(
        source, "tty-keys.sh", FIXED_SOURCE_SHA256, ORIGINAL_BLOCK, ADAPTER_BLOCK,
        upstream_fixed_sha256=UPSTREAM_FIXED_SHA256,
    )


def adapt(regress_dir):
    target = regress_dir / "tty-keys.sh"
    source = target.read_bytes()
    adapted = transform(source)
    if adapted == source:
        print("unchanged tty-keys.sh: upstream already synchronizes prompt readiness")
        return
    target.write_bytes(adapted)
    print("adapted tty-keys.sh: prompt-ready synchronization replaces 50ms wait")


def main(argv):
    if len(argv) != 2:
        raise SystemExit(f"usage: {argv[0]} REGRESS_DIR")
    adapt(pathlib.Path(argv[1]))


if __name__ == "__main__":
    main(sys.argv)

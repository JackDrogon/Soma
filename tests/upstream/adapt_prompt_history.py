"""Wait for Escape to close the prompt in a validated disposable test copy."""

import pathlib
import sys

from frozen_adapter import replace_sync_block

FIXED_SOURCE_SHA256 = "f3773ea1da712be8b9df9757019ffad36942f468fecf16fb203b6008a4a0cf4f"
UPSTREAM_FIXED_SHA256 = "d5545ade7fd5c5675ebfdff6692bb319b7f79825f75254d9532c4e203c9d0ee9"
ORIGINAL_BLOCK = b"""\
$OUTER send-keys Escape || exit 1

# Add entries to both history rings through real prompts.
"""
ADAPTER_BLOCK = b"""\
prompt_history_saved_status=$(
	timeout --foreground -k 0.1s 1s $INNER show-option -gqv 'status-format[0]'
) || fail "prompt clear status capture failed"
prompt_history_clear_marker="PROMPT_HISTORY_CLEARED_$$>"
timeout --foreground -k 0.1s 1s $INNER set-option -g 'status-format[0]' \\
    "$prompt_history_clear_marker" || fail "prompt clear marker setup failed"
$OUTER send-keys Escape || exit 1
prompt_history_clear_ready=0
prompt_history_clear_deadline=$(( $(date +%s%N) + 2000000000 ))
while [ "$(date +%s%N)" -lt "$prompt_history_clear_deadline" ]; do
	prompt_history_clear_capture=$(
		timeout --foreground -k 0.1s 0.5s $OUTER capture-pane -p -t outer:0.0
	) || fail "prompt clear capture failed"
	case $prompt_history_clear_capture in
		*'(word)'*) ;;
		*"$prompt_history_clear_marker"*)
			prompt_history_clear_ready=1
			break
			;;
	esac
	sleep 0.02
done
[ "$prompt_history_clear_ready" -eq 1 ] || fail "prompt clear synchronization timed out"
timeout --foreground -k 0.1s 1s $INNER set-option -g 'status-format[0]' \\
    "$prompt_history_saved_status" || fail "prompt clear status restore failed"

# Add entries to both history rings through real prompts.
"""


def transform(source):
    return replace_sync_block(
        source, "prompt-words-history.sh", FIXED_SOURCE_SHA256,
        ORIGINAL_BLOCK, ADAPTER_BLOCK,
        upstream_fixed_sha256=UPSTREAM_FIXED_SHA256,
    )


def adapt(regress_dir):
    target = regress_dir / "prompt-words-history.sh"
    source = target.read_bytes()
    adapted = transform(source)
    if adapted == source:
        print("unchanged prompt-words-history.sh: upstream already waits for prompt clear")
        return
    target.write_bytes(adapted)
    print("adapted prompt-words-history.sh: wait for prompt clear before M-r")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(f"usage: {sys.argv[0]} REGRESS_DIR")
    adapt(pathlib.Path(sys.argv[1]))

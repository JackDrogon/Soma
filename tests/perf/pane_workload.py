#!/usr/bin/env python3
"""Small deterministic pane producers/consumers for the WP0 baseline."""

import argparse
import json
import os
import sys
import threading
import time
from pathlib import Path

INTERACTIVE_READY_MARKER = b"SOMA_WORKLOAD_READY"


def wait_for_gate(path):
    deadline = time.monotonic() + 20.0
    while not path.exists():
        if time.monotonic() >= deadline:
            raise TimeoutError(f"gate did not open: {path}")
        time.sleep(0.005)


def emit(args):
    wait_for_gate(args.gate)
    remaining = args.bytes
    chunk = b"x" * args.chunk_bytes
    while remaining:
        current = chunk[: min(remaining, len(chunk))]
        written = os.write(sys.stdout.fileno(), current)
        remaining -= written
        if args.interval_seconds:
            time.sleep(args.interval_seconds)


def interactive(args):
    stop = threading.Event()
    lock = threading.Lock()

    def produce():
        line = (b"x" * max(1, args.chunk_bytes - 1)) + b"\n"
        deadline = time.monotonic() + args.duration_seconds
        while not stop.is_set() and time.monotonic() < deadline:
            with lock:
                os.write(sys.stdout.fileno(), line)
            time.sleep(args.interval_seconds)

    producer = threading.Thread(target=produce, name="bounded-output", daemon=True)
    producer.start()
    try:
        with lock:
            os.write(sys.stdout.fileno(), INTERACTIVE_READY_MARKER + b"\n")
        for line in sys.stdin.buffer:
            token = line.rstrip(b"\r\n")
            with lock:
                os.write(sys.stdout.fileno(), b"ACK:" + token + b"\n")
    finally:
        stop.set()
        producer.join(timeout=1.0)


def consume(args):
    total = 0
    started = time.monotonic()
    with args.progress.open("w", encoding="utf-8") as progress:
        while True:
            chunk = os.read(sys.stdin.fileno(), args.chunk_bytes)
            if not chunk:
                break
            total += len(chunk)
            progress.seek(0)
            progress.write(f"{total}\n")
            progress.truncate()
            progress.flush()
            time.sleep(args.interval_seconds)
    args.output.write_text(
        json.dumps(
            {
                "bytes": total,
                "duration_seconds": time.monotonic() - started,
                "exit_status": 0,
            },
            sort_keys=True,
        )
        + "\n",
        encoding="utf-8",
    )


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="mode", required=True)

    emit_parser = subparsers.add_parser("emit")
    emit_parser.add_argument("--bytes", type=int, required=True)
    emit_parser.add_argument("--chunk-bytes", type=int, required=True)
    emit_parser.add_argument("--interval-seconds", type=float, default=0.0)
    emit_parser.add_argument("--gate", type=Path, required=True)

    interactive_parser = subparsers.add_parser("interactive")
    interactive_parser.add_argument("--duration-seconds", type=float, required=True)
    interactive_parser.add_argument("--chunk-bytes", type=int, required=True)
    interactive_parser.add_argument("--interval-seconds", type=float, required=True)

    consume_parser = subparsers.add_parser("consume")
    consume_parser.add_argument("--chunk-bytes", type=int, required=True)
    consume_parser.add_argument("--interval-seconds", type=float, required=True)
    consume_parser.add_argument("--progress", type=Path, required=True)
    consume_parser.add_argument("--output", type=Path, required=True)
    return parser.parse_args()


def main():
    args = parse_args()
    try:
        {"emit": emit, "interactive": interactive, "consume": consume}[args.mode](args)
    except BaseException as error:
        print(f"{type(error).__name__}: {error}", file=sys.stderr)
        raise
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Collect bounded, PID-scoped Soma USDT aggregates with BCC."""

import argparse
import ctypes
import hashlib
import json
import os
import signal
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
REF_ROOT = REPO_ROOT / "_ref"
PROVIDER = "soma"
MAX_DURATION_SECONDS = 3600.0
HISTOGRAM_BUCKETS = 64

PROBE_CONTRACT = {
    "runtime-start": (("role", "u8"),),
    "runtime-ready": (("role", "u8"),),
    "runtime-stop": (),
    "runtime-stopped": (),
    "wait-start": (("mode", "u8"),),
    "wait-done": (("outcome", "u8"),),
    "dispatch-start": (("token", "u64"), ("fd", "i32"), ("events", "i16")),
    "dispatch-done": (("token", "u64"),),
    "fd-register": (("fd", "i32"), ("kind", "u8"), ("status", "i32")),
    "buffer-read": (
        ("token", "u64"),
        ("fd", "i32"),
        ("result", "i64"),
        ("errno", "i32"),
    ),
    "buffer-write": (
        ("token", "u64"),
        ("fd", "i32"),
        ("result", "i64"),
        ("errno", "i32"),
    ),
    "spawn-start": (("kind", "u8"),),
    "spawn-parent": (("kind", "u8"), ("pid", "i32"), ("error", "i32")),
}

TYPE_LAYOUT = {
    "u8": {"size": 1, "signed": False},
    "u64": {"size": 8, "signed": False},
    "i16": {"size": 2, "signed": True},
    "i32": {"size": 4, "signed": True},
    "i64": {"size": 8, "signed": True},
}

HANDLERS = {
    name: "trace_" + name.replace("-", "_") for name in PROBE_CONTRACT
}
PROBE_GROUPS = tuple(dict.fromkeys(name.split("-", 1)[0] for name in PROBE_CONTRACT))

COUNTER_NAMES = (
    "runtime_start",
    "runtime_ready",
    "runtime_stop",
    "runtime_stopped",
    "wait_start",
    "wait_done",
    "dispatch_start",
    "dispatch_done",
    "fd_register",
    "buffer_read",
    "buffer_write",
    "spawn_start",
    "spawn_parent",
    "wait_overwrite",
    "wait_orphan_done",
    "dispatch_overwrite",
    "dispatch_orphan_done",
    "spawn_overwrite",
    "spawn_orphan_parent",
    "runtime_overwrite",
    "runtime_orphan_end",
    "argument_read_failure",
    "map_update_failure",
    "spawn_kind_mismatch",
)

ARGUMENT_GROUPS = {
    0: "runtime_start_role",
    1: "runtime_ready_role",
    2: "wait_start_mode",
    3: "wait_done_outcome",
    4: "fd_register_kind_status",
    5: "buffer_read_result_class_errno",
    6: "buffer_write_result_class_errno",
    7: "spawn_start_kind",
    8: "spawn_parent_kind_error",
}

PAIR_NAMES = ("wait", "dispatch", "spawn", "runtime_ready", "runtime_stop")
INTEGRITY_COUNTERS = (
    "argument_read_failure",
    "map_update_failure",
    "spawn_kind_mismatch",
    "wait_overwrite",
    "dispatch_overwrite",
    "spawn_overwrite",
    "runtime_overwrite",
)

BPF_SOURCE = r"""
#define HISTOGRAM_BUCKETS 64
#define PAIR_COUNT 5

enum counter_index {
    COUNTER_RUNTIME_START = 0,
    COUNTER_RUNTIME_READY = 1,
    COUNTER_RUNTIME_STOP = 2,
    COUNTER_RUNTIME_STOPPED = 3,
    COUNTER_WAIT_START = 4,
    COUNTER_WAIT_DONE = 5,
    COUNTER_DISPATCH_START = 6,
    COUNTER_DISPATCH_DONE = 7,
    COUNTER_FD_REGISTER = 8,
    COUNTER_BUFFER_READ = 9,
    COUNTER_BUFFER_WRITE = 10,
    COUNTER_SPAWN_START = 11,
    COUNTER_SPAWN_PARENT = 12,
    COUNTER_WAIT_OVERWRITE = 13,
    COUNTER_WAIT_ORPHAN_DONE = 14,
    COUNTER_DISPATCH_OVERWRITE = 15,
    COUNTER_DISPATCH_ORPHAN_DONE = 16,
    COUNTER_SPAWN_OVERWRITE = 17,
    COUNTER_SPAWN_ORPHAN_PARENT = 18,
    COUNTER_RUNTIME_OVERWRITE = 19,
    COUNTER_RUNTIME_ORPHAN_END = 20,
    COUNTER_ARGUMENT_READ_FAILURE = 21,
    COUNTER_MAP_UPDATE_FAILURE = 22,
    COUNTER_SPAWN_KIND_MISMATCH = 23,
    COUNTER_COUNT = 24,
};

enum argument_group {
    ARG_RUNTIME_START_ROLE = 0,
    ARG_RUNTIME_READY_ROLE = 1,
    ARG_WAIT_START_MODE = 2,
    ARG_WAIT_DONE_OUTCOME = 3,
    ARG_FD_REGISTER_KIND_STATUS = 4,
    ARG_BUFFER_READ_RESULT_ERRNO = 5,
    ARG_BUFFER_WRITE_RESULT_ERRNO = 6,
    ARG_SPAWN_START_KIND = 7,
    ARG_SPAWN_PARENT_KIND_ERROR = 8,
};

enum pair_index {
    PAIR_WAIT = 0,
    PAIR_DISPATCH = 1,
    PAIR_SPAWN = 2,
    PAIR_RUNTIME_READY = 3,
    PAIR_RUNTIME_STOP = 4,
};

struct argument_key_t {
    u32 group;
    s64 first;
    s64 second;
};

struct wait_state_t {
    u64 started_ns;
    u64 mode;
};

struct dispatch_state_t {
    u64 started_ns;
    s64 fd;
    s64 events;
};

struct spawn_state_t {
    u64 started_ns;
    u64 kind;
};

struct spawn_key_t {
    u64 pid_tgid;
    u64 kind;
};

struct runtime_state_t {
    u64 started_ns;
    u64 role;
};

BPF_ARRAY(counters, u64, COUNTER_COUNT);
BPF_ARRAY(duration_histograms, u64, PAIR_COUNT * HISTOGRAM_BUCKETS);
BPF_ARRAY(buffer_bytes, u64, 2);
struct collection_window_t {
    u64 start_ns;
    u64 end_ns;
};
BPF_ARRAY(collection_window, struct collection_window_t, 1);
BPF_HASH(argument_counts, struct argument_key_t, u64, 1024);
BPF_HASH(wait_inflight, u64, struct wait_state_t, 4096);
BPF_HASH(dispatch_inflight, u64, struct dispatch_state_t, 4096);
BPF_HASH(spawn_inflight, struct spawn_key_t, struct spawn_state_t, 4096);
BPF_HASH(runtime_inflight, u64, struct runtime_state_t, 16);

static inline int collecting(void) {
    u32 key = 0;
    struct collection_window_t *window = collection_window.lookup(&key);
    u64 now = bpf_ktime_get_ns();
    return window != 0 && window->start_ns != 0 &&
        now >= window->start_ns && now < window->end_ns;
}

static inline void increment_counter(u32 key) {
    u64 *value = counters.lookup(&key);
    if (value != 0)
        __sync_fetch_and_add(value, 1);
}

static inline void record_argument(u32 group, s64 first, s64 second) {
    struct argument_key_t key = {};
    key.group = group;
    key.first = first;
    key.second = second;
    u64 zero = 0;
    u64 *count = argument_counts.lookup_or_try_init(&key, &zero);
    if (count == 0) {
        increment_counter(COUNTER_MAP_UPDATE_FAILURE);
        return;
    }
    __sync_fetch_and_add(count, 1);
}

static inline void record_duration(u32 pair, u64 started_ns) {
    u64 duration_us = (bpf_ktime_get_ns() - started_ns) / 1000;
    if (duration_us == 0)
        duration_us = 1;
    u32 bucket = bpf_log2l(duration_us);
    if (bucket >= HISTOGRAM_BUCKETS)
        bucket = HISTOGRAM_BUCKETS - 1;
    u32 key = pair * HISTOGRAM_BUCKETS + bucket;
    u64 *count = duration_histograms.lookup(&key);
    if (count != 0)
        __sync_fetch_and_add(count, 1);
}

static inline s64 result_class(s64 result) {
    if (result < 0)
        return -1;
    if (result == 0)
        return 0;
    return 1;
}

#ifdef SOMA_TRACE_RUNTIME
int trace_runtime_start(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u8 raw_role = 0;
    if (bpf_usdt_readarg(1, ctx, &raw_role) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    u64 role = raw_role;
    increment_counter(COUNTER_RUNTIME_START);
    record_argument(ARG_RUNTIME_START_ROLE, role, 0);
    struct runtime_state_t state = {.started_ns = bpf_ktime_get_ns(), .role = role};
    if (runtime_inflight.lookup(&role) != 0)
        increment_counter(COUNTER_RUNTIME_OVERWRITE);
    if (runtime_inflight.update(&role, &state) < 0)
        increment_counter(COUNTER_MAP_UPDATE_FAILURE);
    return 0;
}

int trace_runtime_ready(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u8 raw_role = 0;
    if (bpf_usdt_readarg(1, ctx, &raw_role) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    u64 role = raw_role;
    increment_counter(COUNTER_RUNTIME_READY);
    record_argument(ARG_RUNTIME_READY_ROLE, role, 0);
    struct runtime_state_t *state = runtime_inflight.lookup(&role);
    if (state == 0) {
        increment_counter(COUNTER_RUNTIME_ORPHAN_END);
        return 0;
    }
    record_duration(PAIR_RUNTIME_READY, state->started_ns);
    runtime_inflight.delete(&role);
    return 0;
}

int trace_runtime_stop(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u64 key = 256;
    increment_counter(COUNTER_RUNTIME_STOP);
    struct runtime_state_t state = {.started_ns = bpf_ktime_get_ns(), .role = key};
    if (runtime_inflight.lookup(&key) != 0)
        increment_counter(COUNTER_RUNTIME_OVERWRITE);
    if (runtime_inflight.update(&key, &state) < 0)
        increment_counter(COUNTER_MAP_UPDATE_FAILURE);
    return 0;
}

int trace_runtime_stopped(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u64 key = 256;
    increment_counter(COUNTER_RUNTIME_STOPPED);
    struct runtime_state_t *state = runtime_inflight.lookup(&key);
    if (state == 0) {
        increment_counter(COUNTER_RUNTIME_ORPHAN_END);
        return 0;
    }
    record_duration(PAIR_RUNTIME_STOP, state->started_ns);
    runtime_inflight.delete(&key);
    return 0;
}

#endif
#ifdef SOMA_TRACE_WAIT
int trace_wait_start(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u8 mode = 0;
    u64 key = bpf_get_current_pid_tgid();
    if (bpf_usdt_readarg(1, ctx, &mode) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    increment_counter(COUNTER_WAIT_START);
    record_argument(ARG_WAIT_START_MODE, mode, 0);
    struct wait_state_t state = {.started_ns = bpf_ktime_get_ns(), .mode = mode};
    if (wait_inflight.lookup(&key) != 0)
        increment_counter(COUNTER_WAIT_OVERWRITE);
    if (wait_inflight.update(&key, &state) < 0)
        increment_counter(COUNTER_MAP_UPDATE_FAILURE);
    return 0;
}

int trace_wait_done(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u8 outcome = 0;
    u64 key = bpf_get_current_pid_tgid();
    if (bpf_usdt_readarg(1, ctx, &outcome) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    increment_counter(COUNTER_WAIT_DONE);
    record_argument(ARG_WAIT_DONE_OUTCOME, outcome, 0);
    struct wait_state_t *state = wait_inflight.lookup(&key);
    if (state == 0) {
        increment_counter(COUNTER_WAIT_ORPHAN_DONE);
        return 0;
    }
    record_duration(PAIR_WAIT, state->started_ns);
    wait_inflight.delete(&key);
    return 0;
}

#endif
#ifdef SOMA_TRACE_DISPATCH
int trace_dispatch_start(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u64 token = 0;
    s32 fd = 0;
    s16 events = 0;
    if (bpf_usdt_readarg(1, ctx, &token) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    if (bpf_usdt_readarg(2, ctx, &fd) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    if (bpf_usdt_readarg(3, ctx, &events) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    increment_counter(COUNTER_DISPATCH_START);
    struct dispatch_state_t state = {
        .started_ns = bpf_ktime_get_ns(), .fd = fd, .events = events
    };
    if (dispatch_inflight.lookup(&token) != 0)
        increment_counter(COUNTER_DISPATCH_OVERWRITE);
    if (dispatch_inflight.update(&token, &state) < 0)
        increment_counter(COUNTER_MAP_UPDATE_FAILURE);
    return 0;
}

int trace_dispatch_done(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u64 token = 0;
    if (bpf_usdt_readarg(1, ctx, &token) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    increment_counter(COUNTER_DISPATCH_DONE);
    struct dispatch_state_t *state = dispatch_inflight.lookup(&token);
    if (state == 0) {
        increment_counter(COUNTER_DISPATCH_ORPHAN_DONE);
        return 0;
    }
    record_duration(PAIR_DISPATCH, state->started_ns);
    dispatch_inflight.delete(&token);
    return 0;
}

#endif
#ifdef SOMA_TRACE_FD
int trace_fd_register(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u8 kind = 0;
    s32 status = 0;
    if (bpf_usdt_readarg(2, ctx, &kind) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    if (bpf_usdt_readarg(3, ctx, &status) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    increment_counter(COUNTER_FD_REGISTER);
    record_argument(ARG_FD_REGISTER_KIND_STATUS, kind, status);
    return 0;
}

#endif
#ifdef SOMA_TRACE_BUFFER
static inline int record_buffer(u32 direction, s64 result, s64 error_number) {
    increment_counter(direction == 0 ? COUNTER_BUFFER_READ : COUNTER_BUFFER_WRITE);
    record_argument(
        direction == 0 ? ARG_BUFFER_READ_RESULT_ERRNO : ARG_BUFFER_WRITE_RESULT_ERRNO,
        result_class(result), error_number
    );
    if (result > 0) {
        u64 *bytes = buffer_bytes.lookup(&direction);
        if (bytes != 0)
            __sync_fetch_and_add(bytes, result);
    }
    return 0;
}

int trace_buffer_read(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    // BCC resolves USDT argument locations in the attached handler's context.
    // Keep decoding here; only the scalar aggregation may live in a helper.
    s64 result = 0;
    s32 error_number = 0;
    if (bpf_usdt_readarg(3, ctx, &result) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    if (bpf_usdt_readarg(4, ctx, &error_number) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    return record_buffer(0, result, error_number);
}

int trace_buffer_write(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    s64 result = 0;
    s32 error_number = 0;
    if (bpf_usdt_readarg(3, ctx, &result) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    if (bpf_usdt_readarg(4, ctx, &error_number) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    return record_buffer(1, result, error_number);
}

#endif
#ifdef SOMA_TRACE_SPAWN
int trace_spawn_start(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u8 kind = 0;
    if (bpf_usdt_readarg(1, ctx, &kind) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    // pipe-pane format expansion can synchronously spawn a nested format job.
    struct spawn_key_t key = {.pid_tgid = bpf_get_current_pid_tgid(), .kind = kind};
    increment_counter(COUNTER_SPAWN_START);
    record_argument(ARG_SPAWN_START_KIND, kind, 0);
    struct spawn_state_t state = {.started_ns = bpf_ktime_get_ns(), .kind = kind};
    if (spawn_inflight.lookup(&key) != 0)
        increment_counter(COUNTER_SPAWN_OVERWRITE);
    if (spawn_inflight.update(&key, &state) < 0)
        increment_counter(COUNTER_MAP_UPDATE_FAILURE);
    return 0;
}

int trace_spawn_parent(struct pt_regs *ctx) {
    if (!collecting()) return 0;
    u8 kind = 0;
    s32 error_number = 0;
    if (bpf_usdt_readarg(1, ctx, &kind) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    if (bpf_usdt_readarg(3, ctx, &error_number) != 0) {
        increment_counter(COUNTER_ARGUMENT_READ_FAILURE);
        return 0;
    }
    struct spawn_key_t key = {.pid_tgid = bpf_get_current_pid_tgid(), .kind = kind};
    increment_counter(COUNTER_SPAWN_PARENT);
    record_argument(ARG_SPAWN_PARENT_KIND_ERROR, kind, error_number);
    struct spawn_state_t *state = spawn_inflight.lookup(&key);
    if (state == 0) {
        increment_counter(COUNTER_SPAWN_ORPHAN_PARENT);
        return 0;
    }
    if (state->kind != kind)
        increment_counter(COUNTER_SPAWN_KIND_MISMATCH);
    record_duration(PAIR_SPAWN, state->started_ns);
    spawn_inflight.delete(&key);
    return 0;
}
#endif
"""


def positive_pid(value):
    pid = int(value)
    if pid <= 1:
        raise argparse.ArgumentTypeError("PID must be greater than 1")
    return pid


def bounded_duration(value):
    duration = float(value)
    if not 0 < duration <= MAX_DURATION_SECONDS:
        raise argparse.ArgumentTypeError(
            f"duration must be greater than 0 and at most {MAX_DURATION_SECONDS:g} seconds"
        )
    return duration


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--group", action="append", choices=PROBE_GROUPS,
        help="probe group to enable; repeatable, default: all (pairs stay together)",
    )
    parser.add_argument("--pid", type=positive_pid, required=True, help="owned Soma PID")
    parser.add_argument(
        "--duration",
        type=bounded_duration,
        required=True,
        help=f"sampling seconds, maximum {MAX_DURATION_SECONDS:g}",
    )
    parser.add_argument(
        "--output",
        type=Path,
        required=True,
        help="new output directory below this checkout's _ref/",
    )
    return parser.parse_args(argv)


def decode_bcc_string(value):
    if isinstance(value, bytes):
        return value.decode("utf-8", "surrogateescape")
    return str(value)


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def invoking_uid():
    if os.geteuid() == 0 and "SUDO_UID" in os.environ:
        return int(os.environ["SUDO_UID"])
    return os.geteuid()


def process_identity(pid):
    proc = Path("/proc") / str(pid)
    status = (proc / "status").read_text(encoding="utf-8")
    uid_line = next(line for line in status.splitlines() if line.startswith("Uid:"))
    real_uid = int(uid_line.split()[1])
    expected_uid = invoking_uid()
    if real_uid != expected_uid:
        raise PermissionError(
            f"PID {pid} is owned by uid {real_uid}, not invoking uid {expected_uid}"
        )

    stat = (proc / "stat").read_text(encoding="utf-8")
    close_paren = stat.rfind(")")
    if close_paren < 0:
        raise RuntimeError(f"cannot parse /proc/{pid}/stat")
    fields_from_state = stat[close_paren + 2 :].split()
    start_time_ticks = fields_from_state[19]
    executable = (proc / "exe").resolve(strict=True)
    return {
        "pid": pid,
        "real_uid": real_uid,
        "start_time_ticks": start_time_ticks,
        "executable": str(executable),
        "executable_sha256": sha256_file(executable),
    }


def validate_output_path(path):
    output = path.resolve(strict=False)
    ref_root = REF_ROOT.resolve(strict=True)
    try:
        output.relative_to(ref_root)
    except ValueError as error:
        raise ValueError(f"output must be below {ref_root}") from error
    if output == ref_root:
        raise ValueError("output must name a new directory below _ref/")
    if output.exists():
        raise FileExistsError(f"refusing to overwrite existing output: {output}")
    return output


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def argument_record(index, argument):
    dereferenced = hasattr(argument, "deref_offset")
    recognized = hasattr(argument, "constant") or hasattr(
        argument, "base_register_name"
    )
    if dereferenced:
        unsupported_reason = (
            "dereferenced operand: BCC readarg helpers do not propagate all "
            "bpf_probe_read_user failures"
        )
    elif decode_bcc_string(getattr(argument, "base_register_name", b"")).startswith("xmm"):
        unsupported_reason = "vector register: BCC generates zero instead of reading xmm"
    elif not recognized:
        unsupported_reason = "unrecognized operand metadata"
    else:
        unsupported_reason = None

    return {
        "index": index + 1,
        "size": int(argument.size),
        "signed": bool(argument.signed),
        "valid_flags": int(argument.valid),
        "operand": str(argument),
        "supported": unsupported_reason is None,
        "unsupported_reason": unsupported_reason,
    }


def available_probe_records(usdt):
    records = []
    for probe in usdt.enumerate_probes():
        locations = []
        for location_index in range(probe.num_locations):
            location = probe.get_location(location_index)
            locations.append(
                {
                    "index": location_index,
                    "address": int(location.address),
                    "binary": decode_bcc_string(location.bin_path),
                    "arguments": [
                        argument_record(argument_index, location.get_argument(argument_index))
                        for argument_index in range(probe.num_arguments)
                    ],
                }
            )
        records.append(
            {
                "provider": decode_bcc_string(probe.provider),
                "name": decode_bcc_string(probe.name),
                "binary": decode_bcc_string(probe.bin_path),
                "num_arguments": int(probe.num_arguments),
                "num_locations": int(probe.num_locations),
                "locations": locations,
            }
        )
    return sorted(records, key=lambda item: (item["provider"], item["name"], item["binary"]))


def normalized_binary(path):
    return os.path.realpath(path)


def contract_report(available, target_executable):
    target_binary = normalized_binary(target_executable)
    required = []
    validation_errors = []
    for name, arguments in PROBE_CONTRACT.items():
        matches = [
            item
            for item in available
            if item["provider"] == PROVIDER and item["name"] == name
        ]
        probe_errors = []
        if not matches:
            probe_errors.append("missing required probe")
        elif len(matches) > 1:
            probe_errors.append(
                f"duplicate {PROVIDER}:{name} records: {len(matches)}"
            )
        else:
            record = matches[0]
            origins = {normalized_binary(record["binary"])}
            origins.update(
                normalized_binary(location["binary"])
                for location in record["locations"]
            )
            if len(origins) > 1:
                probe_errors.append(
                    f"multiple origins for {PROVIDER}:{name}: {sorted(origins)}"
                )
            if origins != {target_binary}:
                probe_errors.append(
                    f"probe origin does not match target executable {target_binary}: "
                    f"{sorted(origins)}"
                )
            if record["num_locations"] < 1:
                probe_errors.append("probe has no locations")
            if record["num_arguments"] != len(arguments):
                probe_errors.append(
                    f"argument count {record['num_arguments']} != {len(arguments)}"
                )

            for location in record["locations"]:
                if len(location["arguments"]) != len(arguments):
                    probe_errors.append(
                        f"location {location['index']} argument count "
                        f"{len(location['arguments'])} != {len(arguments)}"
                    )
                    continue
                for expected, observed in zip(arguments, location["arguments"]):
                    argument_name, argument_type = expected
                    layout = TYPE_LAYOUT[argument_type]
                    if observed["size"] != layout["size"]:
                        probe_errors.append(
                            f"location {location['index']} argument {argument_name} width "
                            f"{observed['size']} != {layout['size']}"
                        )
                    if observed["signed"] != layout["signed"]:
                        probe_errors.append(
                            f"location {location['index']} argument {argument_name} "
                            f"signedness {observed['signed']} != {layout['signed']}"
                        )
                    if not observed["supported"]:
                        probe_errors.append(
                            f"location {location['index']} argument {argument_name} "
                            f"uses unsupported {observed['unsupported_reason']}"
                        )

        required.append(
            {
                "provider": PROVIDER,
                "name": name,
                "arguments": [
                    {
                        "name": argument_name,
                        "type": argument_type,
                        **TYPE_LAYOUT[argument_type],
                    }
                    for argument_name, argument_type in arguments
                ],
                "available": bool(matches),
                "record_count": len(matches),
                "valid": not probe_errors,
                "validation_errors": probe_errors,
            }
        )
        validation_errors.extend(f"{PROVIDER}:{name}: {error}" for error in probe_errors)

    missing = [item["name"] for item in required if not item["available"]]
    ambiguous = sorted(
        {
            item["name"]
            for item in available
            if item["name"] in PROBE_CONTRACT and item["provider"] != PROVIDER
        }
    )
    return {
        "schema": 1,
        "provider": PROVIDER,
        "target_executable": target_binary,
        "required": required,
        "available": available,
        "missing_required": missing,
        "ambiguous_names_from_other_providers": ambiguous,
        "validation_errors": validation_errors,
        "valid": not validation_errors,
    }


def table_array_value(table, index):
    return int(table[ctypes.c_int(index)].value)


def histogram_label(bucket):
    return f"{1 << bucket}-{(1 << (bucket + 1)) - 1}us"


def summarize_bpf(bpf):
    counters = {
        name: table_array_value(bpf["counters"], index)
        for index, name in enumerate(COUNTER_NAMES)
    }

    arguments = []
    for key, value in bpf["argument_counts"].items():
        group = int(key.group)
        if group not in ARGUMENT_GROUPS:
            raise ValueError(f"unknown argument group in BPF map: {group}")
        arguments.append(
            {
                "group": ARGUMENT_GROUPS[group],
                "first": int(key.first),
                "second": int(key.second),
                "count": int(value.value),
            }
        )
    arguments.sort(key=lambda item: (item["group"], item["first"], item["second"]))

    histogram_table = bpf["duration_histograms"]
    histograms = {}
    for pair_index, pair_name in enumerate(PAIR_NAMES):
        buckets = {}
        for bucket in range(HISTOGRAM_BUCKETS):
            count = table_array_value(
                histogram_table, pair_index * HISTOGRAM_BUCKETS + bucket
            )
            if count:
                buckets[histogram_label(bucket)] = count
        histograms[pair_name] = buckets

    incomplete = {
        "wait": [
            {
                "pid_tgid": int(key.value),
                "started_ns": int(value.started_ns),
                "mode": int(value.mode),
            }
            for key, value in bpf["wait_inflight"].items()
        ],
        "dispatch": [
            {
                "token": int(key.value),
                "started_ns": int(value.started_ns),
                "fd": int(value.fd),
                "events": int(value.events),
            }
            for key, value in bpf["dispatch_inflight"].items()
        ],
        "spawn": [
            {
                "pid_tgid": int(key.pid_tgid),
                "started_ns": int(value.started_ns),
                "kind": int(value.kind),
            }
            for key, value in bpf["spawn_inflight"].items()
        ],
        "runtime": [
            {
                "correlation_key": int(key.value),
                "started_ns": int(value.started_ns),
                "role": int(value.role),
            }
            for key, value in bpf["runtime_inflight"].items()
        ],
    }
    for values in incomplete.values():
        values.sort(key=lambda item: tuple(item.values()))

    return {
        "counters": counters,
        "argument_counts": arguments,
        "duration_histograms_log2_us": histograms,
        "buffer_positive_bytes": {
            "read": table_array_value(bpf["buffer_bytes"], 0),
            "write": table_array_value(bpf["buffer_bytes"], 1),
        },
        "incomplete_pairs": incomplete,
        "incomplete_pair_count": sum(len(values) for values in incomplete.values()),
        "map_limits": {
            "argument_counts": 1024,
            "wait_inflight": 4096,
            "dispatch_inflight": 4096,
            "spawn_inflight": 4096,
            "runtime_inflight": 16,
        },
    }


class StopRequest:
    def __init__(self):
        self.signal_number = None

    def handle(self, signal_number, _frame):
        self.signal_number = signal_number


def install_stop_handlers(stop_request):
    return {
        signal_number: signal.signal(signal_number, stop_request.handle)
        for signal_number in (signal.SIGINT, signal.SIGTERM)
    }


def restore_stop_handlers(previous_handlers):
    for signal_number, previous in previous_handlers.items():
        signal.signal(signal_number, previous)


def sample_until_deadline(pid, duration, stop_request):
    deadline = time.monotonic() + duration
    while time.monotonic() < deadline and stop_request.signal_number is None:
        if not (Path("/proc") / str(pid)).exists():
            return "target_exited"
        time.sleep(min(0.2, max(0.0, deadline - time.monotonic())))
    if stop_request.signal_number is not None:
        return "interrupted"
    return "duration_complete"


def write_terminal_metadata(output, metadata, status):
    metadata["finished_wall_ns"] = time.time_ns()
    metadata["status"] = status
    write_json(output / "metadata.json", metadata)


def write_failure(output, metadata, stage, error):
    metadata["failure_stage"] = stage
    write_terminal_metadata(output, metadata, "failed")
    write_json(
        output / "failure.json",
        {
            "schema": 1,
            "stage": stage,
            "error_type": type(error).__name__,
            "error": str(error),
        },
    )


def detach_uprobes(bpf):
    for event in list(bpf.uprobe_fds):
        bpf.detach_uprobe_event(event)


def integrity_failures(raw_summary):
    counters = raw_summary["counters"]
    return {
        name: counters[name]
        for name in INTEGRITY_COUNTERS
        if counters[name] != 0
    }


def result_status(completion, identity_stable, raw_summary):
    if completion in ("interrupted", "target_exited"):
        return completion
    if not identity_stable:
        return "target_identity_changed"
    if integrity_failures(raw_summary):
        return "integrity_failure"
    return completion


def result_exit_code(status, signal_number=None):
    if status == "duration_complete":
        return 0
    if status == "interrupted":
        return 128 + (signal_number or signal.SIGINT)
    if status in ("target_exited", "target_identity_changed"):
        return 4
    if status == "integrity_failure":
        return 5
    return 1


def run(args):
    output = validate_output_path(args.output)
    identity_before = process_identity(args.pid)
    output.mkdir(parents=True, exist_ok=False)
    started_wall_ns = time.time_ns()
    groups = tuple(dict.fromkeys(args.group or PROBE_GROUPS))
    selected_probes = {
        name: handler for name, handler in HANDLERS.items()
        if name.split("-", 1)[0] in groups
    }
    metadata = {
        "schema": 1,
        "collector": "collect-soma-usdt-bcc.py",
        "provider": PROVIDER,
        "pid": args.pid,
        "requested_duration_seconds": args.duration,
        "started_wall_ns": started_wall_ns,
        "target_before": identity_before,
        "enabled_probes": list(selected_probes),
        "observer": {
            "pid_scoped": True,
            "in_kernel_map_aggregation": True,
            "event_stream": False,
            "payload_capture": False,
        },
    }
    write_json(output / "metadata.json", metadata)

    stop_request = StopRequest()
    previous_handlers = install_stop_handlers(stop_request)
    bpf = None
    try:
        try:
            import bcc
        except Exception as error:  # noqa: BLE001 - persist dependency failure
            write_failure(output, metadata, "import_bcc", error)
            return 1

        metadata["bcc"] = {"version": bcc.__version__}
        write_json(output / "metadata.json", metadata)

        try:
            usdt = bcc.USDT(pid=args.pid)
            contract = contract_report(
                available_probe_records(usdt), identity_before["executable"]
            )
            write_json(output / "probe-contract.json", contract)
            if not contract["valid"]:
                error = RuntimeError(
                    "required soma USDT probe locations do not match the contract; "
                    "see probe-contract.json"
                )
                write_failure(output, metadata, "validate_probe_contract", error)
                return 3

            for name, handler in selected_probes.items():
                usdt.enable_probe(probe=f"{PROVIDER}:{name}", fn_name=handler)

            generated_readers = usdt.get_text()
            readers_path = output / "bcc-usdt-readers.c"
            readers_path.write_text(generated_readers, encoding="utf-8")
            metadata["bcc"]["generated_usdt_reader"] = {
                "path": readers_path.name,
                "sha256": sha256_file(readers_path),
                "bytes": readers_path.stat().st_size,
            }
            write_json(output / "metadata.json", metadata)

            attaching_started_monotonic_ns = time.monotonic_ns()
            defines = "\n".join(f"#define SOMA_TRACE_{group.upper()}" for group in groups)
            bpf = bcc.BPF(text=defines + "\n" + BPF_SOURCE, usdt_contexts=[usdt])
            sampled_monotonic_ns = time.monotonic_ns()
            deadline_ns = sampled_monotonic_ns + int(args.duration * 1e9)
            window = bpf["collection_window"]
            window[ctypes.c_int(0)] = window.Leaf(sampled_monotonic_ns, deadline_ns)
        except Exception as error:  # noqa: BLE001 - persist attach/compiler failures
            write_failure(output, metadata, "attach", error)
            return 1

        print(
            json.dumps(
                {
                    "event": "ready",
                    "pid": args.pid,
                    "collector_pid": os.getpid(),
                    "sampling_started_monotonic_ns": sampled_monotonic_ns,
                }
            ),
            flush=True,
        )
        completion = sample_until_deadline(args.pid, args.duration, stop_request)

        try:
            finished_monotonic_ns = min(time.monotonic_ns(), deadline_ns)
            window[ctypes.c_int(0)] = window.Leaf(
                sampled_monotonic_ns, finished_monotonic_ns
            )
            detach_uprobes(bpf)
            detached_monotonic_ns = time.monotonic_ns()
            raw_summary = summarize_bpf(bpf)
        except Exception as error:  # noqa: BLE001 - preserve detach/map failures
            write_failure(output, metadata, "detach_or_summarize", error)
            return 1

        try:
            bpf.cleanup()
            bpf = None
        except Exception as error:  # noqa: BLE001 - cleanup is part of collection
            write_failure(output, metadata, "cleanup", error)
            return 1

        try:
            identity_after = process_identity(args.pid)
            identity_stable = identity_after == identity_before
        except (FileNotFoundError, ProcessLookupError):
            identity_after = None
            identity_stable = False
        except Exception as error:  # noqa: BLE001 - preserve identity failure detail
            identity_after = {"error_type": type(error).__name__, "error": str(error)}
            identity_stable = False

        status = result_status(completion, identity_stable, raw_summary)
        summary = {
            "schema": 1,
            "status": status,
            "completion_reason": completion,
            "integrity_failures": integrity_failures(raw_summary),
            "pid": args.pid,
            "target_identity_stable": identity_stable,
            "target_before": identity_before,
            "target_after": identity_after,
            "collection_attaching_started_monotonic_ns": attaching_started_monotonic_ns,
            "sampling_started_monotonic_ns": sampled_monotonic_ns,
            "collection_detached_monotonic_ns": detached_monotonic_ns,
            "sampling_finished_monotonic_ns": finished_monotonic_ns,
            "actual_duration_seconds": (
                finished_monotonic_ns - sampled_monotonic_ns
            )
            / 1e9,
            "raw_aggregates": raw_summary,
        }
        write_json(output / "summary.json", summary)
        write_terminal_metadata(output, metadata, status)

        if stop_request.signal_number is not None and status != "interrupted":
            status = "interrupted"
            summary["status"] = status
            summary["completion_reason"] = status
            write_json(output / "summary.json", summary)
            write_terminal_metadata(output, metadata, status)
        return result_exit_code(status, stop_request.signal_number)
    finally:
        if bpf is not None:
            try:
                bpf.cleanup()
            except Exception as cleanup_error:  # noqa: BLE001 - retain cleanup evidence
                metadata["cleanup_error"] = {
                    "error_type": type(cleanup_error).__name__,
                    "error": str(cleanup_error),
                }
                write_terminal_metadata(output, metadata, "failed")
        restore_stop_handlers(previous_handlers)


def main(argv=None):
    args = parse_args(argv)
    try:
        return run(args)
    except (FileExistsError, FileNotFoundError, PermissionError, ValueError) as error:
        raise SystemExit(f"error: {error}") from error


if __name__ == "__main__":
    raise SystemExit(main())

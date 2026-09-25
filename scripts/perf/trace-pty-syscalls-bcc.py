#!/usr/bin/env python3
"""Trace one server PID and one PTY FD with BCC tracepoints."""

import argparse
import ctypes
import errno
import hashlib
import json
import os
import re
import select
import sys
import time
from functools import reduce
from operator import or_
from pathlib import Path

TRACEPOINTS = (
    ("syscalls", "sys_enter_read"),
    ("syscalls", "sys_exit_read"),
    ("syscalls", "sys_enter_readv"),
    ("syscalls", "sys_exit_readv"),
    ("sched", "sched_switch"),
)
OPTIONAL_TRACEPOINTS = (("sched", "sched_wakeup"),)

BPF_SOURCE = r"""
#include <linux/sched.h>

#define TARGET_PID __TARGET_PID__
#define TARGET_TID __TARGET_TID__
#define TARGET_FD __TARGET_FD__
#define SYSCALL_READ 0
#define SYSCALL_READV 1
#define SYSCALL_COUNT 2
#define MAX_IOVECS 8
#define SIZE_BUCKETS 9
#define LATENCY_BUCKETS 32
#define SWITCH_CLASSES 4
#define SWITCH_SCOPES 3
#define STATE_MASK __STATE_MASK__ULL
#define PREEMPT_MARKER __PREEMPT_MARKER__ULL

enum request_status {
    REQUEST_SUPPORTED = 0,
    REQUEST_ZERO_VLEN = 1,
    REQUEST_TOO_MANY_IOVECS = 2,
    REQUEST_READ_FAULT = 3,
    REQUEST_CAPACITY_OVERFLOW = 4,
    REQUEST_STATUS_COUNT = 5,
};

enum switch_class {
    SWITCH_RUNNABLE = 0,
    SWITCH_PREEMPT = 1,
    SWITCH_SLEEP = 2,
    SWITCH_UNCLASSIFIED = 3,
};

enum switch_scope {
    SCOPE_WINDOW = 0,
    SCOPE_READ = 1,
    SCOPE_READV = 2,
};

struct trace_iovec {
    void *iov_base;
    unsigned long iov_len;
};

struct inflight_t {
    u64 started_ns;
    u64 offcpu_started_ns;
    u64 wakeup_ns;
    u64 offcpu_ns;
    u64 request_capacity;
    s64 offcpu_prev_state;
    s32 offcpu_stack_id;
    u32 switches;
    u32 syscall;
    u32 request_status;
    u32 offcpu_class;
    s32 fd;
};

struct syscall_aggregate_t {
    u64 count;
    u64 positive_count;
    u64 eof_count;
    u64 error_count;
    u64 returned_bytes;
    u64 offcpu_ns;
    u64 duration_ns;
    u32 switches;
    u32 switched_calls;
};

struct request_aggregate_t {
    u64 count;
    u64 positive_count;
    u64 returned_bytes;
    u64 tiny_return_count;
    u64 duration_ns;
    u64 offcpu_ns;
    u64 switches;
};

struct state_aggregate_t {
    u64 count;
    u64 completed_intervals;
    u64 duration_ns;
    u64 sleep_to_wakeup_ns;
    u64 wakeup_to_switchin_ns;
    u64 intervals_with_wakeup;
    u64 intervals_without_wakeup;
};

struct raw_state_key_t {
    s64 raw_state;
    u32 scope;
};

struct stack_key_t {
    s32 stack_id;
    u32 switch_class;
    u32 syscall;
};

struct error_key_t {
    s32 error_number;
    u32 syscall;
};

struct unsupported_key_t {
    u64 vlen;
    u32 status;
};

struct window_t {
    u64 offcpu_started_ns;
    u64 wakeup_ns;
    s64 offcpu_prev_state;
    u32 offcpu_class;
};

BPF_ARRAY(enabled, u32, 1);
BPF_ARRAY(counters, u64, 10);
BPF_ARRAY(window, struct window_t, 1);
BPF_HASH(inflight, u32, struct inflight_t);
BPF_ARRAY(syscall_totals, struct syscall_aggregate_t, SYSCALL_COUNT);
BPF_ARRAY(latency_histogram, u64, SYSCALL_COUNT * LATENCY_BUCKETS);
BPF_ARRAY(return_histogram, u64, SYSCALL_COUNT * SIZE_BUCKETS);
BPF_ARRAY(request_histogram, u64, SIZE_BUCKETS);
BPF_ARRAY(request_return_histogram, u64, SIZE_BUCKETS * SIZE_BUCKETS);
BPF_ARRAY(request_status_counts, u64, REQUEST_STATUS_COUNT);
BPF_ARRAY(request_bucket_totals, struct request_aggregate_t, SIZE_BUCKETS);
BPF_HASH(request_capacities, u64, struct request_aggregate_t, 32768);
BPF_HASH(error_counts, struct error_key_t, u64, 64);
BPF_HASH(unsupported_shapes, struct unsupported_key_t, u64, 64);
BPF_ARRAY(switch_class_totals, struct state_aggregate_t,
          SWITCH_SCOPES * SWITCH_CLASSES);
BPF_HASH(raw_switch_states, struct raw_state_key_t, struct state_aggregate_t, 128);
BPF_HASH(stack_totals, struct stack_key_t, struct state_aggregate_t, 16384);
BPF_STACK_TRACE(kernel_stacks, 16384);

static inline int tracing_enabled(void) {
    u32 key = 0;
    u32 *value = enabled.lookup(&key);
    return value != 0 && *value != 0;
}

static inline void increment_counter(u32 key) {
    u64 *value = counters.lookup(&key);
    if (value != 0)
        __sync_fetch_and_add(value, 1);
}

static inline void add_value(u64 *value, u64 amount) {
    __sync_fetch_and_add(value, amount);
}

static inline u32 size_bucket(u64 value) {
    if (value <= 1)
        return value;
    if (value <= 7)
        return 2;
    if (value <= 63)
        return 3;
    if (value <= 255)
        return 4;
    if (value <= 1023)
        return 5;
    if (value <= 4095)
        return 6;
    if (value <= 16383)
        return 7;
    return 8;
}

static inline u32 latency_bucket(u64 duration_ns) {
    u64 duration_us = duration_ns / 1000;
    if (duration_us == 0)
        duration_us = 1;
    u32 bucket = bpf_log2l(duration_us);
    return bucket < LATENCY_BUCKETS ? bucket : LATENCY_BUCKETS - 1;
}

static inline u32 classify_switch(s64 raw_state) {
    u64 state = (u64)raw_state;
    if (state & PREEMPT_MARKER)
        return SWITCH_PREEMPT;
    if ((state & STATE_MASK) == 0)
        return SWITCH_RUNNABLE;
    if ((state & ~(STATE_MASK | PREEMPT_MARKER)) == 0)
        return SWITCH_SLEEP;
    return SWITCH_UNCLASSIFIED;
}

static inline u32 syscall_scope(u32 syscall) {
    return syscall == SYSCALL_READ ? SCOPE_READ : SCOPE_READV;
}

static inline u32 syscall_switch_counter(u32 syscall, u32 switch_in) {
    if (syscall == SYSCALL_READ)
        return switch_in ? 9 : 8;
    return switch_in ? 7 : 6;
}

static inline struct state_aggregate_t *state_aggregate(
    s64 raw_state, u32 scope, u32 switch_class
) {
    struct raw_state_key_t raw_key = {
        .raw_state = raw_state,
        .scope = scope,
    };
    struct state_aggregate_t zero = {};
    struct state_aggregate_t *raw =
        raw_switch_states.lookup_or_try_init(&raw_key, &zero);
    if (raw == 0)
        increment_counter(5);

    u32 class_key = scope * SWITCH_CLASSES + switch_class;
    struct state_aggregate_t *classified = switch_class_totals.lookup(&class_key);
    if (classified == 0)
        increment_counter(5);
    return raw;
}

static inline void record_switch_out(s64 raw_state, u32 scope, u32 switch_class) {
    struct state_aggregate_t *raw = state_aggregate(raw_state, scope, switch_class);
    if (raw != 0)
        add_value(&raw->count, 1);
    u32 class_key = scope * SWITCH_CLASSES + switch_class;
    struct state_aggregate_t *classified = switch_class_totals.lookup(&class_key);
    if (classified != 0)
        add_value(&classified->count, 1);
}

static inline void complete_state_aggregate(
    struct state_aggregate_t *aggregate,
    u64 started_ns,
    u64 wakeup_ns,
    u64 now
) {
    if (aggregate == 0)
        return;
    add_value(&aggregate->completed_intervals, 1);
    add_value(&aggregate->duration_ns, now - started_ns);
    if (wakeup_ns != 0 && wakeup_ns >= started_ns && wakeup_ns <= now) {
        add_value(&aggregate->sleep_to_wakeup_ns, wakeup_ns - started_ns);
        add_value(&aggregate->wakeup_to_switchin_ns, now - wakeup_ns);
        add_value(&aggregate->intervals_with_wakeup, 1);
    } else {
        add_value(&aggregate->intervals_without_wakeup, 1);
    }
}

static inline void record_switch_in(
    s64 raw_state,
    u32 scope,
    u32 switch_class,
    u64 started_ns,
    u64 wakeup_ns,
    u64 now
) {
    struct raw_state_key_t raw_key = {
        .raw_state = raw_state,
        .scope = scope,
    };
    struct state_aggregate_t *raw = raw_switch_states.lookup(&raw_key);
    complete_state_aggregate(raw, started_ns, wakeup_ns, now);
    u32 class_key = scope * SWITCH_CLASSES + switch_class;
    struct state_aggregate_t *classified = switch_class_totals.lookup(&class_key);
    complete_state_aggregate(classified, started_ns, wakeup_ns, now);
}

static inline void record_stack_out(
    void *ctx, struct inflight_t *state, u32 switch_class
) {
    s32 stack_id = kernel_stacks.get_stackid(ctx, 0);
    state->offcpu_stack_id = stack_id;
    if (stack_id < 0)
        increment_counter(4);
    struct stack_key_t key = {
        .stack_id = stack_id,
        .switch_class = switch_class,
        .syscall = state->syscall,
    };
    struct state_aggregate_t zero = {};
    struct state_aggregate_t *aggregate = stack_totals.lookup_or_try_init(&key, &zero);
    if (aggregate == 0) {
        increment_counter(5);
        return;
    }
    add_value(&aggregate->count, 1);
}

static inline void complete_stack(
    struct inflight_t *state, u64 now
) {
    struct stack_key_t key = {
        .stack_id = state->offcpu_stack_id,
        .switch_class = state->offcpu_class,
        .syscall = state->syscall,
    };
    struct state_aggregate_t *aggregate = stack_totals.lookup(&key);
    complete_state_aggregate(
        aggregate, state->offcpu_started_ns, state->wakeup_ns, now
    );
}

static inline void record_unsupported_shape(u64 vlen, u32 status) {
    struct unsupported_key_t key = {
        .vlen = vlen,
        .status = status,
    };
    u64 zero = 0;
    u64 *count = unsupported_shapes.lookup_or_try_init(&key, &zero);
    if (count == 0) {
        increment_counter(5);
        return;
    }
    add_value(count, 1);
}

static inline void readv_capacity(
    const struct trace_iovec *iovecs,
    u64 vlen,
    struct inflight_t *state
) {
    if (vlen == 0) {
        state->request_status = REQUEST_ZERO_VLEN;
        record_unsupported_shape(vlen, state->request_status);
        return;
    }
    if (vlen > MAX_IOVECS) {
        state->request_status = REQUEST_TOO_MANY_IOVECS;
        record_unsupported_shape(vlen, state->request_status);
        return;
    }

    u64 capacity = 0;
#pragma unroll
    for (int index = 0; index < MAX_IOVECS; index++) {
        if ((u64)index < vlen) {
            struct trace_iovec iovec = {};
            if (bpf_probe_read_user(
                    &iovec, sizeof(iovec), &iovecs[index]
                ) != 0) {
                state->request_status = REQUEST_READ_FAULT;
                record_unsupported_shape(vlen, state->request_status);
                return;
            }
            if (~0ULL - capacity < iovec.iov_len) {
                state->request_status = REQUEST_CAPACITY_OVERFLOW;
                record_unsupported_shape(vlen, state->request_status);
                return;
            }
            capacity += iovec.iov_len;
        }
    }
    state->request_status = REQUEST_SUPPORTED;
    state->request_capacity = capacity;
}

static inline int trace_enter(
    s32 fd, u32 syscall, const struct trace_iovec *iovecs, u64 vlen
) {
    u64 pid_tgid = bpf_get_current_pid_tgid();
    u32 tgid = pid_tgid >> 32;
    u32 tid = pid_tgid;
    if (!tracing_enabled() || tgid != TARGET_PID || fd != TARGET_FD)
        return 0;

    struct inflight_t state = {};
    state.started_ns = bpf_ktime_get_ns();
    state.syscall = syscall;
    state.fd = fd;
    state.offcpu_stack_id = -1;
    if (syscall == SYSCALL_READV)
        readv_capacity(iovecs, vlen, &state);
    if (inflight.update(&tid, &state) < 0)
        increment_counter(5);
    return 0;
}

static inline void aggregate_error(u32 syscall, s64 ret) {
    struct error_key_t key = {
        .error_number = -ret,
        .syscall = syscall,
    };
    u64 zero = 0;
    u64 *count = error_counts.lookup_or_try_init(&key, &zero);
    if (count == 0) {
        increment_counter(5);
        return;
    }
    add_value(count, 1);
}

static inline void aggregate_request(
    struct inflight_t *state, s64 ret, u64 duration_ns
) {
    u32 status = state->request_status;
    u64 *status_count = request_status_counts.lookup(&status);
    if (status_count != 0)
        add_value(status_count, 1);
    if (status != REQUEST_SUPPORTED)
        return;

    u32 request_bucket = size_bucket(state->request_capacity);
    u64 *request_histogram_count = request_histogram.lookup(&request_bucket);
    if (request_histogram_count != 0)
        add_value(request_histogram_count, 1);

    struct request_aggregate_t *bucket = request_bucket_totals.lookup(&request_bucket);
    struct request_aggregate_t zero = {};
    u64 capacity = state->request_capacity;
    struct request_aggregate_t *exact =
        request_capacities.lookup_or_try_init(&capacity, &zero);
    if (exact == 0)
        increment_counter(5);

    if (bucket != 0) {
        add_value(&bucket->count, 1);
        add_value(&bucket->duration_ns, duration_ns);
        add_value(&bucket->offcpu_ns, state->offcpu_ns);
        add_value(&bucket->switches, state->switches);
        if (ret > 0) {
            add_value(&bucket->positive_count, 1);
            add_value(&bucket->returned_bytes, ret);
            if (ret <= 7)
                add_value(&bucket->tiny_return_count, 1);
        }
    }
    if (exact != 0) {
        add_value(&exact->count, 1);
        add_value(&exact->duration_ns, duration_ns);
        add_value(&exact->offcpu_ns, state->offcpu_ns);
        add_value(&exact->switches, state->switches);
        if (ret > 0) {
            add_value(&exact->positive_count, 1);
            add_value(&exact->returned_bytes, ret);
            if (ret <= 7)
                add_value(&exact->tiny_return_count, 1);
        }
    }

    if (ret > 0) {
        u32 return_bucket = size_bucket(ret);
        u32 joint_key = request_bucket * SIZE_BUCKETS + return_bucket;
        u64 *joint = request_return_histogram.lookup(&joint_key);
        if (joint != 0)
            add_value(joint, 1);
    }
}

static inline int trace_exit(s64 ret, u32 syscall) {
    u64 pid_tgid = bpf_get_current_pid_tgid();
    u32 tgid = pid_tgid >> 32;
    u32 tid = pid_tgid;
    if (tgid != TARGET_PID)
        return 0;

    struct inflight_t *state = inflight.lookup(&tid);
    if (state == 0 || state->syscall != syscall)
        return 0;

    u64 duration_ns = bpf_ktime_get_ns() - state->started_ns;
    struct syscall_aggregate_t *aggregate = syscall_totals.lookup(&syscall);
    if (aggregate != 0) {
        add_value(&aggregate->count, 1);
        add_value(&aggregate->duration_ns, duration_ns);
        add_value(&aggregate->offcpu_ns, state->offcpu_ns);
        __sync_fetch_and_add(&aggregate->switches, state->switches);
        if (state->switches != 0)
            __sync_fetch_and_add(&aggregate->switched_calls, 1);
        if (ret > 0) {
            add_value(&aggregate->positive_count, 1);
            add_value(&aggregate->returned_bytes, ret);
        } else if (ret == 0) {
            add_value(&aggregate->eof_count, 1);
        } else {
            add_value(&aggregate->error_count, 1);
            aggregate_error(syscall, ret);
        }
    }
    u32 latency_key = syscall * LATENCY_BUCKETS + latency_bucket(duration_ns);
    u64 *latency_count = latency_histogram.lookup(&latency_key);
    if (latency_count != 0)
        add_value(latency_count, 1);
    if (ret > 0) {
        u32 return_key = syscall * SIZE_BUCKETS + size_bucket(ret);
        u64 *return_count = return_histogram.lookup(&return_key);
        if (return_count != 0)
            add_value(return_count, 1);
    }
    if (syscall == SYSCALL_READV)
        aggregate_request(state, ret, duration_ns);
    inflight.delete(&tid);
    return 0;
}

TRACEPOINT_PROBE(syscalls, sys_enter_read) {
    return trace_enter(args->fd, SYSCALL_READ, 0, 0);
}

TRACEPOINT_PROBE(syscalls, sys_exit_read) {
    return trace_exit(args->ret, SYSCALL_READ);
}

TRACEPOINT_PROBE(syscalls, sys_enter_readv) {
    return trace_enter(
        args->fd,
        SYSCALL_READV,
        (const struct trace_iovec *)args->vec,
        args->vlen
    );
}

TRACEPOINT_PROBE(syscalls, sys_exit_readv) {
    return trace_exit(args->ret, SYSCALL_READV);
}

TRACEPOINT_PROBE(sched, sched_switch) {
    if (!tracing_enabled())
        return 0;

    u64 now = bpf_ktime_get_ns();
    u32 key = 0;
    if (args->prev_pid == TARGET_TID) {
        increment_counter(0);
        s64 raw_state = args->prev_state;
        u32 switch_class = classify_switch(raw_state);
        record_switch_out(raw_state, SCOPE_WINDOW, switch_class);

        struct window_t *window_state = window.lookup(&key);
        if (window_state != 0 && window_state->offcpu_started_ns == 0) {
            window_state->offcpu_started_ns = now;
            window_state->wakeup_ns = 0;
            window_state->offcpu_prev_state = raw_state;
            window_state->offcpu_class = switch_class;
        }

        u32 tid = TARGET_TID;
        struct inflight_t *state = inflight.lookup(&tid);
        if (state != 0 && state->offcpu_started_ns == 0) {
            state->offcpu_started_ns = now;
            state->wakeup_ns = 0;
            state->offcpu_prev_state = raw_state;
            state->offcpu_class = switch_class;
            state->switches += 1;
            record_switch_out(
                raw_state, syscall_scope(state->syscall), switch_class
            );
            record_stack_out(args, state, switch_class);
            increment_counter(syscall_switch_counter(state->syscall, 0));
        }
    }

    if (args->next_pid == TARGET_TID) {
        increment_counter(1);
        struct window_t *window_state = window.lookup(&key);
        if (window_state != 0 && window_state->offcpu_started_ns != 0) {
            record_switch_in(
                window_state->offcpu_prev_state,
                SCOPE_WINDOW,
                window_state->offcpu_class,
                window_state->offcpu_started_ns,
                window_state->wakeup_ns,
                now
            );
            window_state->offcpu_started_ns = 0;
            window_state->wakeup_ns = 0;
        }

        u32 tid = TARGET_TID;
        struct inflight_t *state = inflight.lookup(&tid);
        if (state != 0 && state->offcpu_started_ns != 0) {
            state->offcpu_ns += now - state->offcpu_started_ns;
            record_switch_in(
                state->offcpu_prev_state,
                syscall_scope(state->syscall),
                state->offcpu_class,
                state->offcpu_started_ns,
                state->wakeup_ns,
                now
            );
            complete_stack(state, now);
            increment_counter(syscall_switch_counter(state->syscall, 1));
            state->offcpu_started_ns = 0;
            state->wakeup_ns = 0;
        }
    }
    return 0;
}

__SCHED_WAKEUP_PROBE__
"""

SCHED_WAKEUP_PROBE = r"""
TRACEPOINT_PROBE(sched, sched_wakeup) {
    if (!tracing_enabled() || args->pid != TARGET_TID)
        return 0;

    increment_counter(2);
    u64 now = bpf_ktime_get_ns();
    u32 key = 0;
    struct window_t *window_state = window.lookup(&key);
    if (window_state != 0 && window_state->offcpu_started_ns != 0) {
        if (window_state->wakeup_ns == 0)
            window_state->wakeup_ns = now;
        else
            increment_counter(3);
    }

    u32 tid = TARGET_TID;
    struct inflight_t *state = inflight.lookup(&tid);
    if (state != 0 && state->offcpu_started_ns != 0) {
        if (state->wakeup_ns == 0)
            state->wakeup_ns = now;
        else
            increment_counter(3);
    }
    return 0;
}
"""

SIZE_BUCKET_LABELS = (
    "0",
    "1",
    "2-7",
    "8-63",
    "64-255",
    "256-1023",
    "1024-4095",
    "4096-16383",
    "16384+",
)
SYSCALL_NAMES = ("read", "readv")
SWITCH_CLASS_NAMES = ("runnable", "preempt", "sleep", "unclassified")
SWITCH_SCOPE_NAMES = ("window", "read", "readv")
REQUEST_STATUS_NAMES = (
    "supported",
    "zero_vlen",
    "too_many_iovecs",
    "read_fault",
    "capacity_overflow",
)
TRACEFS_ROOTS = (Path("/sys/kernel/tracing"), Path("/sys/kernel/debug/tracing"))


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--tid", type=int, required=True)
    parser.add_argument("--fd", type=int, required=True)
    parser.add_argument("--ack", required=True)
    return parser.parse_args()


def write_record(value):
    sys.stdout.write(json.dumps(value, sort_keys=True) + "\n")
    sys.stdout.flush()


def sha256_text(value):
    return hashlib.sha256(value.encode("utf-8")).hexdigest()


def latency_bucket_label(exponent):
    lower = 1 << exponent
    upper = (1 << (exponent + 1)) - 1
    return f"{lower}-{upper}us"


def map_value(table, key):
    return int(table[ctypes.c_int(key)].value)


def set_enabled(table, value):
    table[ctypes.c_int(0)] = ctypes.c_uint(value)


def find_tracefs_root():
    for root in TRACEFS_ROOTS:
        if root.is_dir():
            return root
    raise RuntimeError("tracefs is unavailable at the standard kernel mount points")


def load_tracepoint_formats(tracepoints):
    root = find_tracefs_root()
    formats = {}
    for category, name in tracepoints:
        path = root / "events" / category / name / "format"
        text = path.read_text(encoding="utf-8")
        formats[f"{category}:{name}"] = {
            "path": str(path),
            "sha256": sha256_text(text),
            "text": text,
        }
    return formats


def derive_sched_state_masks(format_text):
    flag_values = [
        int(value, 16)
        for value in re.findall(
            r'\{\s*(0x[0-9a-fA-F]+),\s*"[SDTtXZPI]"\s*\}', format_text
        )
    ]
    if not flag_values or '? "+" : ""' not in format_text:
        raise RuntimeError("sched_switch format does not expose the expected state/preempt encoding")
    state_mask = reduce(or_, flag_values)
    preempt_marker = 1 << state_mask.bit_length()
    return {
        "state_mask": state_mask,
        "preempt_marker": preempt_marker,
        "derivation": (
            "OR the actual __print_flags state values, then use the next bit tested by "
            'the trace format\'s "+" preempt suffix'
        ),
    }


def aggregate_fields(value, fields):
    return {field: int(getattr(value, field)) for field in fields}


def request_aggregate(value):
    return aggregate_fields(
        value,
        (
            "count",
            "positive_count",
            "returned_bytes",
            "tiny_return_count",
            "duration_ns",
            "offcpu_ns",
            "switches",
        ),
    )


def state_aggregate(value):
    return aggregate_fields(
        value,
        (
            "count",
            "completed_intervals",
            "duration_ns",
            "sleep_to_wakeup_ns",
            "wakeup_to_switchin_ns",
            "intervals_with_wakeup",
            "intervals_without_wakeup",
        ),
    )


def nonzero_array(table, labels, offset=0):
    values = {}
    for index, label in enumerate(labels):
        count = map_value(table, offset + index)
        if count:
            values[label] = count
    return values


def syscall_summaries(bpf):
    errors = {name: {} for name in SYSCALL_NAMES}
    for key, value in bpf["error_counts"].items():
        syscall = SYSCALL_NAMES[int(key.syscall)]
        error_number = int(key.error_number)
        label = errno.errorcode.get(error_number, str(error_number))
        errors[syscall][label] = int(value.value)

    summaries = {}
    totals = bpf["syscall_totals"]
    latency = bpf["latency_histogram"]
    returns = bpf["return_histogram"]
    latency_labels = tuple(latency_bucket_label(index) for index in range(32))
    for syscall_index, syscall in enumerate(SYSCALL_NAMES):
        aggregate = totals[ctypes.c_int(syscall_index)]
        summary = aggregate_fields(
            aggregate,
            (
                "count",
                "positive_count",
                "eof_count",
                "error_count",
                "returned_bytes",
                "duration_ns",
                "offcpu_ns",
                "switches",
                "switched_calls",
            ),
        )
        summary["errors"] = dict(sorted(errors[syscall].items()))
        summary["latency_histogram_log2_us"] = nonzero_array(
            latency, latency_labels, syscall_index * 32
        )
        summary["return_size_histogram"] = nonzero_array(
            returns, SIZE_BUCKET_LABELS, syscall_index * len(SIZE_BUCKET_LABELS)
        )
        summaries[syscall] = summary
    return summaries


def request_summaries(bpf):
    exact = []
    for key, value in bpf["request_capacities"].items():
        exact.append({"requested_bytes": int(key.value), **request_aggregate(value)})
    exact.sort(key=lambda item: item["requested_bytes"])

    buckets = {}
    bucket_totals = bpf["request_bucket_totals"]
    for index, label in enumerate(SIZE_BUCKET_LABELS):
        aggregate = request_aggregate(bucket_totals[ctypes.c_int(index)])
        if aggregate["count"]:
            buckets[label] = aggregate

    joint = []
    joint_table = bpf["request_return_histogram"]
    for request_index, request_label in enumerate(SIZE_BUCKET_LABELS):
        for return_index, return_label in enumerate(SIZE_BUCKET_LABELS):
            count = map_value(
                joint_table, request_index * len(SIZE_BUCKET_LABELS) + return_index
            )
            if count:
                joint.append(
                    {
                        "request_bucket": request_label,
                        "return_bucket": return_label,
                        "count": count,
                    }
                )

    unsupported = []
    for key, value in bpf["unsupported_shapes"].items():
        status = int(key.status)
        unsupported.append(
            {
                "vlen": int(key.vlen),
                "status": REQUEST_STATUS_NAMES[status],
                "count": int(value.value),
            }
        )
    unsupported.sort(key=lambda item: (item["status"], item["vlen"]))
    return {
        "supported_capacity_histogram": nonzero_array(
            bpf["request_histogram"], SIZE_BUCKET_LABELS
        ),
        "status_counts": nonzero_array(
            bpf["request_status_counts"], REQUEST_STATUS_NAMES
        ),
        "exact_supported_capacities": exact,
        "capacity_bucket_totals": buckets,
        "capacity_return_matrix": joint,
        "unsupported_shapes": unsupported,
        "supported_iovec_limit": 8,
    }


def scheduling_summaries(bpf, wakeup_available):
    classified = {}
    class_table = bpf["switch_class_totals"]
    for scope_index, scope in enumerate(SWITCH_SCOPE_NAMES):
        classified[scope] = {}
        for class_index, class_name in enumerate(SWITCH_CLASS_NAMES):
            aggregate = state_aggregate(
                class_table[
                    ctypes.c_int(
                        scope_index * len(SWITCH_CLASS_NAMES) + class_index
                    )
                ]
            )
            if aggregate["count"]:
                classified[scope][class_name] = aggregate

    raw = []
    for key, value in bpf["raw_switch_states"].items():
        raw.append(
            {
                "scope": SWITCH_SCOPE_NAMES[int(key.scope)],
                "raw_prev_state": int(key.raw_state),
                **state_aggregate(value),
            }
        )
    raw.sort(key=lambda item: (item["scope"], item["raw_prev_state"]))

    window = bpf["window"][ctypes.c_int(0)]
    counters = bpf["counters"]
    return {
        "switch_out": map_value(counters, 0),
        "switch_in": map_value(counters, 1),
        "target_wakeups": map_value(counters, 2),
        "duplicate_wakeups": map_value(counters, 3),
        "read_switch_out": map_value(counters, 8),
        "read_switch_in": map_value(counters, 9),
        "readv_switch_out": map_value(counters, 6),
        "readv_switch_in": map_value(counters, 7),
        "wakeup_tracepoint_available": wakeup_available,
        "classified": classified,
        "raw_prev_state": raw,
        "open_window": {
            "offcpu_started_ns": int(window.offcpu_started_ns),
            "wakeup_ns": int(window.wakeup_ns),
            "raw_prev_state": int(window.offcpu_prev_state),
            "switch_class": SWITCH_CLASS_NAMES[int(window.offcpu_class)],
        },
    }


def stack_summaries(bpf, syscall_index):
    stacks = bpf["kernel_stacks"]
    summaries = []
    for key, value in bpf["stack_totals"].items():
        if int(key.syscall) != syscall_index:
            continue
        stack_id = int(key.stack_id)
        record = {
            "stack_id": stack_id,
            "switch_class": SWITCH_CLASS_NAMES[int(key.switch_class)],
            **state_aggregate(value),
            "frames_leaf_to_root": [],
        }
        if stack_id >= 0:
            try:
                record["frames_leaf_to_root"] = [
                    bpf.ksym(address, show_offset=True).decode("utf-8", "replace")
                    for address in stacks.walk(stack_id)
                ]
            except Exception as error:  # noqa: BLE001 - preserve symbolization failure
                record["symbolization_error"] = f"{type(error).__name__}: {error}"
        summaries.append(record)
    summaries.sort(key=lambda item: (-item["duration_ns"], -item["count"]))
    return summaries


def incomplete_entries(inflight):
    entries = []
    for key, state in inflight.items():
        entries.append(
            {
                "tid": int(key.value),
                "syscall": SYSCALL_NAMES[int(state.syscall)],
                "fd": int(state.fd),
                "started_ns": int(state.started_ns),
                "offcpu_ns": int(state.offcpu_ns),
                "offcpu_started_ns": int(state.offcpu_started_ns),
                "wakeup_ns": int(state.wakeup_ns),
                "switches": int(state.switches),
                "request_status": REQUEST_STATUS_NAMES[int(state.request_status)],
                "request_capacity": int(state.request_capacity),
            }
        )
    return entries


def main():
    args = parse_args()
    from bcc import BPF

    missing = [
        f"{category}:{name}"
        for category, name in TRACEPOINTS
        if not BPF.tracepoint_exists(category, name)
    ]
    if missing:
        write_record({"type": "unsupported", "tracepoints": missing})
        return 2

    optional = [
        tracepoint
        for tracepoint in OPTIONAL_TRACEPOINTS
        if BPF.tracepoint_exists(*tracepoint)
    ]
    tracepoints = TRACEPOINTS + tuple(optional)
    formats = load_tracepoint_formats(tracepoints)
    state_masks = derive_sched_state_masks(formats["sched:sched_switch"]["text"])
    source = (
        BPF_SOURCE.replace("__TARGET_PID__", str(args.pid))
        .replace("__TARGET_TID__", str(args.tid))
        .replace("__TARGET_FD__", str(args.fd))
        .replace("__STATE_MASK__", hex(state_masks["state_mask"]))
        .replace("__PREEMPT_MARKER__", hex(state_masks["preempt_marker"]))
        .replace("__SCHED_WAKEUP_PROBE__", SCHED_WAKEUP_PROBE if optional else "")
    )
    bpf = BPF(text=source)
    enabled = bpf["enabled"]
    counters = bpf["counters"]
    inflight = bpf["inflight"]
    set_enabled(enabled, 0)

    incomplete = []
    commands = []
    ack_fd = os.open(args.ack, os.O_WRONLY)

    def acknowledge(command, **extra):
        record = {
            "type": "ack",
            "command": command,
            "monotonic_ns": time.monotonic_ns(),
            **extra,
        }
        os.write(ack_fd, (json.dumps(record, sort_keys=True) + "\n").encode("utf-8"))
        commands.append(record)

    write_record({"type": "tracepoint_formats", "formats": formats})
    write_record(
        {
            "type": "ready",
            "pid": args.pid,
            "tid": args.tid,
            "fd": args.fd,
            "tracepoints": [f"{category}:{name}" for category, name in tracepoints],
            "observer_mode": "in-kernel-map-aggregation",
            "perf_event_output": False,
            "sched_state_encoding": state_masks,
        }
    )

    running = True
    while running:
        select.select([sys.stdin.buffer], [], [])
        line = sys.stdin.buffer.readline()
        if not line:
            break
        command = line.decode("ascii", "strict").strip()
        if command == "ping":
            acknowledge("ping")
        elif command == "enable":
            set_enabled(enabled, 1)
            acknowledge("enable")
        elif command == "disable":
            set_enabled(enabled, 0)
            incomplete = incomplete_entries(inflight)
            acknowledge(
                "disable",
                incomplete_entries=len(incomplete),
                map_update_failures=map_value(counters, 5),
            )
        elif command == "stop":
            set_enabled(enabled, 0)
            acknowledge("stop")
            running = False
        else:
            acknowledge("invalid", received=command)

    summary = {
        "type": "summary",
        "pid": args.pid,
        "tid": args.tid,
        "fd": args.fd,
        "observer": {
            "mode": "in-kernel-map-aggregation",
            "perf_event_output": False,
            "userspace_wakeups_during_measurement": "control-only; tracer blocks in select until disable",
            "lost_events": "not_applicable_no_event_stream",
            "map_update_failures": map_value(counters, 5),
            "stack_capture_failures": map_value(counters, 4),
        },
        "incomplete_entries": incomplete,
        "commands": commands,
        "syscalls": syscall_summaries(bpf),
        "readv_requests": request_summaries(bpf),
        "scheduling": scheduling_summaries(bpf, bool(optional)),
        "read_kernel_stacks": stack_summaries(bpf, 0),
        "readv_kernel_stacks": stack_summaries(bpf, 1),
        "sched_state_encoding": state_masks,
        "tracepoint_format_sha256": {
            name: record["sha256"] for name, record in formats.items()
        },
    }
    write_record(summary)
    os.close(ack_fd)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

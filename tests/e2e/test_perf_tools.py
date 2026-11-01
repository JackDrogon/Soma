import importlib.util
import inspect
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[2]
USDT_PATH = ROOT / "scripts/perf/collect-soma-usdt-bcc.py"
PTY_PATH = ROOT / "scripts/perf/trace-pty-syscalls-bcc.py"
CLIENT_PATH = ROOT / "crates/soma-app/src/client.rs"
TMUX_PATH = ROOT / "crates/soma-app/src/tmux.rs"
PTY_COMPAT_PATH = (
    ROOT / "_ref/progress/tokio-migration/script/trace-pty-syscalls-bcc.py"
)


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


USDT = load_module("collect_soma_usdt_bcc", USDT_PATH)
PTY = load_module("trace_pty_syscalls_bcc", PTY_PATH)

FAKE_TYPE_LAYOUT = {
    "u8": (1, False),
    "u64": (8, False),
    "i16": (2, True),
    "i32": (4, True),
    "i64": (8, True),
}


class ArrayTable:
    def __init__(self, size):
        self.values = [SimpleNamespace(value=0) for _ in range(size)]

    def __getitem__(self, key):
        return self.values[key.value]


class HashTable:
    def __init__(self, items=()):
        self.entries = list(items)

    def items(self):
        return list(self.entries)


def state_aggregate_value(**overrides):
    fields = {
        "count": 0,
        "completed_intervals": 0,
        "duration_ns": 0,
        "sleep_to_wakeup_ns": 0,
        "wakeup_to_switchin_ns": 0,
        "intervals_with_wakeup": 0,
        "intervals_without_wakeup": 0,
    }
    fields.update(overrides)
    return SimpleNamespace(**fields)


class FakeUsdt:
    def __init__(self, probes):
        self.probes = probes

    def enumerate_probes(self):
        return iter(self.probes)


class FakeArgument:
    def __init__(self, size, signed, *, dereferenced=False):
        self.size = size
        self.signed = signed
        self.valid = 2 if dereferenced else 8
        self.base_register_name = b"di"
        if dereferenced:
            self.deref_offset = 0

    def __str__(self):
        return "fake dereference" if hasattr(self, "deref_offset") else "fake register"


class FakeLocation:
    def __init__(self, binary, arguments, address=0x1000):
        self.bin_path = binary.encode("utf-8")
        self.address = address
        self.arguments = arguments

    def get_argument(self, index):
        return self.arguments[index]


class FakeProbe:
    def __init__(self, name, *, provider="soma", binary="/owned/soma"):
        arguments = [
            FakeArgument(*FAKE_TYPE_LAYOUT[argument_type])
            for _argument_name, argument_type in USDT.PROBE_CONTRACT[name]
        ]
        self.provider = provider.encode("ascii")
        self.name = name.encode("ascii")
        self.bin_path = binary.encode("utf-8")
        self.num_arguments = len(arguments)
        self.locations = [FakeLocation(binary, arguments)]
        self.num_locations = len(self.locations)

    def get_location(self, index):
        return self.locations[index]


class PerfToolTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "_ref/tmp")
        self.root = Path(self.temp.name)

    def tearDown(self):
        self.temp.cleanup()

    def run_cli(self, path, *arguments):
        return subprocess.run(
            [sys.executable, str(path), *arguments],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=5,
            check=False,
        )

    def test_help_works_without_importing_bcc(self):
        usdt = self.run_cli(USDT_PATH, "--help")
        pty = self.run_cli(PTY_PATH, "--help")

        self.assertEqual(usdt.returncode, 0, usdt.stderr)
        self.assertIn("--duration", usdt.stdout)
        self.assertEqual(pty.returncode, 0, pty.stderr)
        self.assertIn("--ack", pty.stdout)

    def test_probe_groups_keep_pairs_and_gate_the_entire_collection_window(self):
        args = USDT.parse_args([
            "--pid", "123", "--duration", "1", "--output", str(self.root / "capture"),
            "--group", "spawn", "--group", "runtime",
        ])
        self.assertEqual(args.group, ["spawn", "runtime"])
        for group in USDT.PROBE_GROUPS:
            self.assertIn(f"#ifdef SOMA_TRACE_{group.upper()}", USDT.BPF_SOURCE)
        for handler in USDT.HANDLERS.values():
            self.assertIn(
                f"int {handler}(struct pt_regs *ctx) {{\n    if (!collecting()) return 0;",
                USDT.BPF_SOURCE,
            )
        self.assertIn("now < window->end_ns", USDT.BPF_SOURCE)
        source = inspect.getsource(USDT.run)
        self.assertLess(source.index("window.Leaf("), source.index('"event": "ready"'))
        self.assertLess(source.index("finished_monotonic_ns = min"), source.index("detach_uprobes(bpf)"))

    def test_trace_contract_is_versioned_and_rejects_retired_groups(self):
        self.assertEqual(USDT.TRACE_CONTRACT_VERSION, 2)
        self.assertEqual(
            USDT.PROBE_CONTRACT,
            {
                "runtime-start": (("role", "u8"),),
                "runtime-ready": (("role", "u8"),),
                "runtime-stop": (),
                "runtime-stopped": (),
                "spawn-start": (("kind", "u8"),),
                "spawn-parent": (
                    ("kind", "u8"),
                    ("pid", "i32"),
                    ("error", "i32"),
                ),
            },
        )
        self.assertEqual(USDT.PROBE_GROUPS, ("runtime", "spawn"))
        self.assertEqual(
            USDT.RETIRED_PROBE_GROUPS,
            ("wait", "dispatch", "fd", "buffer"),
        )

        for group in USDT.RETIRED_PROBE_GROUPS:
            rejected = self.run_cli(
                USDT_PATH,
                "--pid", str(os.getpid()),
                "--duration", "1",
                "--output", str(self.root / f"retired-{group}"),
                "--group", group,
            )
            self.assertEqual(rejected.returncode, 2)
            self.assertIn(f"probe group '{group}' retired with EventHost", rejected.stderr)
            self.assertIn("supported groups: runtime, spawn", rejected.stderr)

    def test_required_and_bounded_arguments_fail_before_bcc(self):
        missing = self.run_cli(USDT_PATH)
        invalid_pid = self.run_cli(
            USDT_PATH,
            "--pid",
            "1",
            "--duration",
            "1",
            "--output",
            str(self.root / "invalid-pid"),
        )
        invalid_duration = self.run_cli(
            USDT_PATH,
            "--pid",
            str(os.getpid()),
            "--duration",
            "3601",
            "--output",
            str(self.root / "invalid-duration"),
        )

        self.assertEqual(missing.returncode, 2)
        self.assertIn("--pid", missing.stderr)
        self.assertEqual(invalid_pid.returncode, 2)
        self.assertIn("greater than 1", invalid_pid.stderr)
        self.assertEqual(invalid_duration.returncode, 2)
        self.assertIn("at most 3600", invalid_duration.stderr)

    def test_output_must_be_new_and_below_project_ref(self):
        outside = self.run_cli(
            USDT_PATH,
            "--pid",
            str(os.getpid()),
            "--duration",
            "0.01",
            "--output",
            "/tmp/soma-usdt-outside-ref",
        )
        existing_path = self.root / "existing"
        existing_path.mkdir()
        existing = self.run_cli(
            USDT_PATH,
            "--pid",
            str(os.getpid()),
            "--duration",
            "0.01",
            "--output",
            str(existing_path),
        )

        self.assertNotEqual(outside.returncode, 0)
        self.assertIn("output must be below", outside.stderr)
        self.assertNotEqual(existing.returncode, 0)
        self.assertIn("refusing to overwrite", existing.stderr)

    def test_process_identity_records_hash_without_argv(self):
        identity = USDT.process_identity(os.getpid())

        self.assertEqual(identity["pid"], os.getpid())
        self.assertGreater(int(identity["start_time_ticks"]), 0)
        self.assertEqual(len(identity["executable_sha256"]), 64)
        self.assertNotIn("argv", identity)
        self.assertNotIn("cmdline", identity)

    def test_probe_contract_requires_exact_provider_and_hyphenated_names(self):
        expected = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        available = USDT.available_probe_records(FakeUsdt(expected))
        valid = USDT.contract_report(available, "/owned/soma")

        self.assertTrue(valid["valid"])
        self.assertEqual(valid["trace_contract_version"], 2)
        self.assertEqual(valid["missing_required"], [])
        self.assertIn("runtime-start", {item["name"] for item in valid["required"]})
        self.assertEqual(valid["validation_errors"], [])
        runtime_start = next(
            item for item in available if item["name"] == "runtime-start"
        )
        self.assertEqual(runtime_start["locations"][0]["arguments"][0]["size"], 1)

        wrong_provider = list(expected)
        wrong_provider[0] = FakeProbe(next(iter(USDT.PROBE_CONTRACT)), provider="other")
        invalid = USDT.contract_report(
            USDT.available_probe_records(FakeUsdt(wrong_provider)), "/owned/soma"
        )
        self.assertFalse(invalid["valid"])
        self.assertIn(next(iter(USDT.PROBE_CONTRACT)), invalid["missing_required"])
        self.assertIn(
            next(iter(USDT.PROBE_CONTRACT)),
            invalid["ambiguous_names_from_other_providers"],
        )

        qualified_other_provider = USDT.contract_report(
            USDT.available_probe_records(
                FakeUsdt(expected + [FakeProbe("runtime-start", provider="other")])
            ),
            "/owned/soma",
        )
        self.assertTrue(qualified_other_provider["valid"])

    def test_probe_contract_rejects_duplicate_origin_and_argument_abi_mismatches(self):
        cases = {}

        duplicate = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        duplicate.append(FakeProbe("runtime-start"))
        cases["duplicate"] = duplicate

        wrong_probe_binary = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        wrong_probe_binary[0] = FakeProbe("runtime-start", binary="/other/soma")
        cases["target executable"] = wrong_probe_binary

        wrong_location_binary = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        wrong_location_binary[0].locations[0].bin_path = b"/other/soma"
        cases["multiple origins"] = wrong_location_binary

        wrong_width = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        second_location = FakeProbe("runtime-start").locations[0]
        second_location.address = 0x2000
        second_location.arguments[0].size = 8
        wrong_width[0].locations.append(second_location)
        wrong_width[0].num_locations = 2
        cases["width"] = wrong_width

        wrong_count = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        wrong_count[0].num_arguments = 0
        cases["argument count"] = wrong_count

        wrong_signedness = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        wrong_signedness[0].locations[0].arguments[0].signed = True
        cases["signedness"] = wrong_signedness

        dereferenced = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        dereferenced[0].locations[0].arguments[0].deref_offset = 0
        cases["dereferenced operand"] = dereferenced

        vector_register = [FakeProbe(name) for name in USDT.PROBE_CONTRACT]
        vector_register[0].locations[0].arguments[0].base_register_name = b"xmm0"
        cases["vector register"] = vector_register

        for expected_error, probes in cases.items():
            with self.subTest(expected_error=expected_error):
                report = USDT.contract_report(
                    USDT.available_probe_records(FakeUsdt(probes)), "/owned/soma"
                )
                self.assertFalse(report["valid"])
                self.assertTrue(
                    any(expected_error in error for error in report["validation_errors"]),
                    report["validation_errors"],
                )

    def test_summary_exposes_failures_histograms_and_incomplete_pairs(self):
        counters = ArrayTable(len(USDT.COUNTER_NAMES))
        counters.values[USDT.COUNTER_NAMES.index("map_update_failure")].value = 3
        histograms = ArrayTable(len(USDT.PAIR_NAMES) * USDT.HISTOGRAM_BUCKETS)
        histograms.values[0].value = 4
        argument_key = SimpleNamespace(group=2, first=2, second=0)
        bpf = {
            "counters": counters,
            "argument_counts": HashTable(
                [(argument_key, SimpleNamespace(value=7))]
            ),
            "duration_histograms": histograms,
            "spawn_inflight": HashTable(
                [
                    (
                        SimpleNamespace(pid_tgid=0x1234, kind=2),
                        SimpleNamespace(started_ns=10, kind=2),
                    )
                ]
            ),
            "runtime_inflight": HashTable(),
        }

        summary = USDT.summarize_bpf(bpf)

        self.assertEqual(summary["counters"]["map_update_failure"], 3)
        self.assertEqual(summary["duration_histograms_log2_us"]["spawn"]["1-1us"], 4)
        self.assertEqual(summary["argument_counts"][0]["group"], "spawn_start_kind")
        self.assertEqual(summary["incomplete_pair_count"], 1)
        self.assertEqual(summary["incomplete_pairs"]["spawn"][0]["kind"], 2)
        self.assertNotIn("buffer_positive_bytes", summary)
        self.assertEqual(set(summary["incomplete_pairs"]), {"spawn", "runtime"})
        for sample in summary["argument_counts"]:
            self.assertIs(type(sample["first"]), int)
            self.assertIs(type(sample["second"]), int)

        bpf["argument_counts"] = HashTable(
            [(SimpleNamespace(group=99, first=0, second=0), SimpleNamespace(value=1))]
        )
        with self.assertRaisesRegex(ValueError, "unknown argument group"):
            USDT.summarize_bpf(bpf)

    def test_usdt_argument_reads_match_contract_widths_in_attached_handlers(self):
        c_types = {"u8": "u8", "u64": "u64", "i16": "s16", "i32": "s32", "i64": "s64"}
        for probe, arguments in USDT.PROBE_CONTRACT.items():
            handler = USDT.HANDLERS[probe]
            match = re.search(
                rf"int {handler}\(struct pt_regs \*ctx\) \{{(.*?)\n\}}",
                USDT.BPF_SOURCE,
                re.DOTALL,
            )
            self.assertIsNotNone(match, handler)
            body = match.group(1)
            declarations = {
                name: c_type
                for c_type, name in re.findall(r"\b(u8|u64|s16|s32|s64) (\w+) =", body)
            }
            reads = re.findall(r"bpf_usdt_readarg\((\d+), ctx, &(\w+)\)", body)
            for index, name in reads:
                expected = c_types[arguments[int(index) - 1][1]]
                self.assertEqual(declarations[name], expected, (probe, index, name))
                checked_read = re.compile(
                    rf"if \(bpf_usdt_readarg\({index}, ctx, &{name}\) != 0\) \{{\s*"
                    r"increment_counter\(COUNTER_ARGUMENT_READ_FAILURE\);\s*return 0;\s*\}"
                )
                self.assertRegex(body, checked_read, (probe, index, name))
        for helper in re.findall(
            r"static inline .*?\n\}", USDT.BPF_SOURCE, re.DOTALL
        ):
            self.assertNotIn("bpf_usdt_readarg", helper)
        self.assertIn("argument_read_failure", USDT.COUNTER_NAMES)

    def test_integrity_failures_are_nonzero_but_boundary_pairs_are_allowed(self):
        summary = {
            "counters": {
                name: 0 for name in USDT.COUNTER_NAMES
            },
            "incomplete_pair_count": 2,
        }
        summary["counters"]["spawn_orphan_parent"] = 1
        self.assertEqual(USDT.integrity_failures(summary), {})
        self.assertEqual(
            USDT.result_status("duration_complete", True, summary),
            "duration_complete",
        )

        for counter in USDT.INTEGRITY_COUNTERS:
            with self.subTest(counter=counter):
                summary["counters"][counter] = 1
                self.assertEqual(
                    USDT.result_status("duration_complete", True, summary),
                    "integrity_failure",
                )
                self.assertNotEqual(USDT.result_exit_code("integrity_failure"), 0)
                summary["counters"][counter] = 0

    def test_nested_spawn_kinds_have_distinct_inflight_keys(self):
        self.assertIn("BPF_HASH(spawn_inflight, struct spawn_key_t,", USDT.BPF_SOURCE)
        for handler in ("trace_spawn_start", "trace_spawn_parent"):
            body = re.search(
                rf"int {handler}\(struct pt_regs \*ctx\) \{{(.*?)\n\}}",
                USDT.BPF_SOURCE, re.DOTALL,
            ).group(1)
            self.assertIn(
                "struct spawn_key_t key = {.pid_tgid = bpf_get_current_pid_tgid(), .kind = kind};",
                body,
            )
        self.assertTrue({"spawn_overwrite", "runtime_overwrite"}
                        <= set(USDT.INTEGRITY_COUNTERS))

    def test_client_runtime_stop_brackets_native_cleanup_without_exec_completion(self):
        client_source = CLIENT_PATH.read_text(encoding="utf-8")
        role_source = client_source.split("async unsafe fn client_role_main", 1)[1].split(
            "unsafe extern \"C\" fn client_send_identify", 1
        )[0]

        self.assertLess(role_source.index("runtime__stop!"), role_source.index("close_pending_owners"))
        self.assertLess(role_source.index("close_pending_owners"), role_source.index("proc_shutdown"))
        self.assertLess(role_source.index("proc_shutdown"), role_source.index("driver.shutdown()"))
        self.assertEqual(role_source.count("runtime__stopped!"), 2)

        error_arm = role_source.split("Err(exitval) =>", 1)[1].split(
            "Ok(saved_tio) if client_exittype", 1
        )[0]
        exec_arm = role_source.split("Ok(saved_tio) if client_exittype", 1)[1].split(
            "Ok(saved_tio) =>", 1
        )[0]
        finished_arm = role_source.split("Ok(saved_tio) =>", 1)[1]
        for completed_arm in (error_arm, finished_arm):
            self.assertLess(
                completed_arm.index("record_shutdown_completed"),
                completed_arm.index("runtime__stopped!"),
            )
        self.assertNotIn("runtime__stopped!", exec_arm)

        tmux_source = TMUX_PATH.read_text(encoding="utf-8")
        client_call_tail = tmux_source.split(
            "let retval = client_main(argc, argv, flags, feat);", 1
        )[1].split("exit(retval);", 1)[0]
        self.assertNotIn("runtime__stop!", client_call_tail)
        self.assertNotIn("runtime__stopped!", client_call_tail)

    def test_target_exit_and_interrupt_status_are_not_overwritten_by_identity_change(self):
        clean_summary = {"counters": {name: 0 for name in USDT.COUNTER_NAMES}}

        self.assertEqual(
            USDT.result_status("target_exited", False, clean_summary),
            "target_exited",
        )
        self.assertEqual(
            USDT.result_status("interrupted", False, clean_summary),
            "interrupted",
        )
        self.assertEqual(USDT.result_exit_code("interrupted", signal.SIGINT), 130)
        self.assertEqual(USDT.result_exit_code("interrupted", signal.SIGTERM), 143)
        self.assertEqual(
            USDT.result_status("duration_complete", False, clean_summary),
            "target_identity_changed",
        )

    def test_failure_metadata_and_bcc_reader_evidence_are_persisted(self):
        output = self.root / "failure-evidence"
        output.mkdir()
        metadata = {"schema": 1}

        USDT.write_failure(output, metadata, "attach", RuntimeError("compile failed"))

        persisted = json.loads((output / "metadata.json").read_text(encoding="utf-8"))
        self.assertEqual(persisted["status"], "failed")
        self.assertEqual(persisted["failure_stage"], "attach")
        self.assertIn("finished_wall_ns", persisted)

        source = USDT_PATH.read_text(encoding="utf-8")
        self.assertIn("bcc.__version__", source)
        self.assertIn("usdt.get_text()", source)
        self.assertIn("bcc-usdt-readers.c", source)
        self.assertIn('probe=f"{PROVIDER}:{name}"', source)

    def test_detach_precedes_snapshot_and_signal_handlers_cover_persistence(self):
        class FakeBpf:
            def __init__(self):
                self.uprobe_fds = {"probe-a": object(), "probe-b": object()}
                self.detached = []

            def detach_uprobe_event(self, event):
                self.detached.append(event)

        bpf = FakeBpf()
        USDT.detach_uprobes(bpf)
        self.assertEqual(bpf.detached, ["probe-a", "probe-b"])

        run_source = inspect.getsource(USDT.run)
        self.assertLess(run_source.index("install_stop_handlers"), run_source.index("USDT(pid="))
        self.assertLess(run_source.index("detach_uprobes(bpf)"), run_source.index("summarize_bpf(bpf)"))
        self.assertLess(
            run_source.index('write_json(output / "summary.json"'),
            run_source.rindex("restore_stop_handlers"),
        )

    def test_recorded_pty_entry_is_a_thin_compatible_wrapper(self):
        canonical = self.run_cli(PTY_PATH, "--help")
        compatibility = self.run_cli(PTY_COMPAT_PATH, "--help")
        wrapper_source = PTY_COMPAT_PATH.read_text(encoding="utf-8")

        self.assertEqual(compatibility.returncode, canonical.returncode)
        self.assertEqual(compatibility.stdout, canonical.stdout)
        self.assertEqual(compatibility.stderr, canonical.stderr)
        self.assertIn("runpy.run_path", wrapper_source)
        self.assertNotIn("BPF_SOURCE", wrapper_source)
        self.assertNotIn("_ref/progress", PTY_PATH.read_text(encoding="utf-8"))

    def test_pty_offcpu_aggregation_separates_read_and_readv(self):
        class KernelStacks:
            @staticmethod
            def walk(stack_id):
                return [0x1000 + stack_id]

        class FakeBpf(dict):
            @staticmethod
            def ksym(address, show_offset=False):
                del show_offset
                return f"kernel_{address:x}".encode("ascii")

        class WindowTable:
            @staticmethod
            def __getitem__(_key):
                return SimpleNamespace(
                    offcpu_started_ns=0,
                    wakeup_ns=0,
                    offcpu_prev_state=0,
                    offcpu_class=0,
                )

        shared_stack_and_class = (
            SimpleNamespace(stack_id=7, switch_class=0, syscall=0),
            state_aggregate_value(count=2, completed_intervals=2, duration_ns=30),
        )
        bpf = FakeBpf(
            kernel_stacks=KernelStacks(),
            stack_totals=HashTable(
                [
                    shared_stack_and_class,
                    (
                        SimpleNamespace(stack_id=7, switch_class=0, syscall=1),
                        state_aggregate_value(
                            count=1, completed_intervals=1, duration_ns=20
                        ),
                    ),
                ]
            ),
        )

        read_stacks = PTY.stack_summaries(bpf, 0)
        readv_stacks = PTY.stack_summaries(bpf, 1)

        self.assertEqual(
            [(item["stack_id"], item["switch_class"], item["count"])
             for item in read_stacks],
            [(7, "runnable", 2)],
        )
        self.assertEqual(
            [(item["stack_id"], item["switch_class"], item["count"])
             for item in readv_stacks],
            [(7, "runnable", 1)],
        )
        self.assertEqual(
            read_stacks[0]["frames_leaf_to_root"],
            readv_stacks[0]["frames_leaf_to_root"],
        )

        class_totals = ArrayTable(
            len(PTY.SWITCH_SCOPE_NAMES) * len(PTY.SWITCH_CLASS_NAMES)
        )
        class_totals.values = [
            state_aggregate_value() for _ in class_totals.values
        ]
        class_totals.values[4] = state_aggregate_value(count=2)
        class_totals.values[6] = state_aggregate_value(count=1)
        class_totals.values[9] = state_aggregate_value(count=3)
        counters = ArrayTable(10)
        counters.values[6].value = 3
        counters.values[7].value = 3
        counters.values[8].value = 4
        counters.values[9].value = 4
        bpf.update(
            switch_class_totals=class_totals,
            raw_switch_states=HashTable(),
            counters=counters,
            window=WindowTable(),
        )
        scheduling = PTY.scheduling_summaries(bpf, True)

        self.assertEqual(set(scheduling["classified"]["read"]), {"runnable", "sleep"})
        self.assertEqual(set(scheduling["classified"]["readv"]), {"preempt"})
        self.assertEqual(scheduling["read_switch_out"], 4)
        self.assertEqual(scheduling["read_switch_in"], 4)
        self.assertEqual(scheduling["readv_switch_out"], 3)
        self.assertEqual(scheduling["readv_switch_in"], 3)

        incomplete = PTY.incomplete_entries(
            HashTable(
                [
                    (
                        SimpleNamespace(value=123),
                        SimpleNamespace(
                            syscall=0,
                            fd=17,
                            started_ns=10,
                            offcpu_ns=5,
                            offcpu_started_ns=12,
                            wakeup_ns=0,
                            switches=1,
                            request_status=0,
                            request_capacity=0,
                        ),
                    )
                ]
            )
        )
        self.assertEqual(incomplete[0]["syscall"], "read")
        self.assertEqual(incomplete[0]["offcpu_started_ns"], 12)


if __name__ == "__main__":
    unittest.main()

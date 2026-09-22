import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
E2E = ROOT / "tests/e2e"
sys.path.insert(0, str(E2E))

import build_manifest as BUILD  # noqa: E402 - path is prepared just above.
import resource_contract as CONTRACT  # noqa: E402

DRIVER = E2E / "check-resource-probe.py"
SPEC = importlib.util.spec_from_file_location("check_resource_probe", DRIVER)
PROBE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PROBE)


def census_record(kind, identity, /, **overrides):
    """A synthetic record in the shape the probe writes.

    Every count starts at zero so a case only has to state the one fact it is
    about. These are harness fixtures: they exercise the acceptance rules and
    never stand in for a production observation.
    """
    record = {
        "kind": kind,
        "schema": "4",
        CONTRACT.RECORD_IDENTITY_KEYS[kind]: identity,
        "coverage": CONTRACT.COMPLETE_COVERAGE,
        "faults": "0",
        "first_fault": "none",
    }
    record.update({key: "0" for key in CONTRACT.COUNT_KEYS})
    record.update(overrides)
    return record


def shutdown_sequence(**after_overrides):
    """A passing teardown boundary, modelled on a real recorded run: the role
    still owns its peer and listener roots at `joined`, and only `after` is
    empty."""
    before = census_record(
        "shutdown",
        "before",
        tasks_live="2", join_debt="2", roots="2", owned_fds="2",
        registrations="2", leases="2",
        msg_capacity="481", msg_available="481",
        byte_capacity="1048576", byte_available="1048576",
    )
    joined = census_record(
        "shutdown",
        "joined",
        roots="2", owned_fds="2", registrations="2",
        msg_capacity="449", msg_available="449",
        byte_capacity="1048576", byte_available="1048576",
    )
    after = census_record(
        "shutdown", "after", **{"coverage": CONTRACT.AFTER_COVERAGE, **after_overrides}
    )
    return [before, joined, after]


class FakeProcess:
    def __init__(self, *, returncode=0, wait_effects=(), stdin=None):
        self.pid = 4200
        self.returncode = None
        self.final_returncode = returncode
        self.wait_effects = list(wait_effects)
        self.stdin = stdin if stdin is not None else io.BytesIO()
        self.stdout = io.BytesIO(b"remaining control output\n")
        self.killed = False
        self.wait_calls = 0

    def poll(self):
        return self.returncode

    def wait(self, timeout):
        self.wait_calls += 1
        if self.wait_effects:
            effect = self.wait_effects.pop(0)
            if isinstance(effect, BaseException):
                raise effect
        self.returncode = -9 if self.killed else self.final_returncode
        return self.returncode

    def kill(self):
        self.killed = True


class BrokenPipeInput(io.BytesIO):
    def write(self, data):
        raise BrokenPipeError("synthetic broken pipe")


class ProbeTestCase(unittest.TestCase):
    """One checker instance over a private evidence directory."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "_ref/tmp")
        self.root = Path(self.temp.name)
        self.binary = self.root / "tmux"
        self.binary.write_bytes(b"synthetic resource probe binary")
        self.evidence = self.root / "evidence"
        self.evidence.mkdir()
        self.check = PROBE.ResourceCheck(
            self.binary,
            self.root / "resource-probe.sock",
            self.evidence,
        )

    def tearDown(self):
        self.temp.cleanup()

    def contract(self):
        """A fresh recorder, so that `first_failure` names this case's own
        rejection rather than an earlier one."""
        evidence = Path(tempfile.mkdtemp(dir=self.root))
        return PROBE.ResourceCheck(self.binary, self.root / "extra.sock", evidence)


class ResourceProbeDriverTests(ProbeTestCase):
    def setUp(self):
        super().setUp()
        self.baseline = {
            "tasks_live": 3, "join_debt": 3, "roots": 4, "owned_fds": 4,
            "registrations": 4, "leases": 3,
            "msg_reserved": 0, "msg_queued": 0, "byte_held": 0,
            "payload_bytes": 0, "payload_storage": 0,
            "msg_capacity": 64, "msg_available": 64,
            "byte_capacity": 1048576, "byte_available": 1048576,
        }

    def test_pre_shutdown_retained_payload_is_rejected(self):
        baseline = {key: 0 for key in CONTRACT.COUNT_KEYS}
        self.check.lifecycle_baseline = baseline
        leaked = dict(baseline, payload_bytes=1)

        with self.assertRaises(PROBE.CheckFailure):
            self.check.validate_pre_shutdown_snapshot(leaked)

    def test_quiescence_requires_three_consecutive_complete_baselines(self):
        self.check.lifecycle_baseline = self.baseline
        transient = dict(self.baseline, tasks_live=4, roots=5, owned_fds=5)
        samples = [transient, self.baseline, self.baseline, transient]
        samples += [self.baseline] * 4
        with (
            mock.patch.object(self.check, "snapshot", side_effect=samples) as snapshot,
            mock.patch.object(PROBE.time, "sleep"),
        ):
            result = self.check.wait_for_baseline(None, "lifecycle-after-panes")
        self.assertEqual(result, self.baseline)
        self.assertEqual(snapshot.call_count, 8)
        self.assertEqual(snapshot.call_args, mock.call(None, "lifecycle-after-panes"))

    def test_quiescence_rejects_persistent_differences_in_every_category(self):
        self.check.lifecycle_baseline = self.baseline
        leaks = {
            key: dict(self.baseline, **{key: self.baseline[key] + 1})
            for key in CONTRACT.COUNT_KEYS
        }
        leaks["first-failure"] = dict(self.baseline, tasks_live=4, roots=5, owned_fds=5)
        for label, leaked in leaks.items():
            with (
                self.subTest(category=label),
                mock.patch.object(self.check, "snapshot", return_value=leaked) as snapshot,
                mock.patch.object(PROBE.time, "sleep"),
            ):
                with self.assertRaises(PROBE.CheckFailure):
                    self.check.wait_for_baseline(None, "lifecycle-after-panes")
                self.assertEqual(snapshot.call_count, 120)

    def test_reset_uses_existing_pressure_client_without_another_attachment(self):
        process = FakeProcess()
        self.check.probe_connection = lambda _: self.fail("unexpected extra control client")
        read_fd, write_fd = os.pipe()
        try:
            os.write(write_fd, b"%soma-resource-probe-v1 kind=reset scenario=control target_pane=%7 target_client_pid=4200\n")
            self.check.reset_control_target(b"%7", process, read_fd)
            self.assertEqual(process.stdin.getvalue(), b"__soma-resource-probe-v1 reset control %7 4200\n")
            self.assertEqual(self.check.control_target, {"pane_id": "%7", "client_pid": 4200})
        finally:
            os.close(read_fd)
            os.close(write_fd)

    def test_control_summary_rejects_unrelated_client_and_non_threshold_off(self):
        summary = {
            "control_target_pane": "%7",
            "control_target_client_pid": 4100,
            "control_refill_8192": 1,
            "control_off_at_or_above_512": 1,
            "control_on_below_512_after_off": 1,
            "control_threshold_off_reason": "nooutput",
            "control_threshold_off_queue": 1024,
            "control_threshold_off_attached_clients": 1,
            "control_recovery_reason": "queue_below_threshold",
            "control_recovery_queue": 0,
            "control_recovery_attached_clients": 1,
        }

        with self.assertRaises(PROBE.CheckFailure):
            self.check.validate_control_summary(summary, "%7", 4200)
        summary["control_target_client_pid"] = 4200
        with self.assertRaises(PROBE.CheckFailure):
            self.check.validate_control_summary(summary, "%7", 4200)

    def make_connection(self, process, label="fake-control"):
        connection = PROBE.ControlConnection.__new__(PROBE.ControlConnection)
        connection.check = self.check
        connection.label = label
        connection.transcript = bytearray()
        connection.buffer = bytearray()
        connection.stderr_path = self.evidence / f"{label}.stderr"
        connection.stderr = connection.stderr_path.open("wb")
        connection.process = process
        return connection

    def test_control_close_rejects_nonzero_exit_after_recording_artifacts(self):
        process = FakeProcess(returncode=7)
        connection = self.make_connection(process)

        with self.assertRaises(PROBE.CheckFailure):
            connection.close()

        self.assertTrue((self.evidence / "fake-control.stdout").is_file())
        self.assertTrue(connection.stderr.closed)
        self.assertTrue(process.stdout.closed)

    def test_control_close_timeout_kill_is_cleanup_not_success(self):
        process = FakeProcess(
            wait_effects=(subprocess.TimeoutExpired("fake-control", 1.0), None)
        )
        connection = self.make_connection(process)

        with self.assertRaises(PROBE.CheckFailure):
            connection.close()

        self.assertTrue(process.killed)
        self.assertTrue(connection.stderr.closed)
        self.assertTrue(process.stdout.closed)

    def test_control_close_broken_pipe_still_cleans_every_stream(self):
        process = FakeProcess(stdin=BrokenPipeInput())
        connection = self.make_connection(process)

        with self.assertRaises(PROBE.CheckFailure):
            connection.close()

        self.assertTrue(process.stdin.closed)
        self.assertTrue(process.stdout.closed)
        self.assertTrue(connection.stderr.closed)
        self.assertTrue((self.evidence / "fake-control.stdout").is_file())

    def test_stalled_control_timeout_records_failure_after_forced_cleanup(self):
        process = FakeProcess(
            wait_effects=(subprocess.TimeoutExpired("stalled-control", 1.0), None)
        )

        errors = self.check.finish_control_process("stalled-control", process, 1.0)

        self.assertTrue(process.killed)
        self.assertTrue(any("timed out" in error for error in errors))
        self.assertTrue(any("exit -9" in error for error in errors))

    def test_cleanup_rejects_live_owned_server_when_socket_is_missing(self):
        self.check.server_owned = True
        self.check.server_pid = 123
        self.check.server_start_identity = "456"
        self.check.wait_for_owned_server_exit = lambda timeout=2.0: False

        self.assertFalse(self.check.cleanup())
        self.assertTrue(self.check.server_owned)

    def test_cleanup_removes_only_owned_stale_socket_before_releasing_ownership(self):
        socket = Path(os.fsdecode(self.check.socket))
        lock = Path(os.fsdecode(self.check.socket + b".lock"))
        socket.write_bytes(b"stale")
        lock.write_bytes(b"stale")
        unrelated = self.root / "developer.sock"
        unrelated.write_bytes(b"keep")
        self.check.server_owned = True
        self.check.server_pid = 123
        self.check.server_start_identity = "456"
        self.check.wait_for_owned_server_exit = lambda timeout=2.0: True

        self.assertTrue(self.check.cleanup())
        self.assertFalse(socket.exists())
        self.assertFalse(lock.exists())
        self.assertTrue(unrelated.exists())
        self.assertFalse(self.check.server_owned)

    def test_report_schema_binds_binary_and_driver_selected_identities(self):
        self.check.server_pid = 123
        self.check.server_start_identity = "456"
        self.check.control_target = {"pane_id": "%7", "client_pid": 4200}

        self.check.write_report("PASS", True, 0)

        report = json.loads((self.evidence / "report.json").read_text(encoding="utf-8"))
        self.assertEqual(report["schema"], PROBE.REPORT_SCHEMA)
        self.assertEqual(report["binary_sha256"], PROBE.ResourceCheck.hash_file(self.binary))
        self.assertEqual(report["driver_exit_status"], 0)
        self.assertEqual(report["server_identity"], {"pid": 123, "start_time_ticks": "456"})
        self.assertEqual(report["control_target"], {"pane_id": "%7", "client_pid": 4200})

    def test_a_standalone_run_reports_no_identity_it_cannot_claim(self):
        """A diagnostic without provenance is still a diagnostic. What it may
        not do is leave fields that read like an acceptance claim."""
        self.check.read_provenance()

        self.check.write_report("PASS", True, 0)

        report = json.loads((self.evidence / "report.json").read_text(encoding="utf-8"))
        self.assertIsNone(report["identity"])
        self.assertIsNone(report["source_manifest"])
        self.assertIsNone(report["proofs"])
        self.assertEqual(report["shutdown"], [])

    def test_run_local_artifact_receipts_are_relative_to_the_evidence_directory(self):
        """bwrap names the run `/tmp/work/...`; the report has to remain
        readable on the host. Command argv stays the namespace that actually
        ran, because that is the argv, not a host guess."""
        host = Path(tempfile.mkdtemp(dir=self.root))
        bindir = host / "bin"
        evidence = host / "evidence"
        bindir.mkdir()
        evidence.mkdir()
        binary = bindir / "tmux"
        binary.write_bytes(b"synthetic resource probe binary")
        sandbox_argv = ["/tmp/work/bin/tmux", "-S", "/tmp/work/sockets/resource-probe"]
        (evidence / "actions.jsonl").write_text(
            json.dumps({"argv": sandbox_argv, "phase": "command-start"}, sort_keys=True)
            + "\n",
            encoding="utf-8",
        )
        (evidence / "binary.sha256").write_text("deadbeef  tmux\n", encoding="ascii")
        (evidence / "internal-resource-probe.log").write_text("trace\n", encoding="ascii")
        (evidence / "driver-argv.nul").write_bytes(b"resource-probe.sh\0")

        check = PROBE.ResourceCheck(binary, host / "resource-probe.sock", evidence)
        receipts = check.artifact_receipts()

        self.assertEqual(receipts["binary"]["path"], "../bin/tmux")
        self.assertEqual(receipts["binary_receipt"]["path"], "binary.sha256")
        self.assertEqual(receipts["raw_trace"]["path"], "internal-resource-probe.log")
        self.assertEqual(receipts["runner_actions"]["path"], "actions.jsonl")
        self.assertEqual(receipts["driver_argv"]["path"], "driver-argv.nul")
        for name, entry in receipts.items():
            self.assertFalse(Path(entry["path"]).is_absolute(), name)
            self.assertNotIn("/tmp/work", entry["path"], name)
        recorded = json.loads((evidence / "actions.jsonl").read_text(encoding="utf-8"))
        self.assertEqual(recorded["argv"], sandbox_argv)


class ProvenanceTests(ProbeTestCase):
    """What a report is allowed to say about the build it came from."""

    def setUp(self):
        super().setUp()
        self.build_path = self.root / "build-manifest.json"
        self.proof_path = self.root / "proof-manifest.json"
        self.sources = BUILD.scan_sources(ROOT)
        self.write_build()
        self.write_proofs()

    def write_build(self, **overrides):
        document = BUILD.build_document(
            {
                "source": "wp9-candidate-fixture",
                "toolchain": "nightly-2026-03-03",
                "profile": "debug",
                "cfg": [PROBE.PROBE_CFG],
                "rustflags": f"--cfg {PROBE.PROBE_CFG}",
                "argv": ["fake-cargo", "build", "--locked"],
            },
            self.sources,
            {
                PROBE.PROBE_ARTIFACT: {
                    "path": str(self.binary),
                    "sha256": BUILD.sha256_file(self.binary),
                }
            },
            {},
        )
        document.update(overrides)
        self.build_path.write_text(json.dumps(document), encoding="utf-8")
        return document

    def write_proofs(self, **overrides):
        document = {
            "schema": PROBE.PROOF_MANIFEST_SCHEMA,
            "fixture": False,
            "build": {"sources_sha256": BUILD.sources_digest(self.sources)},
            "receipts": [],
        }
        document.update(overrides)
        self.proof_path.write_text(json.dumps(document), encoding="utf-8")

    def bind(self, *, proofs=False):
        check = PROBE.ResourceCheck(
            self.binary,
            self.root / "provenance.sock",
            Path(tempfile.mkdtemp(dir=self.root)),
            provenance=PROBE.Provenance(
                self.build_path, self.proof_path if proofs else None
            ),
        )
        check.read_provenance()
        return check

    def test_a_watched_build_becomes_the_reports_identity(self):
        check = self.bind(proofs=True)

        self.assertEqual(check.identity["source"], "wp9-candidate-fixture")
        self.assertEqual(check.identity["profile"], PROBE.PROBE_ARTIFACT)
        self.assertEqual(check.identity["artifact_sha256"], check.binary_sha256)
        self.assertEqual(
            check.source_manifest["sources_sha256"], BUILD.sources_digest(self.sources)
        )
        self.assertEqual(check.proofs["path"], str(self.proof_path))

    def test_a_manifest_describing_another_binary_is_refused(self):
        self.write_build()
        document = json.loads(self.build_path.read_text(encoding="utf-8"))
        other = self.root / "other-tmux"
        other.write_bytes(b"a different probe build")
        document["executables"][PROBE.PROBE_ARTIFACT] = {
            "path": str(other),
            "sha256": BUILD.sha256_file(other),
        }
        self.build_path.write_text(json.dumps(document), encoding="utf-8")

        with self.assertRaises(CONTRACT.CheckFailure):
            self.bind()

    def test_a_build_without_the_probe_cfg_is_refused(self):
        self.write_build(cfg=[], rustflags="")

        with self.assertRaises(CONTRACT.CheckFailure):
            self.bind()

    def test_an_artifact_checksum_that_the_file_contradicts_is_refused(self):
        self.write_build()
        document = json.loads(self.build_path.read_text(encoding="utf-8"))
        document["executables"][PROBE.PROBE_ARTIFACT]["sha256"] = "e" * 64
        self.build_path.write_text(json.dumps(document), encoding="utf-8")

        with self.assertRaises(CONTRACT.CheckFailure):
            self.bind()

    def test_fixture_proofs_are_refused_by_a_production_run(self):
        self.write_proofs(fixture=True)

        with self.assertRaises(CONTRACT.CheckFailure):
            self.bind(proofs=True)

    def test_proofs_collected_from_another_tree_are_refused(self):
        self.write_proofs(build={"sources_sha256": "f" * 64})

        with self.assertRaises(CONTRACT.CheckFailure):
            self.bind(proofs=True)


class ResourceContractTests(ProbeTestCase):
    """The shared record and phase rules, exercised through the checker that
    consumes them."""

    def reject(self, case, call, *arguments, reason=None):
        with self.subTest(case=case):
            contract = self.contract()
            with self.assertRaises(CONTRACT.CheckFailure):
                getattr(contract, call)(*arguments)
            if reason is not None:
                self.assertTrue(
                    contract.first_failure.startswith(reason),
                    f"{case} was rejected for {contract.first_failure!r}, not {reason!r}",
                )

    # -- wire parsing -------------------------------------------------------

    def test_a_repeated_wire_key_is_refused_instead_of_silently_resolved(self):
        self.reject(
            "duplicate count",
            "parse_fields",
            b"soma-resource-probe-v1 kind=resource roots=0 roots=1\n",
        )
        self.reject("empty field name", "parse_fields", b"kind=resource =7\n")
        self.reject("non-ascii line", "parse_fields", b"kind=resource label=\xff\n")

    def test_parsing_keeps_the_record_marker_out_of_the_fields(self):
        fields = self.check.parse_fields(
            b"SOMA_RESOURCE_REPORT schema=4 kind=shutdown phase=after\n"
        )
        self.assertEqual(
            fields, {"schema": "4", "kind": "shutdown", "phase": "after"}
        )

    # -- record shape -------------------------------------------------------

    def test_a_record_states_its_own_kind_schema_and_identity(self):
        for case, overrides in {
            "kind": {"kind": "summary"},
            "schema": {"schema": "5"},
            "label": {"label": "another-observation"},
        }.items():
            self.reject(
                f"wrong {case}",
                "read_resource_record",
                "lifecycle-baseline",
                census_record("resource", "lifecycle-baseline", **overrides),
            )

    def test_an_unknown_field_is_not_read_as_a_harmless_extra(self):
        self.reject(
            "unknown field",
            "read_resource_record",
            "lifecycle-baseline",
            census_record("resource", "lifecycle-baseline", legacy_live_tasks="0"),
            reason="lifecycle-baseline-states-nothing-else",
        )

    def test_a_missing_count_is_not_defaulted(self):
        for key in CONTRACT.COUNT_KEYS:
            record = census_record("resource", "lifecycle-baseline")
            del record[key]
            self.reject(
                f"missing {key}",
                "read_resource_record",
                "lifecycle-baseline",
                record,
                reason="lifecycle-baseline-states-every-count",
            )

    def test_a_count_that_is_not_a_non_negative_integer_is_rejected(self):
        for case, value in {
            "boolean": True,
            "integer object": 1,
            "negative": "-1",
            "fractional": "1.5",
            "word": "none",
            "empty": "",
            "spaced": " 1",
        }.items():
            self.reject(
                f"{case} count",
                "read_resource_record",
                "lifecycle-baseline",
                census_record("resource", "lifecycle-baseline", roots=value),
                reason="lifecycle-baseline-counts-are-non-negative-integers",
            )

    # -- diagnostics and coverage ------------------------------------------

    def test_a_full_census_is_accepted_only_when_nothing_is_missing(self):
        counts = self.check.read_resource_record(
            "lifecycle-baseline",
            census_record(
                "resource", "lifecycle-baseline",
                roots="5", owned_fds="5",
                msg_capacity="577", msg_available="577",
                byte_capacity="1048576", byte_available="1048576",
            ),
        )
        self.assertEqual(counts["roots"], 5)
        self.assertEqual(set(counts), set(CONTRACT.COUNT_KEYS))

    def test_an_incomplete_census_never_passes_as_a_clean_zero(self):
        for case, coverage in {
            "one unwired family": "peer",
            "post-owner coverage": CONTRACT.AFTER_COVERAGE,
        }.items():
            self.reject(
                case,
                "read_resource_record",
                "lifecycle-baseline",
                census_record("resource", "lifecycle-baseline", coverage=coverage),
                reason="lifecycle-baseline-coverage",
            )

    def test_a_malformed_diagnostic_is_not_read_as_a_verdict(self):
        for case, overrides in {
            "empty coverage": {"coverage": ""},
            "unknown family": {"coverage": "peer,made-up-family"},
            "repeated family": {"coverage": "peer,peer"},
            "out of order": {"coverage": "peer,job"},
            "fault count": {"faults": "1"},
            "unreadable fault count": {"faults": "some"},
            "named fault": {"first_fault": "a root lease outlived every tracked task"},
            "empty fault": {"first_fault": ""},
        }.items():
            self.reject(
                case,
                "read_resource_record",
                "lifecycle-baseline",
                census_record("resource", "lifecycle-baseline", **overrides),
            )

    def test_a_pool_that_does_not_account_for_its_capacity_is_rejected(self):
        for case, overrides, reason in (
            (
                "message slots",
                {"msg_capacity": "8", "msg_available": "4"},
                "lifecycle-baseline-message-slots-account-for-their-capacity",
            ),
            (
                "byte credits",
                {"byte_capacity": "8", "byte_available": "4"},
                "lifecycle-baseline-byte-credits-account-for-their-capacity",
            ),
        ):
            self.reject(
                case,
                "read_resource_record",
                "lifecycle-baseline",
                census_record("resource", "lifecycle-baseline", **overrides),
                reason=reason,
            )

    # -- the teardown boundary ---------------------------------------------

    def test_the_recorded_boundary_is_exactly_before_joined_after(self):
        phases = self.check.read_shutdown_sequence("shutdown", shutdown_sequence())
        self.assertEqual(list(phases), ["before", "joined", "after"])
        self.assertEqual(phases["before"]["roots"], 2)
        self.assertEqual(phases["after"]["roots"], 0)

    def test_a_boundary_that_is_not_the_full_ordered_sequence_is_rejected(self):
        before, joined, after = shutdown_sequence()
        for case, records in {
            "missing joined": [before, after],
            "missing after": [before, joined],
            "repeated joined": [before, joined, joined, after],
            "reordered": [joined, before, after],
            "empty": [],
        }.items():
            self.reject(
                case, "read_shutdown_sequence", "shutdown", records,
                reason="shutdown-phase-sequence",
            )

    def test_joined_must_settle_its_tasks_and_return_every_slot_and_credit(self):
        for key in CONTRACT.SETTLED_BY_JOIN_KEYS:
            before, joined, after = shutdown_sequence()
            joined[key] = "1"
            self.reject(f"retained {key}", "read_shutdown_sequence", "shutdown",
                        [before, joined, after])
        for case, overrides in {
            "message slots still out": {"msg_queued": "4"},
            "byte credits still out": {"byte_held": "4096"},
            "capacity that does not add up": {"msg_available": "400"},
        }.items():
            before, joined, after = shutdown_sequence()
            joined.update(overrides)
            self.reject(case, "read_shutdown_sequence", "shutdown",
                        [before, joined, after])

    def test_after_must_release_every_witnessed_lifetime(self):
        for key in CONTRACT.WITNESSED_KEYS:
            self.reject(
                f"residual {key}",
                "read_shutdown_sequence",
                "shutdown",
                shutdown_sequence(**{key: "1"}),
                reason=f"shutdown-after-{key}",
            )

    def test_after_must_leave_no_owner_channel_behind(self):
        for key in CONTRACT.AFTER_CHANNEL_KEYS:
            self.reject(
                f"residual {key}",
                "read_shutdown_sequence",
                "shutdown",
                shutdown_sequence(**{key: "1"}),
                reason=f"shutdown-after-{key}",
            )

    def test_after_is_pinned_to_the_coverage_collect_after_owners_can_report(self):
        surviving = CONTRACT.AFTER_COVERAGE.split(",")
        for case, coverage in {
            "claimed full census": CONTRACT.COMPLETE_COVERAGE,
            "another family lost": ",".join(surviving + ["owner-channels"]),
            "a family quietly reporting": ",".join(surviving[1:]),
        }.items():
            self.reject(
                case,
                "read_shutdown_sequence",
                "shutdown",
                shutdown_sequence(coverage=coverage),
                reason="shutdown-after-coverage",
            )

    def test_after_still_states_every_count_and_diagnostic(self):
        record = shutdown_sequence()
        del record[2]["payload_storage"]
        self.reject("missing count", "read_shutdown_sequence", "shutdown", record,
                    reason="shutdown-after-states-every-count")
        self.reject(
            "unknown field",
            "read_shutdown_sequence",
            "shutdown",
            shutdown_sequence(witness_note="clean"),
            reason="shutdown-after-states-nothing-else",
        )


if __name__ == "__main__":
    unittest.main()

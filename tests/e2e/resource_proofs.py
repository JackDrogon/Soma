"""Case list, wire parser and strict validator for native resource proofs.

A *proof* is one `native-resource-proof` line a real `cfg(test)` negative
control printed while it was holding a real resource. This module is the one
place that decides which cases exist, what a proof line is, and whether a
collected run may be believed. The collector produces; a later checker
consumes; both read the rules from here.

Three rules run through all of it:

* A case is named, not inferred. Nothing here derives "which test ran" from a
  binary's test list or from a historical PASS, and nothing accepts a name it
  does not already know.
* Every number comes off the wire. A case declares *which* counts it is about;
  the values, and therefore every delta, are read from the observed baseline
  and residual records. No expected count is written down here.
* Provenance is part of the verdict. A receipt is only as good as the exact
  executable and the exact sources it was built from, so a manifest that names
  a commit but no file checksums is rejected the same way a hash mismatch is.

The wire format is `census.rs::emit_native_resource_proof`:

    native-resource-proof case=<short> phase=<phase> <NativeResourceSnapshot::fields()>

`first_fault` is free text and may contain spaces, so it is the trailing field
and is preserved whole.

Record shape, count syntax and the owner-family vocabulary are not re-decided
here; they come from `resource_contract`, which the probe checker also uses.
"""

import json
import os
import re

import build_manifest
from build_manifest import is_sha256 as _is_sha256
from build_manifest import sha256_bytes, sha256_file  # noqa: F401 - re-exported for collectors.
from resource_contract import (
    COUNT_KEYS,
    DIAGNOSTIC_KEYS,
    COMPLETE_COVERAGE,
    CheckFailure,
    ResourceContract,
    _is_count,
)

MANIFEST_SCHEMA = "soma-native-resource-proofs-v1"

PROOF_PREFIX = "native-resource-proof"
# `first_fault` is last on the wire precisely because it is the only field
# whose value may contain spaces.
FREE_TEXT_KEY = "first_fault"
NO_FAULT = "none"

BASELINE_PHASE = "baseline"
# Two ways a case can show a resource still being held: the owner is still
# there and retaining it, or every owner is gone and the resource outlived
# them. Both are residual observations and both must fail a residual-zero
# check.
RESIDUAL_PHASES = ("retained", "abandoned")
RELEASED_PHASE = "released"
PHASES = (BASELINE_PHASE, *RESIDUAL_PHASES, RELEASED_PHASE)

# Verdicts a receipt can carry. The distinction that matters is that a case
# whose libtest run PASSED still reports FAIL for its residual acceptance
# check: that failure is the proof.
PASS = "PASS"
FAIL = "FAIL"

# Executables a case can live in. `lib` is the libtest unittest binary of the
# `soma-unit` package (crate root `src/unit.rs`, the whole source tree compiled
# as one crate); the rest are Cargo integration test binaries named after their
# file in `tests/`.
LIB_EXECUTABLE = "lib"

# Wall budget per case, in seconds. Each tier is the deadline the case already
# sets for itself, read off the test, not a margin chosen here: a budget below
# a case's own deadline would report a collector timeout for a run that was
# still inside its limit, and a budget above it would hide a real hang.
#
# * unit -- in-process, no child.
# * sandbox -- `run_isolated_child` re-executes under `timeout ... 10s` plus a
#   2s kill grace.
# * runner -- `tests/identify_lifecycle.rs` drives a real server through a
#   shell runner under its own `timeout ... 70s` plus a 2s kill grace.
#
# The ceiling is hard, and it is the largest stated deadline rather than a
# global allowance: a case that needs longer is a decision for the caller.
UNIT_BUDGET_SECONDS = 15
SANDBOX_BUDGET_SECONDS = 30
RUNNER_BUDGET_SECONDS = 75
MAX_BUDGET_SECONDS = RUNNER_BUDGET_SECONDS

# A sandbox case re-executes itself as a guarded child. The child test exists
# only to be spawned with its env guard set; run directly it returns early and
# reports a vacuous pass, so no receipt may ever name one.
GUARDED_CHILD_SUFFIX = "_child"

_RUNNING_PATTERN = re.compile(r"^running (\d+) tests?$", re.MULTILINE)
_RESULT_PATTERN = re.compile(
    r"^test result: (?P<outcome>\w+)\. (?P<passed>\d+) passed; (?P<failed>\d+) failed; "
    r"(?P<ignored>\d+) ignored; (?P<measured>\d+) measured;",
    re.MULTILINE,
)
_TEST_ANNOUNCE_PATTERN = re.compile(r"^test (\S+) \.\.\.")
_OK_ONE_TEST = ("ok", "1", "0", "0", "0")


def _libtest_events(stdout):
    """Libtest control events in order, matched as line prefixes.

    Child `--nocapture` stdout is inherited onto the same stream, so a
    sandbox wrapper is two runs interleaved rather than one summary. Other
    lines (proof records, a trailing `ok`) are not events.
    """
    for line in stdout.splitlines():
        running = _RUNNING_PATTERN.fullmatch(line)
        if running is not None:
            yield ("running", running.group(1))
            continue
        result = _RESULT_PATTERN.match(line)
        if result is not None:
            yield (
                "result",
                (
                    result.group("outcome"),
                    result.group("passed"),
                    result.group("failed"),
                    result.group("ignored"),
                    result.group("measured"),
                ),
            )
            continue
        announced = _TEST_ANNOUNCE_PATTERN.match(line)
        if announced is not None:
            yield ("test", announced.group(1))


class ProofRejected(CheckFailure):
    """A receipt, manifest or proof line that may not be believed."""


class Case:
    """One test this module is willing to accept a receipt for.

    `residual_keys` is the contract, not an observation: it says which counts
    the case is *about*, so that the residual and released records are read
    against the right fields and a case is not let off by a count it never
    claimed to move. The values themselves are always read from the wire.
    """

    def __init__(
        self,
        short,
        test,
        source,
        *,
        executable=LIB_EXECUTABLE,
        phases=(),
        residual_keys=(),
        residual_fault=False,
        budget=UNIT_BUDGET_SECONDS,
        child_test=None,
    ):
        self.short = short
        self.test = test
        self.source = source
        self.executable = executable
        self.phases = tuple(phases)
        self.residual_keys = tuple(residual_keys)
        self.residual_fault = residual_fault
        self.budget = budget
        # Exact guarded child this wrapper may inherit on stdout; never a case.
        self.child_test = child_test

    @property
    def emits_proofs(self):
        return bool(self.phases)

    @property
    def residual_phase(self):
        for phase in self.phases:
            if phase in RESIDUAL_PHASES:
                return phase
        return None

    @property
    def releases(self):
        return RELEASED_PHASE in self.phases


def _proof(short, module, source, phases, residual_keys, *, fault=False):
    return Case(
        short,
        f"{module}::{short}",
        source,
        phases=phases,
        residual_keys=residual_keys,
        residual_fault=fault,
    )


_CENSUS = "runtime::census::resource_census::tests::owner"
_CENSUS_SOURCE = "src/runtime/census/resource_census.rs"
_CHANNEL = "runtime::channel::sender::tests"
_CHANNEL_SOURCE = "src/runtime/channel/sender.rs"

# The seven real negative controls that print proofs. Each drives a genuine
# carrier and is already asserting the movement; the proof is the same
# snapshot the assertions used, written down.
PROOF_CASES = (
    # A task, its lease and its root are three separate lifetimes, and none of
    # them may be cleared by the other two going away.
    _proof(
        "a_retained_task_lease_and_root_only_clear_when_they_are_released",
        _CENSUS,
        _CENSUS_SOURCE,
        (BASELINE_PHASE, "retained", RELEASED_PHASE),
        ("tasks_live", "join_debt", "roots", "owned_fds", "registrations", "leases"),
    ),
    # Finishing is not reaping. The live count falls on its own while the
    # unobserved exit stays owed, so only `join_debt` is this case's subject --
    # the root is still registered in the released record and must not be
    # compared against the baseline.
    _proof(
        "a_finished_task_stops_being_live_while_its_join_debt_remains",
        _CENSUS,
        _CENSUS_SOURCE,
        (BASELINE_PHASE, "retained", RELEASED_PHASE),
        ("join_debt",),
    ),
    # The owner table is gone and a borrower still holds the root open, which
    # is also the one case whose residual record carries a real fault.
    _proof(
        "a_leased_descriptor_survives_the_owner_that_registered_it",
        _CENSUS,
        _CENSUS_SOURCE,
        (BASELINE_PHASE, "abandoned", RELEASED_PHASE),
        ("roots", "owned_fds", "registrations", "leases"),
        fault=True,
    ),
    # A handed-off descriptor moved, it did not close.
    _proof(
        "a_handed_off_descriptor_stays_owned_until_its_new_owner_drops_it",
        _CENSUS,
        _CENSUS_SOURCE,
        (BASELINE_PHASE, "retained", RELEASED_PHASE),
        ("owned_fds", "registrations"),
    ),
    # A committed slot and its byte credit stay spoken for until the chunk
    # itself is dropped. The pool capacity the case brings into existence is
    # deliberately not a residual key: capacity does not return to a baseline
    # that had no pool at all.
    _proof(
        "a_held_message_slot_and_byte_credit_stay_visible_until_the_chunk_is_dropped",
        _CENSUS,
        _CENSUS_SOURCE,
        (BASELINE_PHASE, "retained", RELEASED_PHASE),
        ("msg_queued", "byte_held", "payload_bytes", "payload_storage"),
    ),
    # A reservation holds an empty slot, which is not a queued message.
    _proof(
        "a_held_reservation_keeps_its_slot_spoken_for_until_it_is_let_go",
        _CHANNEL,
        _CHANNEL_SOURCE,
        (BASELINE_PHASE, "retained", RELEASED_PHASE),
        ("msg_reserved",),
    ),
    # Persistent debt: the table is gone and nothing can settle the exit, so
    # this case has no released phase at all and therefore cannot fake one.
    _proof(
        "an_abandoned_task_keeps_owing_its_exit_after_its_table_is_gone",
        _CENSUS,
        _CENSUS_SOURCE,
        (BASELINE_PHASE, "abandoned"),
        ("tasks_live", "join_debt"),
    ),
)


def _supporting(
    test, source, *, executable=LIB_EXECUTABLE, budget=UNIT_BUDGET_SECONDS, child_test=None
):
    return Case(
        test.rsplit("::", 1)[-1],
        test,
        source,
        executable=executable,
        budget=budget,
        child_test=child_test,
    )


# Existing cleanup and release proofs that carry no proof line. They are part
# of the same body of evidence and are executed and receipted the same way;
# their verdict is just the libtest result.
SUPPORTING_CASES = (
    _supporting(f"{_CENSUS}::a_panicking_task_releases_its_witness_with_its_future", _CENSUS_SOURCE),
    _supporting(
        f"{_CENSUS}::a_task_cancelled_before_its_first_poll_is_live_until_it_is_reaped",
        _CENSUS_SOURCE,
    ),
    _supporting(f"{_CENSUS}::a_stale_payload_stays_counted_until_someone_drops_it", _CENSUS_SOURCE),
    _supporting(
        f"{_CENSUS}::dropping_an_observer_carrier_does_not_hide_retained_payload_or_storage",
        _CENSUS_SOURCE,
    ),
    _supporting(
        "app::driver::tests::role_driver_supervision_runs_in_a_fresh_sandbox",
        "src/app/driver.rs",
        budget=SANDBOX_BUDGET_SECONDS,
        child_test="app::driver::tests::role_driver_supervision_child",
    ),
    _supporting(
        'runtime::native_endpoint::native_endpoint::tests::open_admission_failures_roll_back_and_allow_retry',
        'src/runtime/native_endpoint/native_endpoint.rs',
        child_test='runtime::native_endpoint::native_endpoint::tests::open_admission_rollback_and_retry_child',
    ),
    _supporting(
        "runtime::flow::tests::destructive_read_runs_only_after_all_reservations_and_commits_without_growth",
        "src/runtime/flow/mod.rs",
    ),
    _supporting(
        "runtime::flow::tests::byte_credit_failure_returns_the_reserved_message_slot_without_reading",
        "src/runtime/flow/mod.rs",
    ),
    _supporting(
        "runtime::flow::tests::fallible_storage_failure_returns_message_and_byte_reservations",
        "src/runtime/flow/mod.rs",
    ),
    _supporting(
        "runtime::flow::tests::nonproductive_read_results_release_every_reservation",
        "src/runtime/flow/mod.rs",
    ),
    _supporting(
        "runtime::flow::pending_write::tests::a_partial_write_shortens_the_pending_payload_without_returning_its_storage",
        "src/runtime/flow/pending_write.rs",
    ),
    _supporting(
        "runtime::witness::payload::tests::payload_follows_its_carrier_and_a_commit_keeps_the_storage",
        "src/runtime/witness/payload.rs",
    ),
    _supporting(
        f"{_CHANNEL}::a_pending_send_does_not_consume_a_slot_before_the_channel_admits_it",
        _CHANNEL_SOURCE,
    ),
    _supporting(
        f"{_CHANNEL}::a_pending_send_takes_the_slot_that_freed_and_keeps_its_payload",
        _CHANNEL_SOURCE,
    ),
    _supporting(
        f"{_CHANNEL}::a_channel_survives_its_owner_and_leaves_the_census_when_both_halves_do",
        _CHANNEL_SOURCE,
    ),
    _supporting(
        'tty::client_tty::tty_driver::tests::tty_transport::a_cancelled_tty_task_retires_the_output_it_never_wrote',
        'src/tty/client_tty/tty_driver.rs',
    ),
    _supporting(
        'tty::client_tty::tty_driver::tests::tty_transport::a_tty_task_dropped_before_its_first_poll_retires_its_queued_output',
        'src/tty/client_tty/tty_driver.rs',
    ),
    _supporting(
        "runtime::io_resources::io_resources::tests::active_tty_panic_retains_root_for_tracked_restore",
        "src/runtime/io_resources/io_resources.rs",
    ),
    _supporting(
        "tmux_transport::codec::tests::codec_drops_unbound_or_stale_descriptors", "src/tmux_transport/codec.rs"
    ),
    _supporting(
        "tmux_transport::codec::tests::codec_enforces_existing_maximum_and_rejects_only_malformed_lengths",
        "src/tmux_transport/codec.rs",
    ),
    _supporting(
        "tmux_transport::codec::tests::codec_malformed_frame_reclaims_ancillary_and_queue_full_returns_owned_frame",
        "src/tmux_transport/codec.rs",
    ),
    # The two outer wrappers of the real identify lifecycle runner. They drive
    # a real server through a shell runner and carry their own 70s deadline,
    # so they are the only cases on the runner tier.
    _supporting(
        "raw_identify_peers_release_owned_descriptors_and_leave_server_live",
        "tests/identify_lifecycle.rs",
        executable="identify_lifecycle",
        budget=RUNNER_BUDGET_SECONDS,
    ),
    _supporting(
        "retained_owned_descriptor_is_a_red_negative_control",
        "tests/identify_lifecycle.rs",
        executable="identify_lifecycle",
        budget=RUNNER_BUDGET_SECONDS,
    ),
)

CASES = PROOF_CASES + SUPPORTING_CASES
CASES_BY_TEST = {case.test: case for case in CASES}
EXECUTABLES = tuple(sorted({case.executable for case in CASES}))
# Every file a listed case is defined in. The source manifest must checksum at
# least these, which is what makes "built from HEAD" unacceptable as a label.
REQUIRED_SOURCES = tuple(sorted({case.source for case in CASES}))


def libtest_argv(executable_path, case):
    """The exact argv a case is executed with.

    One test, one process, no capture: `--exact` so the filter cannot widen,
    `--nocapture` so the proof reaches stdout at all, `--test-threads=1` so
    the per-thread witness counts belong to this case alone.
    """
    return [
        os.fspath(executable_path),
        case.test,
        "--exact",
        "--nocapture",
        "--test-threads=1",
    ]


class ProofValidator(ResourceContract):
    """Reads proof lines, case runs and whole manifests, and refuses the rest.

    Inherits the assertion vocabulary and the shared record rules so that a
    count, a duplicated key or an owner family means exactly what it means to
    the probe checker.
    """

    def fail(self, message):
        if self.first_failure is None:
            self.first_failure = message
        self.on_failure(message)
        raise ProofRejected(message)

    # -- one proof line -----------------------------------------------------

    def read_proof_line(self, label, line):
        """Split one proof line, keeping `first_fault` whole.

        Under `--nocapture` libtest writes its own `test <name> ...` prefix on
        the same line, so the record starts at the marker rather than at the
        start of the line. The free-text field is then cut off before the
        shared splitter runs, so the spaces inside a fault reason can never be
        mistaken for field separators while the rest of the record still gets
        the shared duplicate and empty-name rules.
        """
        if isinstance(line, (bytes, bytearray)):
            try:
                line = bytes(line).decode("ascii")
            except UnicodeDecodeError as error:
                self.fail(f"{label}: proof line is not ASCII: {error}")
        line = line.rstrip("\n")

        marker = f"{PROOF_PREFIX} "
        self.assert_equal(f"{label}-states-one-record", line.count(marker), 1)
        record = line[line.index(marker) + len(marker) :]

        fault_marker = f" {FREE_TEXT_KEY}="
        head, separator, fault = record.partition(fault_marker)
        self.assert_true(
            f"{label}-states-{FREE_TEXT_KEY}-last",
            separator != "" and fault_marker not in fault,
            f"expected exactly one trailing {FREE_TEXT_KEY!r} field: {line!r}",
        )
        fields = self.parse_fields(head)
        fields[FREE_TEXT_KEY] = fault
        return fields

    def read_observation(self, case, line):
        """One proof line, read as an observation of `case`."""
        label = f"{case.short}-line"
        record = self.read_proof_line(label, line)

        self.assert_equal(f"{label}-case", record.get("case"), case.short)
        phase = record.get("phase")
        self.assert_true(
            f"{label}-phase-is-known", phase in PHASES, f"unknown phase {phase!r}"
        )
        label = f"{case.short}-{phase}"

        allowed = {"case", "phase", *COUNT_KEYS, *DIAGNOSTIC_KEYS}
        self.assert_equal(f"{label}-states-nothing-else", sorted(set(record) - allowed), [])
        counts = self._read_counts(label, record)

        faults = record["faults"]
        self.assert_true(
            f"{label}-faults-is-a-count", _is_count(faults), f"faults={faults!r}"
        )
        coverage = self._read_partial_coverage(label, record)
        return {
            "phase": phase,
            "counts": counts,
            "coverage": coverage,
            "faults": int(faults),
            FREE_TEXT_KEY: record[FREE_TEXT_KEY],
        }

    def _read_partial_coverage(self, label, record):
        """A proof is taken mid-flight, so it is never a full census.

        The shared reader owns what a well-formed coverage string is; passing
        the observed value as its own expectation runs those rules without
        pinning a constant here, because which families can report is decided
        by the collector the case happened to call. What this module does
        decide is that `complete` is never one of the answers: a proof that
        claimed a full census would be claiming to be a gate verdict.
        """
        coverage = record.get("coverage")
        self._read_coverage(label, record, coverage)
        self.assert_true(
            f"{label}-coverage-is-partial",
            coverage != COMPLETE_COVERAGE,
            "a mid-flight proof may not claim a complete census",
        )
        return coverage

    # -- one case run -------------------------------------------------------

    def read_libtest_summary(self, case, stdout):
        """The declared libtest run, and only that run, really ran.

        A filter that matched nothing, an ignored test or a widened run all
        report a green summary, so each is refused by name rather than by
        trusting the outcome word. A sandbox wrapper inherits its guarded
        child's `--nocapture` stdout; that child is allowed only when the
        case names it, and it must be its own one-test passing run.
        """
        label = f"{case.short}-libtest"
        expected = [("running", "1"), ("test", case.test)]
        if case.child_test:
            expected.extend(
                [
                    ("running", "1"),
                    ("test", case.child_test),
                    ("result", _OK_ONE_TEST),
                ]
            )
        expected.append(("result", _OK_ONE_TEST))
        self.assert_equal(f"{label}-events", list(_libtest_events(stdout)), expected)

    def read_case_run(self, case, stdout):
        """Everything one case's stdout has to say, as a receipt body."""
        self.read_libtest_summary(case, stdout)

        lines = [line for line in stdout.splitlines() if PROOF_PREFIX in line]
        observations = [self.read_observation(case, line) for line in lines]
        self.assert_equal(
            f"{case.short}-phase-sequence",
            [observation["phase"] for observation in observations],
            list(case.phases),
        )
        return observations

    # -- the movement the case exists to show -------------------------------

    def read_case_verdict(self, case, observations):
        """Compare the residual and released records against the baseline.

        Every number here comes from `observations`; the only thing this
        module supplies is which counts the case claimed to be about.
        """
        if not case.emits_proofs:
            return {"test": PASS}

        by_phase = {observation["phase"]: observation for observation in observations}
        baseline = by_phase[BASELINE_PHASE]
        self.assert_equal(f"{case.short}-baseline-faults", baseline["faults"], 0)

        residual = by_phase[case.residual_phase]
        retained = self._deltas(case, baseline, residual)
        self.assert_true(
            f"{case.short}-{case.residual_phase}-retains-its-resource",
            all(delta > 0 for delta in retained.values()),
            f"nothing was still held: {retained}",
        )
        self._read_fault(case, residual)

        verdict = {
            "test": PASS,
            # The residual record is the proof: it fails a residual-zero check
            # on purpose, and a run where it passed would be the broken one.
            "residual_phase": case.residual_phase,
            "residual_acceptance": FAIL,
            "retained": retained,
        }
        if not case.releases:
            # A persistent debt has no release to claim.
            verdict["released_acceptance"] = None
            return verdict

        released = by_phase[RELEASED_PHASE]
        self.assert_equal(f"{case.short}-released-faults", released["faults"], 0)
        self.assert_equal(
            f"{case.short}-released-returns-its-resource",
            self._deltas(case, baseline, released),
            {key: 0 for key in case.residual_keys},
        )
        verdict["released_acceptance"] = PASS
        return verdict

    def _deltas(self, case, baseline, observation):
        """Movement of the case's own counts, and only those.

        A case is judged on what it claimed to hold. Pool capacity a case
        brought into existence, and roots another part of the test still owns,
        are not compared: a released record is not a census.
        """
        return {
            key: observation["counts"][key] - baseline["counts"][key]
            for key in case.residual_keys
        }

    def _read_fault(self, case, residual):
        fault = residual[FREE_TEXT_KEY]
        if not case.residual_fault:
            self.assert_equal(f"{case.short}-residual-faults", residual["faults"], 0)
            self.assert_equal(f"{case.short}-residual-first-fault", fault, NO_FAULT)
            return
        self.assert_true(
            f"{case.short}-residual-faults", residual["faults"] > 0, "expected a fault"
        )
        self.assert_true(
            f"{case.short}-residual-first-fault-is-text",
            fault != NO_FAULT and fault.strip() == fault and fault != "",
            f"first_fault={fault!r}",
        )

    # -- provenance ---------------------------------------------------------

    def read_build_manifest(self, build, executables, *, source_root=None, artifacts=True):
        """The build contract a producer has to expose.

        A label is not provenance. The shared manifest rules decide what a
        build is and re-hash the files it names; what this module adds is the
        part only a case list knows -- that every file a listed case is
        defined in is among those inputs, and that every executable a case
        runs in was frozen by that build. The manifest may name more
        artifacts than the cases use: a probe binary and a libtest executable
        built from one tree are expected to differ from each other.
        """
        label = "build"
        build_manifest.read_manifest(
            self, build, label=label, source_root=source_root, artifacts=artifacts
        )
        self.assert_equal(
            f"{label}-sources-cover-every-case-file",
            sorted(path for path in REQUIRED_SOURCES if path not in build["sources"]),
            [],
        )
        self.assert_equal(
            f"{label}-executables-cover-every-case",
            sorted(name for name in executables if name not in build["executables"]),
            [],
        )

    # -- the whole document -------------------------------------------------

    def read_manifest(
        self, document, output_root, *, allow_fixture=False, source_root=None, artifacts=True
    ):
        """Validate a collected manifest against the files it points at.

        `output_root` is where the collector wrote the captured streams; they
        are re-hashed here, so a receipt that was edited after the fact fails
        on its own checksum.
        """
        self.assert_equal("schema", document.get("schema"), MANIFEST_SCHEMA)
        fixture = document.get("fixture")
        self.assert_true(
            "fixture-flag-is-stated", isinstance(fixture, bool), repr(fixture)
        )
        # A run against a stand-in executable proves nothing about the product.
        # It is allowed to exist, and allowed to be read only by something that
        # asked for a fixture.
        self.assert_true(
            "is-not-a-fixture-in-production",
            allow_fixture or not fixture,
            "this manifest was produced against a fake executable",
        )

        self.read_build_manifest(
            document.get("build") or {},
            EXECUTABLES,
            source_root=source_root,
            artifacts=artifacts,
        )

        receipts = document.get("receipts")
        self.assert_true("receipts-is-a-list", isinstance(receipts, list), repr(type(receipts)))
        named = [receipt.get("test") for receipt in receipts]
        self.assert_equal(
            "receipts-name-known-cases",
            sorted(name for name in named if name not in CASES_BY_TEST),
            [],
        )
        self.assert_equal("receipts-are-unique", len(set(named)), len(named))
        self.assert_equal(
            "receipts-cover-every-case",
            sorted(test for test in CASES_BY_TEST if test not in set(named)),
            [],
        )

        built = document["build"]["executables"]
        return {
            receipt["test"]: self.read_receipt(receipt, output_root, built)
            for receipt in receipts
        }

    def read_receipt(self, receipt, output_root, built):
        case = CASES_BY_TEST[receipt["test"]]
        label = case.short

        self.assert_true(
            f"{label}-is-not-a-guarded-child",
            not case.test.rsplit("::", 1)[-1].endswith(GUARDED_CHILD_SUFFIX),
            "a guarded child test reports a vacuous pass when run directly",
        )
        self.assert_equal(f"{label}-executable", receipt.get("executable"), case.executable)
        self.assert_equal(
            f"{label}-executable-checksum",
            receipt.get("executable_sha256"),
            built[case.executable]["sha256"],
        )

        budget = receipt.get("timeout_seconds")
        self.assert_equal(f"{label}-budget", budget, case.budget)
        self.assert_true(
            f"{label}-budget-is-bounded",
            isinstance(budget, int) and 0 < budget <= MAX_BUDGET_SECONDS,
            repr(budget),
        )
        self.assert_equal(f"{label}-timed-out", receipt.get("timed_out"), False)
        self.assert_equal(f"{label}-exit-status", receipt.get("exit_status"), 0)
        self.assert_equal(
            f"{label}-argv",
            receipt.get("argv"),
            libtest_argv(built[case.executable]["path"], case),
        )

        stdout = self._read_stream(label, receipt, output_root, "stdout")
        self._read_stream(label, receipt, output_root, "stderr")
        observations = self.read_case_run(case, stdout)
        self.assert_equal(
            f"{label}-observations", receipt.get("observations"), observations
        )
        verdict = self.read_case_verdict(case, observations)
        self.assert_equal(f"{label}-verdict", receipt.get("verdict"), verdict)
        return verdict

    def _read_stream(self, label, receipt, output_root, stream):
        relative = receipt.get(f"{stream}_path")
        recorded = receipt.get(f"{stream}_sha256")
        self.assert_true(
            f"{label}-{stream}-checksum-shape", _is_sha256(recorded), repr(recorded)
        )
        path = os.path.join(output_root, relative or "")
        self.assert_true(
            f"{label}-{stream}-exists", relative and os.path.isfile(path), repr(relative)
        )
        with open(path, "rb") as handle:
            payload = handle.read()
        self.assert_equal(f"{label}-{stream}-matches-its-checksum", sha256_bytes(payload), recorded)
        return payload.decode("utf-8", "replace")


def validate_manifest_file(path, *, allow_fixture=False, source_root=None, artifacts=True):
    """Read and validate a written manifest, resolving streams beside it."""
    with open(path, "r", encoding="utf-8") as handle:
        document = json.load(handle)
    validator = ProofValidator()
    verdicts = validator.read_manifest(
        document,
        os.path.dirname(os.path.abspath(path)),
        allow_fixture=allow_fixture,
        source_root=source_root,
        artifacts=artifacts,
    )
    return document, verdicts

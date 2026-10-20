#!/usr/bin/env python3
"""Deterministic tests for the native resource proof validator and collector.

Nothing here builds or runs Soma. The validator is exercised against real
`--nocapture` stdout captured from the cfg(test) emitters, against mutations
of that stdout, and against a deterministic fake test executable. That is the
point: the validator has to be trustworthy *before* a real collection is run
against a frozen build, and a fake executable must never be able to produce
something a production consumer would accept.

Run directly: `python3 tests/e2e/test_resource_proofs.py`.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from resource_proofs import (  # noqa: E402
    CASES,
    CASES_BY_TEST,
    COUNT_KEYS,
    MANIFEST_SCHEMA,
    PROOF_CASES,
    REQUIRED_SOURCES,
    ProofRejected,
    ProofValidator,
    libtest_argv,
    sha256_bytes,
)

import build_manifest  # noqa: E402

COLLECTOR = os.path.join(HERE, "collect-resource-proofs.py")
SOURCE_ROOT = os.path.dirname(os.path.dirname(HERE))


def write_fake_build(root, executable):
    """A build manifest for a stand-in executable, in the real manifest shape.

    The source checksums are the repository's own, because that is what the
    collector re-scans. What makes this unusable as evidence is the `--fixture`
    flag on the run, not a weaker manifest: a fixture that were allowed to be
    malformed would not be testing the production path at all.
    """
    frozen = {
        name: {"path": executable, "sha256": build_manifest.sha256_file(executable)}
        for name in ("lib", "identify_lifecycle")
    }
    document = build_manifest.build_document(
        {
            "source": "deterministic-fake-tree",
            "toolchain": "nightly-2026-03-03",
            "profile": "test",
            "cfg": [],
            "rustflags": "",
            "argv": ["fake-cargo", "test", "--no-run"],
        },
        build_manifest.scan_sources(SOURCE_ROOT),
        frozen,
        {},
    )
    path = os.path.join(root, "build-manifest.json")
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(document, handle, indent=2, sort_keys=True)
    return path

LEASED = CASES_BY_TEST[
    "runtime::census::resource_census::tests::owner::a_leased_descriptor_survives_the_owner_that_registered_it"
]
ABANDONED = CASES_BY_TEST[
    "runtime::census::resource_census::tests::owner::an_abandoned_task_keeps_owing_its_exit_after_its_table_is_gone"
]

# Real stdout, captured from `--exact --nocapture --test-threads=1` on the
# leased-descriptor case. The `abandoned` record is the one that carries a
# fault reason with spaces in it.
LEASED_STDOUT = """
running 1 test
test runtime::census::resource_census::tests::owner::a_leased_descriptor_survives_the_owner_that_registered_it ... native-resource-proof case=a_leased_descriptor_survives_the_owner_that_registered_it phase=baseline tasks_live=0 join_debt=0 roots=0 owned_fds=0 registrations=0 leases=0 msg_capacity=0 msg_available=0 msg_reserved=0 msg_queued=0 byte_capacity=0 byte_available=0 byte_held=0 payload_bytes=0 payload_storage=0 coverage=resources,public-flow,endpoint,control,job,file,peer,tty,transit,transport-locals,owner-channels,scm-rights faults=0 first_fault=none
native-resource-proof case=a_leased_descriptor_survives_the_owner_that_registered_it phase=abandoned tasks_live=0 join_debt=0 roots=1 owned_fds=1 registrations=1 leases=1 msg_capacity=0 msg_available=0 msg_reserved=0 msg_queued=0 byte_capacity=0 byte_available=0 byte_held=0 payload_bytes=0 payload_storage=0 coverage=resources,public-flow,endpoint,control,job,file,peer,tty,transit,transport-locals,scm-rights faults=1 first_fault=a root lease outlived every tracked task
native-resource-proof case=a_leased_descriptor_survives_the_owner_that_registered_it phase=released tasks_live=0 join_debt=0 roots=0 owned_fds=0 registrations=0 leases=0 msg_capacity=0 msg_available=0 msg_reserved=0 msg_queued=0 byte_capacity=0 byte_available=0 byte_held=0 payload_bytes=0 payload_storage=0 coverage=resources,public-flow,endpoint,control,job,file,peer,tty,transit,transport-locals,scm-rights faults=0 first_fault=none
ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 550 filtered out; finished in 0.00s
"""

# Real stdout from the byte-credit case, whose released record keeps the pool
# capacity it created. It is here so that "released" is proved to compare only
# the counts the case claimed, not everything on the wire.
CREDIT_CASE = CASES_BY_TEST[
    "runtime::census::resource_census::tests::owner::"
    "a_held_message_slot_and_byte_credit_stay_visible_until_the_chunk_is_dropped"
]
_CREDIT = "a_held_message_slot_and_byte_credit_stay_visible_until_the_chunk_is_dropped"
_ALL_FAMILIES = (
    "resources,public-flow,endpoint,control,job,file,peer,tty,transit,"
    "transport-locals,owner-channels,scm-rights"
)
CREDIT_STDOUT = f"""
running 1 test
test {CREDIT_CASE.test} ... native-resource-proof case={_CREDIT} phase=baseline tasks_live=0 join_debt=0 roots=0 owned_fds=0 registrations=0 leases=0 msg_capacity=0 msg_available=0 msg_reserved=0 msg_queued=0 byte_capacity=0 byte_available=0 byte_held=0 payload_bytes=0 payload_storage=0 coverage={_ALL_FAMILIES} faults=0 first_fault=none
native-resource-proof case={_CREDIT} phase=retained tasks_live=0 join_debt=0 roots=1 owned_fds=1 registrations=1 leases=0 msg_capacity=64 msg_available=63 msg_reserved=0 msg_queued=1 byte_capacity=1048576 byte_available=1048568 byte_held=8 payload_bytes=8 payload_storage=8 coverage={_ALL_FAMILIES} faults=0 first_fault=none
native-resource-proof case={_CREDIT} phase=released tasks_live=0 join_debt=0 roots=0 owned_fds=0 registrations=0 leases=0 msg_capacity=64 msg_available=64 msg_reserved=0 msg_queued=0 byte_capacity=1048576 byte_available=1048576 byte_held=0 payload_bytes=0 payload_storage=0 coverage={_ALL_FAMILIES} faults=0 first_fault=none
ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 550 filtered out; finished in 0.00s
"""

SUPERVISION = CASES_BY_TEST[
    "app::driver::tests::role_driver_supervision_runs_in_a_fresh_sandbox"
]
ADMISSION = CASES_BY_TEST[
    'runtime::native_endpoint::native_endpoint::tests::open_admission_failures_roll_back_and_allow_retry'
]
SUPERVISION_CHILD = "app::driver::tests::role_driver_supervision_child"
ADMISSION_CHILD = 'runtime::native_endpoint::native_endpoint::tests::open_admission_rollback_and_retry_child'
# A real sibling child, used only as a wrong-identity mutation.
SIGNAL_CHILD = "app::driver::tests::role_driver_signal_child"

# Literal `--exact --nocapture` stdout from the frozen 20260922 collection.
# The outer test inherits the guarded child's libtest summary.
SUPERVISION_STDOUT = """
running 1 test
test app::driver::tests::role_driver_supervision_runs_in_a_fresh_sandbox ... 
running 1 test
test app::driver::tests::role_driver_supervision_child ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 473 filtered out; finished in 0.02s

ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 473 filtered out; finished in 0.11s
"""

ADMISSION_STDOUT = '\nrunning 1 test\ntest runtime::native_endpoint::native_endpoint::tests::open_admission_failures_roll_back_and_allow_retry ... \nrunning 1 test\ntest runtime::native_endpoint::native_endpoint::tests::open_admission_rollback_and_retry_child ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 473 filtered out; finished in 0.00s\n\nok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 473 filtered out; finished in 0.11s\n'


def proof_line(case_short, phase, counts=None, *, coverage="owner-channels", faults=0, fault="none"):
    """Build one wire record, so a mutation can be expressed as a difference."""
    values = dict.fromkeys(COUNT_KEYS, 0)
    values.update(counts or {})
    body = " ".join(f"{key}={values[key]}" for key in COUNT_KEYS)
    return (
        f"native-resource-proof case={case_short} phase={phase} {body} "
        f"coverage={coverage} faults={faults} first_fault={fault}"
    )


def stdout_for(case, lines):
    body = "\n".join(lines)
    return (
        f"\nrunning 1 test\ntest {case.test} ... {body}\nok\n\n"
        "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
        "550 filtered out; finished in 0.00s\n"
    )


class ProofLineTests(unittest.TestCase):
    def test_a_fault_reason_with_spaces_survives_parsing_whole(self):
        observations = ProofValidator().read_case_run(LEASED, LEASED_STDOUT)
        abandoned = observations[1]
        self.assertEqual(abandoned["phase"], "abandoned")
        self.assertEqual(
            abandoned["first_fault"], "a root lease outlived every tracked task"
        )
        self.assertEqual(abandoned["faults"], 1)
        self.assertEqual(abandoned["counts"]["leases"], 1)

    def test_libtest_prefix_on_the_first_line_is_not_part_of_the_record(self):
        observations = ProofValidator().read_case_run(LEASED, LEASED_STDOUT)
        self.assertEqual(observations[0]["phase"], "baseline")
        self.assertEqual(observations[0]["counts"]["roots"], 0)

    def test_a_repeated_count_is_refused_rather_than_resolved(self):
        line = proof_line(LEASED.short, "baseline") + ""
        line = line.replace("roots=0", "roots=0 roots=1", 1)
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_a_non_integer_count_is_refused(self):
        line = proof_line(LEASED.short, "baseline").replace("roots=0", "roots=-1")
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_a_missing_count_is_refused(self):
        line = proof_line(LEASED.short, "baseline").replace("leases=0 ", "")
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_an_extra_field_is_refused(self):
        line = proof_line(LEASED.short, "baseline").replace(
            "coverage=", "note=ok coverage=", 1
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_an_unknown_owner_family_is_refused(self):
        line = proof_line(LEASED.short, "baseline", coverage="owner-channels,invented")
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_a_proof_claiming_a_complete_census_is_refused(self):
        line = proof_line(LEASED.short, "baseline", coverage="complete")
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_a_missing_first_fault_field_is_refused(self):
        line = proof_line(LEASED.short, "baseline")
        line = line[: line.index(" first_fault=")]
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_an_unknown_phase_is_refused(self):
        line = proof_line(LEASED.short, "settled")
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)

    def test_a_record_naming_another_case_is_refused(self):
        line = proof_line("some_other_case", "baseline")
        with self.assertRaises(ProofRejected):
            ProofValidator().read_observation(LEASED, line)


class LibtestSummaryTests(unittest.TestCase):
    def test_a_filter_that_matched_nothing_is_refused(self):
        stdout = (
            "\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; "
            "0 ignored; 0 measured; 551 filtered out; finished in 0.00s\n"
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(LEASED, stdout)

    def test_an_ignored_test_is_refused(self):
        stdout = (
            f"\nrunning 1 test\ntest {LEASED.test} ... ignored\n\n"
            "test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; "
            "550 filtered out; finished in 0.00s\n"
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(LEASED, stdout)

    def test_a_widened_run_is_refused(self):
        stdout = (
            f"\nrunning 2 tests\ntest {LEASED.test} ... ok\n\n"
            "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; "
            "549 filtered out; finished in 0.00s\n"
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(LEASED, stdout)

    def test_stdout_that_never_names_the_case_is_refused(self):
        stdout = (
            "\nrunning 1 test\ntest some::other::case ... ok\n\n"
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
            "550 filtered out; finished in 0.00s\n"
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(LEASED, stdout)

    def test_a_failing_run_is_refused(self):
        stdout = (
            f"\nrunning 1 test\ntest {LEASED.test} ... FAILED\n\n"
            "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; "
            "550 filtered out; finished in 0.00s\n"
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(LEASED, stdout)

    def test_real_sandbox_wrapper_stdout_is_accepted(self):
        validator = ProofValidator()
        self.assertEqual(validator.read_case_run(SUPERVISION, SUPERVISION_STDOUT), [])
        self.assertEqual(validator.read_case_run(ADMISSION, ADMISSION_STDOUT), [])
        self.assertEqual(
            validator.read_case_verdict(SUPERVISION, []), {"test": "PASS"}
        )

    def test_an_undeclared_child_run_is_still_a_widened_run(self):
        stdout = (
            f"\nrunning 1 test\ntest {LEASED.test} ... \n"
            "running 1 test\n"
            f"test {SUPERVISION_CHILD} ... ok\n\n"
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
            "473 filtered out; finished in 0.00s\n\n"
            "ok\n\n"
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
            "473 filtered out; finished in 0.11s\n"
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(LEASED, stdout)

    def test_a_sandbox_wrapper_with_the_wrong_child_is_refused(self):
        stdout = SUPERVISION_STDOUT.replace(SUPERVISION_CHILD, SIGNAL_CHILD)
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(SUPERVISION, stdout)

    def test_a_sandbox_wrapper_without_its_child_run_is_refused(self):
        stdout = (
            f"\nrunning 1 test\ntest {SUPERVISION.test} ... ok\n\n"
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
            "473 filtered out; finished in 0.11s\n"
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(SUPERVISION, stdout)

    def test_a_sandbox_wrapper_with_a_duplicate_child_run_is_refused(self):
        child_run = (
            f"running 1 test\ntest {SUPERVISION_CHILD} ... ok\n\n"
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
            "473 filtered out; finished in 0.02s\n"
        )
        stdout = SUPERVISION_STDOUT.replace(child_run, child_run + "\n" + child_run, 1)
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(SUPERVISION, stdout)

    def test_a_sandbox_wrapper_whose_child_was_ignored_is_refused(self):
        stdout = SUPERVISION_STDOUT.replace(
            f"test {SUPERVISION_CHILD} ... ok",
            f"test {SUPERVISION_CHILD} ... ignored",
        ).replace(
            "1 passed; 0 failed; 0 ignored",
            "0 passed; 0 failed; 1 ignored",
            1,
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(SUPERVISION, stdout)

    def test_a_sandbox_wrapper_whose_child_failed_is_refused(self):
        stdout = SUPERVISION_STDOUT.replace(
            f"test {SUPERVISION_CHILD} ... ok",
            f"test {SUPERVISION_CHILD} ... FAILED",
        ).replace(
            "test result: ok. 1 passed; 0 failed; 0 ignored",
            "test result: FAILED. 0 passed; 1 failed; 0 ignored",
            1,
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(SUPERVISION, stdout)

    def test_a_sandbox_wrapper_with_an_extra_outer_test_is_refused(self):
        stdout = SUPERVISION_STDOUT.replace(
            "running 1 test\n"
            f"test {SUPERVISION.test} ... \n",
            "running 2 tests\n"
            f"test {SUPERVISION.test} ... \n"
            f"test {SIGNAL_CHILD} ... ok\n",
            1,
        )
        with self.assertRaises(ProofRejected):
            ProofValidator().read_libtest_summary(SUPERVISION, stdout)


class CaseVerdictTests(unittest.TestCase):
    def test_a_retained_resource_fails_acceptance_while_its_test_passes(self):
        validator = ProofValidator()
        observations = validator.read_case_run(LEASED, LEASED_STDOUT)
        verdict = validator.read_case_verdict(LEASED, observations)
        self.assertEqual(verdict["test"], "PASS")
        self.assertEqual(verdict["residual_acceptance"], "FAIL")
        self.assertEqual(verdict["released_acceptance"], "PASS")
        self.assertEqual(
            verdict["retained"],
            {"roots": 1, "owned_fds": 1, "registrations": 1, "leases": 1},
        )

    def test_release_compares_only_the_counts_the_case_claimed(self):
        # The released record still reports a 64-slot pool and a 1 MiB credit
        # pool that the baseline did not have. Capacity is not a leak.
        validator = ProofValidator()
        observations = validator.read_case_run(CREDIT_CASE, CREDIT_STDOUT)
        verdict = validator.read_case_verdict(CREDIT_CASE, observations)
        self.assertEqual(verdict["released_acceptance"], "PASS")
        self.assertEqual(observations[2]["counts"]["msg_capacity"], 64)

    def test_a_persistent_debt_case_has_no_release_to_claim(self):
        lines = [
            proof_line(ABANDONED.short, "baseline"),
            proof_line(ABANDONED.short, "abandoned", {"tasks_live": 1, "join_debt": 1}),
        ]
        validator = ProofValidator()
        observations = validator.read_case_run(ABANDONED, stdout_for(ABANDONED, lines))
        verdict = validator.read_case_verdict(ABANDONED, observations)
        self.assertIsNone(verdict["released_acceptance"])

    def test_a_forged_release_phase_is_refused(self):
        lines = [
            proof_line(ABANDONED.short, "baseline"),
            proof_line(ABANDONED.short, "abandoned", {"tasks_live": 1, "join_debt": 1}),
            proof_line(ABANDONED.short, "released"),
        ]
        with self.assertRaises(ProofRejected):
            ProofValidator().read_case_run(ABANDONED, stdout_for(ABANDONED, lines))

    def test_a_residual_record_that_retained_nothing_is_refused(self):
        lines = [
            proof_line(LEASED.short, "baseline"),
            proof_line(LEASED.short, "abandoned", faults=1, fault="a root lease outlived"),
            proof_line(LEASED.short, "released"),
        ]
        validator = ProofValidator()
        observations = validator.read_case_run(LEASED, stdout_for(LEASED, lines))
        with self.assertRaises(ProofRejected):
            validator.read_case_verdict(LEASED, observations)

    def test_a_release_that_did_not_return_everything_is_refused(self):
        held = {"roots": 1, "owned_fds": 1, "registrations": 1, "leases": 1}
        lines = [
            proof_line(LEASED.short, "baseline"),
            proof_line(LEASED.short, "abandoned", held, faults=1, fault="a root lease outlived"),
            proof_line(LEASED.short, "released", {"leases": 1}),
        ]
        validator = ProofValidator()
        observations = validator.read_case_run(LEASED, stdout_for(LEASED, lines))
        with self.assertRaises(ProofRejected):
            validator.read_case_verdict(LEASED, observations)

    def test_a_case_that_must_fault_is_refused_without_one(self):
        held = {"roots": 1, "owned_fds": 1, "registrations": 1, "leases": 1}
        lines = [
            proof_line(LEASED.short, "baseline"),
            proof_line(LEASED.short, "abandoned", held),
            proof_line(LEASED.short, "released"),
        ]
        validator = ProofValidator()
        observations = validator.read_case_run(LEASED, stdout_for(LEASED, lines))
        with self.assertRaises(ProofRejected):
            validator.read_case_verdict(LEASED, observations)

    def test_an_unexpected_fault_is_refused(self):
        lines = [
            proof_line(CREDIT_CASE.short, "baseline"),
            proof_line(
                CREDIT_CASE.short,
                "retained",
                {"msg_queued": 1, "byte_held": 8, "payload_bytes": 8, "payload_storage": 8},
                faults=1,
                fault="something went wrong",
            ),
            proof_line(CREDIT_CASE.short, "released"),
        ]
        validator = ProofValidator()
        observations = validator.read_case_run(CREDIT_CASE, stdout_for(CREDIT_CASE, lines))
        with self.assertRaises(ProofRejected):
            validator.read_case_verdict(CREDIT_CASE, observations)


class CaseListTests(unittest.TestCase):
    def test_every_case_is_listed_once_and_named_in_full(self):
        self.assertEqual(len({case.test for case in CASES}), len(CASES))
        for case in CASES:
            self.assertTrue(case.test.endswith(case.short), case.test)
            # A lib case is addressed by its module path; an integration case
            # is a bare function name in its own executable.
            if case.executable == "lib":
                self.assertIn("::", case.test)
            else:
                self.assertNotIn("::", case.test)

    def test_no_case_names_a_guarded_child(self):
        for case in CASES:
            self.assertFalse(case.test.rsplit("::", 1)[-1].endswith("_child"), case.test)

    def test_sandbox_wrappers_declare_their_exact_child_identity(self):
        self.assertEqual(SUPERVISION.child_test, SUPERVISION_CHILD)
        self.assertEqual(ADMISSION.child_test, ADMISSION_CHILD)
        declared = [case for case in CASES if case.child_test]
        self.assertEqual(
            [case.short for case in declared],
            [
                "role_driver_supervision_runs_in_a_fresh_sandbox",
                "open_admission_failures_roll_back_and_allow_retry",
            ],
        )
        for case in declared:
            self.assertTrue(case.child_test.rsplit("::", 1)[-1].endswith("_child"))
            self.assertNotIn(case.child_test, CASES_BY_TEST)

    def test_every_case_source_exists_in_the_repository(self):
        root = os.path.dirname(os.path.dirname(HERE))
        for relative in REQUIRED_SOURCES:
            self.assertTrue(os.path.isfile(os.path.join(root, relative)), relative)

    def test_every_budget_is_explicit_and_bounded(self):
        for case in CASES:
            self.assertIn(case.budget, (15, 30, 75), case.test)

    def test_the_runner_tier_is_the_only_one_above_the_sandbox_budget(self):
        """A widened budget has to be a case's own deadline, not a default.

        The two identify wrappers already run under `timeout ... 70s`; every
        other case is inside 30. Anything else on the long tier would be an
        allowance nobody stated.
        """
        long_cases = [case.short for case in CASES if case.budget > 30]
        self.assertEqual(
            long_cases,
            [
                "raw_identify_peers_release_owned_descriptors_and_leave_server_live",
                "retained_owned_descriptor_is_a_red_negative_control",
            ],
        )

    def test_the_seven_proof_cases_all_start_from_a_baseline(self):
        self.assertEqual(len(PROOF_CASES), 7)
        for case in PROOF_CASES:
            self.assertEqual(case.phases[0], "baseline")
            self.assertTrue(case.residual_keys)
            self.assertIsNotNone(case.residual_phase)


# -- collector, driven by a deterministic fake executable --------------------

FAKE_EXECUTABLE = r'''#!/usr/bin/env python3
"""Deterministic stand-in for a frozen libtest executable.

It replays the shape of a real `--exact --nocapture --test-threads=1` run for
exactly the cases this module knows about. It touches no runtime and proves
nothing about Soma; it exists so the collector can be tested without a build.
"""
import os
import sys

sys.path.insert(0, {here!r})
from resource_proofs import CASES_BY_TEST, COUNT_KEYS  # noqa: E402

BROKEN = os.environ.get("FAKE_BROKEN_CASE")


def record(case, phase, counts, faults, fault):
    values = dict.fromkeys(COUNT_KEYS, 0)
    values.update(counts)
    body = " ".join(f"{{key}}={{values[key]}}" for key in COUNT_KEYS)
    return (
        f"native-resource-proof case={{case.short}} phase={{phase}} {{body}} "
        f"coverage=owner-channels faults={{faults}} first_fault={{fault}}"
    )


def main(argv):
    name = argv[0]
    case = CASES_BY_TEST.get(name)
    if case is None:
        print("\nrunning 0 tests\n")
        print("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; "
              "1 filtered out; finished in 0.00s")
        return 0

    lines = []
    for phase in case.phases:
        if phase == "baseline" or phase == "released":
            counts, faults, fault = {{}}, 0, "none"
        else:
            counts = {{key: 1 for key in case.residual_keys}}
            faults = 1 if case.residual_fault else 0
            fault = "a root lease outlived every tracked task" if case.residual_fault else "none"
        if BROKEN == case.short and phase in ("retained", "abandoned"):
            counts = {{}}  # a residual record that retained nothing
        lines.append(record(case, phase, counts, faults, fault))

    print("\nrunning 1 test")
    if case.child_test:
        print(f"test {{case.test}} ... ")
        print("running 1 test")
        print(f"test {{case.child_test}} ... ok")
        print()
        print("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
              "473 filtered out; finished in 0.00s")
        print()
        print("ok\n")
        print("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
              "473 filtered out; finished in 0.00s")
        return 0
    print(f"test {{case.test}} ... " + "\n".join(lines))
    print("ok\n")
    print("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; "
          "550 filtered out; finished in 0.00s")
    return 0


if __name__ == "__main__":
    sys.exit(main([argument for argument in sys.argv[1:] if not argument.startswith("--")]))
'''


class CollectorTests(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="resource-proofs-test-")
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)

        self.executable = os.path.join(self.root, "fake-libtest")
        with open(self.executable, "w", encoding="utf-8") as handle:
            handle.write(FAKE_EXECUTABLE.format(here=HERE))
        os.chmod(self.executable, 0o755)

        self.build_manifest = write_fake_build(self.root, self.executable)
        self.source_root = SOURCE_ROOT
        self.output_root = os.path.join(self.root, "out")

    def collect(self, *extra, environment=None):
        env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
        env.update(environment or {})
        return subprocess.run(
            [
                sys.executable,
                COLLECTOR,
                "--build-manifest",
                self.build_manifest,
                "--source-root",
                self.source_root,
                "--output-root",
                self.output_root,
                *extra,
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=180,
            env=env,
            check=False,
        )

    def read_manifest(self):
        with open(os.path.join(self.output_root, "manifest.json"), encoding="utf-8") as handle:
            return json.load(handle)

    def test_a_fixture_run_is_accepted_only_as_a_fixture(self):
        completed = self.collect("--fixture")
        self.assertEqual(completed.returncode, 0, completed.stderr.decode())
        document = self.read_manifest()

        self.assertEqual(document["schema"], MANIFEST_SCHEMA)
        self.assertTrue(document["fixture"])
        self.assertEqual(len(document["receipts"]), len(CASES))

        # The same document a fixture consumer accepts is refused on the
        # production path, so a fake executable can never become evidence.
        validator = ProofValidator()
        validator.read_manifest(document, self.output_root, allow_fixture=True)
        with self.assertRaises(ProofRejected):
            ProofValidator().read_manifest(document, self.output_root)

    def test_the_collector_refuses_a_run_that_does_not_say_what_it_is(self):
        # Neither flag means nobody stated whether these executables are real,
        # and nothing downstream could tell. The run never starts.
        completed = self.collect()
        self.assertEqual(completed.returncode, 2, completed.stdout.decode())
        self.assertFalse(os.path.exists(os.path.join(self.output_root, "manifest.json")))

    def test_every_receipt_records_argv_budget_and_stream_checksums(self):
        self.collect("--fixture")
        document = self.read_manifest()
        built = document["build"]["executables"]
        for receipt in document["receipts"]:
            case = CASES_BY_TEST[receipt["test"]]
            self.assertEqual(
                receipt["argv"], libtest_argv(built[case.executable]["path"], case)
            )
            self.assertEqual(receipt["timeout_seconds"], case.budget)
            self.assertFalse(receipt["timed_out"])
            self.assertEqual(receipt["exit_status"], 0)
            with open(os.path.join(self.output_root, receipt["stdout_path"]), "rb") as handle:
                self.assertEqual(sha256_bytes(handle.read()), receipt["stdout_sha256"])

    def test_the_build_block_checksums_every_case_source(self):
        self.collect("--fixture")
        build = self.read_manifest()["build"]
        sources = build["sources"]
        self.assertEqual([path for path in REQUIRED_SOURCES if path not in sources], [])
        for digest in sources.values():
            self.assertEqual(len(digest), 64)
        # The digest stands for the whole input set, so an input that changed
        # after the manifest was written cannot hide behind an unchanged list.
        self.assertEqual(build["sources_sha256"], build_manifest.sources_digest(sources))

    def test_a_broken_residual_record_is_reported_not_smoothed_over(self):
        completed = self.collect("--fixture", environment={"FAKE_BROKEN_CASE": LEASED.short})
        self.assertEqual(completed.returncode, 1)
        self.assertIn(LEASED.short.encode(), completed.stderr)

    def test_a_missing_executable_is_refused_before_anything_runs(self):
        with open(self.build_manifest, encoding="utf-8") as handle:
            document = json.load(handle)
        document["executables"]["lib"]["path"] = os.path.join(self.root, "absent")
        with open(self.build_manifest, "w", encoding="utf-8") as handle:
            json.dump(document, handle)

        completed = self.collect("--fixture")

        self.assertEqual(completed.returncode, 2)
        self.assertFalse(os.path.exists(os.path.join(self.output_root, "manifest.json")))

    def test_a_build_manifest_written_before_an_edit_is_refused(self):
        with open(self.build_manifest, encoding="utf-8") as handle:
            document = json.load(handle)
        stale = dict(document["sources"])
        stale[REQUIRED_SOURCES[0]] = "d" * 64
        document["sources"] = stale
        document["sources_sha256"] = build_manifest.sources_digest(stale)
        with open(self.build_manifest, "w", encoding="utf-8") as handle:
            json.dump(document, handle)

        completed = self.collect("--fixture")

        self.assertEqual(completed.returncode, 2)
        self.assertIn(b"sources-match-the-tree", completed.stderr)


class ManifestProvenanceTests(unittest.TestCase):
    """Mutations of an accepted fixture manifest, one rejection each."""

    @classmethod
    def setUpClass(cls):
        cls.root = tempfile.mkdtemp(prefix="resource-proofs-manifest-")
        executable = os.path.join(cls.root, "fake-libtest")
        with open(executable, "w", encoding="utf-8") as handle:
            handle.write(FAKE_EXECUTABLE.format(here=HERE))
        os.chmod(executable, 0o755)
        manifest = write_fake_build(cls.root, executable)
        cls.output_root = os.path.join(cls.root, "out")
        subprocess.run(
            [
                sys.executable,
                COLLECTOR,
                "--build-manifest",
                manifest,
                "--source-root",
                SOURCE_ROOT,
                "--output-root",
                cls.output_root,
                "--fixture",
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=300,
            check=True,
        )
        with open(os.path.join(cls.output_root, "manifest.json"), encoding="utf-8") as handle:
            cls.accepted = json.load(handle)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.root, ignore_errors=True)

    def mutated(self, change):
        document = json.loads(json.dumps(self.accepted))
        change(document)
        return document

    def assert_rejected(self, change):
        with self.assertRaises(ProofRejected):
            ProofValidator().read_manifest(
                self.mutated(change), self.output_root, allow_fixture=True
            )

    def test_the_unmutated_manifest_is_accepted(self):
        verdicts = ProofValidator().read_manifest(
            self.accepted, self.output_root, allow_fixture=True
        )
        self.assertEqual(len(verdicts), len(CASES))

    def test_a_commit_label_without_source_checksums_is_refused(self):
        def change(document):
            document["build"].pop("sources")
            document["build"]["commit"] = "a" * 40

        self.assert_rejected(change)

    def test_one_missing_case_source_is_refused(self):
        def change(document):
            document["build"]["sources"].pop(REQUIRED_SOURCES[0])

        self.assert_rejected(change)

    def test_a_malformed_source_checksum_is_refused(self):
        def change(document):
            document["build"]["sources"][REQUIRED_SOURCES[0]] = "HEAD"

        self.assert_rejected(change)

    def test_a_missing_toolchain_is_refused(self):
        self.assert_rejected(lambda document: document["build"].pop("toolchain"))

    def test_an_executable_checksum_that_no_receipt_matches_is_refused(self):
        def change(document):
            document["build"]["executables"]["lib"]["sha256"] = "b" * 64

        self.assert_rejected(change)

    def test_an_edited_stdout_checksum_is_refused(self):
        def change(document):
            document["receipts"][0]["stdout_sha256"] = "c" * 64

        self.assert_rejected(change)

    def test_a_receipt_pointing_at_a_missing_stream_is_refused(self):
        def change(document):
            document["receipts"][0]["stdout_path"] = "streams/absent.stdout"

        self.assert_rejected(change)

    def test_an_unknown_case_is_refused(self):
        def change(document):
            document["receipts"][0]["test"] = "runtime::census::resource_census::tests::owner::invented"

        self.assert_rejected(change)

    def test_a_dropped_case_is_refused(self):
        self.assert_rejected(lambda document: document["receipts"].pop())

    def test_a_duplicated_receipt_is_refused(self):
        def change(document):
            document["receipts"].append(json.loads(json.dumps(document["receipts"][0])))

        self.assert_rejected(change)

    def test_a_timed_out_case_is_refused(self):
        def change(document):
            document["receipts"][0]["timed_out"] = True

        self.assert_rejected(change)

    def test_a_nonzero_exit_is_refused(self):
        def change(document):
            document["receipts"][0]["exit_status"] = 101

        self.assert_rejected(change)

    def test_a_widened_budget_is_refused(self):
        def change(document):
            document["receipts"][0]["timeout_seconds"] = 600

        self.assert_rejected(change)

    def test_an_altered_argv_is_refused(self):
        def change(document):
            document["receipts"][0]["argv"] = document["receipts"][0]["argv"][:2]

        self.assert_rejected(change)

    def test_a_verdict_that_disagrees_with_the_stream_is_refused(self):
        def change(document):
            for receipt in document["receipts"]:
                if receipt["verdict"].get("residual_acceptance"):
                    receipt["verdict"]["residual_acceptance"] = "PASS"
                    return
            raise AssertionError("no proof receipt found")

        self.assert_rejected(change)

    def test_an_unknown_schema_is_refused(self):
        self.assert_rejected(lambda document: document.__setitem__("schema", "v2"))

    def test_a_manifest_without_a_fixture_flag_is_refused(self):
        self.assert_rejected(lambda document: document.pop("fixture"))


# -- producer, driven by a deterministic fake build --------------------------

PRODUCER = os.path.join(HERE, "freeze-resource-build.py")

# Stands in for Cargo. It writes an output where a build would, and can be
# told to fail, stall, or edit the tree it is building from.
FAKE_CARGO = r'''#!/usr/bin/env python3
import os, pathlib, sys, time

mode = os.environ.get("FAKE_CARGO_MODE", "build")
root = pathlib.Path.cwd()
if mode == "fail":
    print("error: could not compile", file=sys.stderr)
    sys.exit(101)
if mode == "stall":
    time.sleep(30)
if mode == "edit":
    (root / "src/lib.rs").write_text("// edited while the build ran\n", encoding="utf-8")
if mode != "empty":
    output = root / "target/debug/tmux"
    output.parent.mkdir(parents=True, exist_ok=True)
    flags = os.environ.get("CARGO_ENCODED_RUSTFLAGS", os.environ.get("RUSTFLAGS", ""))
    output.write_text("fake probe binary " + flags + "\n",
                      encoding="utf-8")
print("Finished dev profile")
'''


class ProducerTests(unittest.TestCase):
    """A build manifest can only be written by something that watched a build."""

    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="resource-build-test-")
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)

        self.tree = os.path.join(self.root, "tree")
        os.makedirs(os.path.join(self.tree, "src"))
        with open(os.path.join(self.tree, "src/lib.rs"), "w", encoding="utf-8") as handle:
            handle.write("// fake crate\n")
        with open(os.path.join(self.tree, "Cargo.toml"), "w", encoding="utf-8") as handle:
            handle.write("[package]\nname = \"fake\"\n")

        self.cargo = os.path.join(self.root, "fake-cargo")
        with open(self.cargo, "w", encoding="utf-8") as handle:
            handle.write(FAKE_CARGO)
        os.chmod(self.cargo, 0o755)
        self.output_root = os.path.join(self.root, "out")

    def freeze(self, *extra, mode="build", timeout="30", probe=True, environment=None):
        return subprocess.run(
            [
                sys.executable,
                PRODUCER,
                "--source-root", self.tree,
                "--output-root", self.output_root,
                "--source-identity", "fake-candidate",
                "--toolchain", "nightly-2026-03-03",
                "--profile", "debug",
                *(["--cfg", "soma_internal_resource_probe"] if probe else []),
                "--artifact", "probe=target/debug/tmux",
                "--timeout", timeout,
                *extra,
                "--",
                sys.executable,
                self.cargo,
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=120,
            env={
                **os.environ,
                "PYTHONDONTWRITEBYTECODE": "1",
                "FAKE_CARGO_MODE": mode,
                **(environment or {}),
            },
            check=False,
        )

    def manifest(self):
        with open(os.path.join(self.output_root, "build-manifest.json"), encoding="utf-8") as h:
            return json.load(h)

    def test_a_watched_build_is_frozen_with_the_invocation_that_produced_it(self):
        completed = self.freeze()
        self.assertEqual(completed.returncode, 0, completed.stderr.decode())

        document = self.manifest()
        self.assertEqual(document["source"], "fake-candidate")
        self.assertEqual(document["toolchain"], "nightly-2026-03-03")
        self.assertEqual(document["cfg"], ["soma_internal_resource_probe"])
        self.assertEqual(document["rustflags"], "--cfg soma_internal_resource_probe")
        self.assertEqual(document["argv"][-1], self.cargo)
        self.assertIn("src/lib.rs", document["sources"])

        # The frozen copy, not the build path, is what the manifest speaks for.
        probe = document["executables"]["probe"]
        self.assertTrue(probe["path"].startswith(self.output_root))
        self.assertEqual(build_manifest.sha256_file(probe["path"]), probe["sha256"])
        self.assertFalse(os.access(probe["path"], os.W_OK))
        self.assertTrue(os.access(probe["path"], os.X_OK))
        # And it is a manifest the consumers already know how to read.
        build_manifest.read_manifest(
            ProofValidator(), document, source_root=self.tree
        )

    def test_unrequested_inherited_rustflags_do_not_enter_the_build(self):
        completed = self.freeze(
            probe=False, environment={"RUSTFLAGS": "--cfg inherited_probe"}
        )
        self.assertEqual(completed.returncode, 0, completed.stderr.decode())
        document = self.manifest()
        self.assertEqual(document["rustflags"], "")
        with open(document["executables"]["probe"]["path"], encoding="utf-8") as handle:
            self.assertEqual(handle.read(), "fake probe binary \n")

    def test_encoded_flags_cannot_override_the_recorded_flags(self):
        completed = self.freeze(
            environment={"CARGO_ENCODED_RUSTFLAGS": "--cfg\x1finherited_probe"}
        )
        self.assertEqual(completed.returncode, 0, completed.stderr.decode())
        document = self.manifest()
        with open(document["executables"]["probe"]["path"], encoding="utf-8") as handle:
            self.assertEqual(handle.read(), f"fake probe binary {document['rustflags']}\n")

    def test_a_tree_edited_while_the_build_ran_is_refused(self):
        completed = self.freeze(mode="edit")

        self.assertEqual(completed.returncode, 2)
        self.assertIn(b"changed during the build", completed.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.output_root, "build-manifest.json")))

    def test_a_failed_or_stalled_build_leaves_its_logs_and_no_manifest(self):
        for case, mode, timeout in (("failed", "fail", "30"), ("stalled", "stall", "1")):
            with self.subTest(case=case):
                shutil.rmtree(self.output_root, ignore_errors=True)
                completed = self.freeze(mode=mode, timeout=timeout)
                self.assertEqual(completed.returncode, 2, completed.stdout.decode())
                self.assertTrue(
                    os.path.isfile(os.path.join(self.output_root, "logs/build.stderr"))
                )
                self.assertFalse(
                    os.path.exists(os.path.join(self.output_root, "build-manifest.json"))
                )

    def test_a_build_that_produced_nothing_cannot_be_receipted(self):
        completed = self.freeze(mode="empty")

        self.assertEqual(completed.returncode, 2)
        self.assertIn(b"did not produce probe", completed.stderr)


if __name__ == "__main__":
    unittest.main(verbosity=2)

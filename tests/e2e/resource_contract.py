"""Strict acceptance contract for the native resource records the probe emits.

One place decides what a record is and what each phase has to prove, so that
every consumer of `kind=resource` / `kind=shutdown` lines reads them the same
way. Three rules run through all of it:

* A record states every count it has. Nothing is defaulted, inferred from a
  sibling field or filled in with a comfortable zero.
* Coverage is part of the verdict. A full census must say `complete`; the
  post-owner record must report exactly the families `after_owners` can
  still reach, so it can never be mistaken for a full census.
* Failures are reported with the assertion label that found them. Consumers
  add their own evidence by overriding the two hooks, never by re-deciding a
  rule.
"""

import re

# The 6 canonical counts. Each is native ownership: it must fall back on its
# own once the owner releases the resource, and none may be defaulted when a
# family is unwired.
#
# * `tasks_live`: task futures that still exist on the role thread.
# * `streams`: entries in the role's resource table.
# * `owned_fds`, `registrations`: descriptor and reactor-registration witnesses.
# * `payload_bytes`, `payload_storage`: bytes still held somewhere, and the
#   storage behind them.
COUNT_KEYS = (
    "tasks_live",
    "streams",
    "owned_fds",
    "registrations",
    "payload_bytes",
    "payload_storage",
)
DIAGNOSTIC_KEYS = ("coverage", "faults", "first_fault")

# What the post-teardown record can still measure once every owner is gone:
# the live task count and the lifetimes a witness carries inside the value
# itself. `streams` is absent: with the resource table gone nothing reports it.
AFTER_ZERO_KEYS = (
    "tasks_live",
    "owned_fds",
    "registrations",
    "payload_bytes",
    "payload_storage",
)

# `crates/soma-app/src/resource_census.rs::OWNER_FAMILIES` (the required census
# table), in the order the coverage string lists missing families.
OWNER_FAMILIES = (
    "streams",
    "tasks",
    "control",
    "job",
    "file",
    "peer",
    "tty",
    "scm-rights",
)
COMPLETE_COVERAGE = "complete"
# `after_owners` runs once the driver and the role process are gone, so the
# task count is the only family with anything left to report.
AFTER_REPORTING_FAMILIES = ("tasks",)
AFTER_COVERAGE = ",".join(
    family for family in OWNER_FAMILIES if family not in AFTER_REPORTING_FAMILIES
)

SHUTDOWN_PHASES = ("before", "after")
RECORD_SCHEMA = "5"
# Every census record carries exactly one identity field naming the
# observation, and nothing else outside the counts and diagnostics.
RECORD_IDENTITY_KEYS = {"resource": "label", "shutdown": "phase"}

_COUNT_PATTERN = re.compile(r"[0-9]+")


class CheckFailure(RuntimeError):
    pass


def _is_count(value):
    """A wire count is a decimal non-negative integer and nothing else.

    The type test comes first so that a synthetic `True`, `-1` or `1.5` from a
    consumer that builds records itself is rejected instead of coerced.
    """
    return isinstance(value, str) and _COUNT_PATTERN.fullmatch(value) is not None


class ResourceContract:
    """The record and phase rules, on top of a minimal assertion vocabulary.

    Consumers subclass this and override `on_assertion` / `on_failure` to add
    their own evidence. The rules themselves never vary between consumers.
    """

    def __init__(self):
        self.assertions = []
        self.first_failure = None

    # -- evidence hooks -----------------------------------------------------

    def on_assertion(self, label):
        """Called once a labelled assertion has held."""

    def on_failure(self, message):
        """Called with the first and every later failure message."""

    def fail(self, message):
        if self.first_failure is None:
            self.first_failure = message
        self.on_failure(message)
        raise CheckFailure(message)

    def assert_true(self, label, condition, details=None):
        if not condition:
            self.fail(f"{label}: {details or 'condition is false'}")
        self.assertions.append(label)
        self.on_assertion(label)

    def assert_equal(self, label, actual, expected):
        self.assert_true(label, actual == expected, f"expected {expected!r}, got {actual!r}")

    # -- wire parsing -------------------------------------------------------

    def parse_fields(self, line):
        """Split one probe line into fields.

        A leading record marker (`%soma-resource-probe-v1`,
        `SOMA_RESOURCE_REPORT`) carries no `=` and is not a field. A repeated
        key is refused outright: silently keeping either occurrence would let a
        record claim two different values for the same count.
        """
        if isinstance(line, (bytes, bytearray)):
            try:
                line = bytes(line).decode("ascii")
            except UnicodeDecodeError as error:
                self.fail(f"probe line is not ASCII: {error}")
        fields = {}
        for field in line.strip().split(" "):
            if "=" not in field:
                continue
            key, value = field.split("=", 1)
            if not key:
                self.fail(f"probe line has an empty field name: {line!r}")
            if key in fields:
                self.fail(f"probe line repeats {key!r}: {line!r}")
            fields[key] = value
        return fields

    # -- record shape -------------------------------------------------------

    def _assert_record_shape(self, label, record, kind, identity):
        identity_key = RECORD_IDENTITY_KEYS[kind]
        self.assert_equal(f"{label}-kind", record.get("kind"), kind)
        self.assert_equal(f"{label}-schema", record.get("schema"), RECORD_SCHEMA)
        self.assert_equal(f"{label}-{identity_key}", record.get(identity_key), identity)
        allowed = {"kind", "schema", identity_key, *COUNT_KEYS, *DIAGNOSTIC_KEYS}
        self.assert_equal(
            f"{label}-states-nothing-else", sorted(set(record) - allowed), []
        )

    def _read_counts(self, label, record):
        missing = [key for key in COUNT_KEYS if key not in record]
        self.assert_equal(f"{label}-states-every-count", missing, [])
        invalid = {key: record[key] for key in COUNT_KEYS if not _is_count(record[key])}
        self.assert_equal(f"{label}-counts-are-non-negative-integers", invalid, {})
        return {key: int(record[key]) for key in COUNT_KEYS}

    def _read_coverage(self, label, record, expected):
        """Check the coverage string is well formed, then that it is the one
        this observation point is allowed to report."""
        coverage = record.get("coverage")
        self.assert_true(
            f"{label}-states-coverage",
            isinstance(coverage, str) and coverage != "",
            repr(coverage),
        )
        if coverage != COMPLETE_COVERAGE:
            missing = coverage.split(",")
            named = [family for family in OWNER_FAMILIES if family in set(missing)]
            self.assert_equal(f"{label}-coverage-names-known-families", missing, named)
        self.assert_equal(f"{label}-coverage", coverage, expected)

    def _read_diagnostics(self, label, record, coverage):
        self._read_coverage(label, record, coverage)
        self.assert_equal(f"{label}-faults", record.get("faults"), "0")
        self.assert_equal(f"{label}-first-fault", record.get("first_fault"), "none")

    # -- observation points -------------------------------------------------

    def read_complete_census(self, label, record):
        """A census taken while every owner family can still report.

        An unwired family reports itself as missing instead of adding a clean
        zero, so anything but complete coverage fails the gate.
        """
        self._read_diagnostics(label, record, COMPLETE_COVERAGE)
        return self._read_counts(label, record)

    def read_resource_record(self, label, record):
        """One `kind=resource` snapshot, bound to the label that asked for it."""
        self._assert_record_shape(label, record, "resource", label)
        return self.read_complete_census(label, record)

    def read_post_owner_record(self, label, record):
        """The `after` record, written once the driver and the role process are
        gone.

        No owner is left to interrogate, so its coverage is pinned to what
        `after_owners` reaches: an `after` record claiming a full census, or
        quietly losing another family, is rejected rather than read as good
        news. What it can still prove is the part no owner could have hidden:
        every task future dropped and every witnessed lifetime released.
        """
        self._read_diagnostics(label, record, AFTER_COVERAGE)
        counts = self._read_counts(label, record)
        for key in AFTER_ZERO_KEYS:
            self.assert_equal(f"{label}-{key}", counts[key], 0)
        return counts

    def read_shutdown_sequence(self, label, records):
        """The whole teardown boundary: exactly `before`, then `after`.

        `before` is taken when the driver begins its shutdown and still owns
        every stream and task, so it must be a complete census. The streams
        and tasks are released when the driver and the role root drop, which
        only `after` can prove.
        """
        self.assert_equal(
            f"{label}-phase-sequence",
            [record.get("phase") for record in records],
            list(SHUTDOWN_PHASES),
        )
        for record, phase in zip(records, SHUTDOWN_PHASES):
            self._assert_record_shape(f"{label}-{phase}", record, "shutdown", phase)
        return {
            "before": self.read_complete_census(f"{label}-before", records[0]),
            "after": self.read_post_owner_record(f"{label}-after", records[1]),
        }

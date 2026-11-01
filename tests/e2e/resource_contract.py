"""Strict acceptance contract for the native resource records the probe emits.

One place decides what a record is and what each phase has to prove, so that
every consumer of `kind=resource` / `kind=shutdown` lines reads them the same
way. Three rules run through all of it:

* A record states every count it has. Nothing is defaulted, inferred from a
  sibling field or filled in with a comfortable zero.
* Coverage is part of the verdict. A full census must say `complete`; the
  post-owner record must report exactly the families `collect_after_owners`
  can still reach, so it can never be mistaken for a full census.
* Failures are reported with the assertion label that found them. Consumers
  add their own evidence by overriding the two hooks, never by re-deciding a
  rule.
"""

import re

# The 15 canonical counts, split by what each group means rather than by the
# order they happen to appear on the wire.
#
# Native ownership: each must fall to zero on its own once the owner releases
# the resource, and none may be defaulted when a family is unwired.
OWNERSHIP_KEYS = (
    "tasks_live",
    "join_debt",
    "roots",
    "owned_fds",
    "registrations",
    "leases",
    "msg_reserved",
    "msg_queued",
    "byte_held",
    "payload_bytes",
    "payload_storage",
)
# Bounded pools. Their capacity is fixed; what matters is that everything
# committed out of them comes back.
POOL_KEYS = ("msg_capacity", "msg_available", "byte_capacity", "byte_available")
COUNT_KEYS = OWNERSHIP_KEYS + POOL_KEYS
DIAGNOSTIC_KEYS = ("coverage", "faults", "first_fault")

# Lifetimes carried by a witness inside the value itself rather than read off
# an owner table. They stay observable after every owner is gone, which is the
# only thing the post-teardown record can still be asked about.
WITNESSED_KEYS = (
    "tasks_live",
    "join_debt",
    "roots",
    "leases",
    "owned_fds",
    "registrations",
    "payload_bytes",
    "payload_storage",
)
# What joining every task has to settle on its own. Roots, descriptors and
# registrations are deliberately absent: the role still owns its peer and
# listener until its process is freed, which the post-teardown record proves.
SETTLED_BY_JOIN_KEYS = (
    "tasks_live",
    "join_debt",
    "leases",
    "msg_reserved",
    "msg_queued",
    "byte_held",
    "payload_bytes",
)
# A settled role has nothing in flight: no reservation, no queued fact, no
# committed credit. Long-lived roots, tasks and leases stay, so they belong to
# the baseline comparison rather than to this predicate.
SETTLED_KEYS = ("msg_reserved", "msg_queued", "byte_held")

# `crates/soma-app/src/driver.rs::OWNER_FAMILIES` (the required census table), in the order
# the coverage string lists missing families.
OWNER_FAMILIES = (
    "resources",
    "public-flow",
    "endpoint",
    "control",
    "job",
    "file",
    "peer",
    "tty",
    "transit",
    "transport-locals",
    "owner-channels",
    "scm-rights",
)
COMPLETE_COVERAGE = "complete"
# `collect_after_owners` runs once the driver and the role process are gone,
# so the owner channels are the only family with anything left to report.
AFTER_REPORTING_FAMILIES = ("owner-channels",)
AFTER_COVERAGE = ",".join(
    family for family in OWNER_FAMILIES if family not in AFTER_REPORTING_FAMILIES
)
# The owner-channel pool the post-owner record still speaks for. Its byte side
# is not a separate claim there: the credits are proved returned by `joined`.
AFTER_CHANNEL_KEYS = ("msg_capacity", "msg_available", "msg_reserved", "msg_queued")

SHUTDOWN_PHASES = ("before", "joined", "after")
RECORD_SCHEMA = "4"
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
        counts = self._read_counts(label, record)
        self.assert_equal(
            f"{label}-message-slots-account-for-their-capacity",
            counts["msg_available"] + counts["msg_reserved"] + counts["msg_queued"],
            counts["msg_capacity"],
        )
        self.assert_equal(
            f"{label}-byte-credits-account-for-their-capacity",
            counts["byte_available"] + counts["byte_held"],
            counts["byte_capacity"],
        )
        return counts

    def read_resource_record(self, label, record):
        """One `kind=resource` snapshot, bound to the label that asked for it."""
        self._assert_record_shape(label, record, "resource", label)
        return self.read_complete_census(label, record)

    def read_post_owner_record(self, label, record):
        """The `after` record, written once the driver and the role process are
        gone.

        No owner is left to interrogate, so its coverage is pinned to what
        `collect_after_owners` reaches: an `after` record claiming a full
        census, or quietly losing another family, is rejected rather than read
        as good news. What it can still prove is the part no owner could have
        hidden -- every witnessed lifetime released, and the owner channels
        gone with their slots.
        """
        self._read_diagnostics(label, record, AFTER_COVERAGE)
        counts = self._read_counts(label, record)
        for key in WITNESSED_KEYS + AFTER_CHANNEL_KEYS:
            self.assert_equal(f"{label}-{key}", counts[key], 0)
        return counts

    def read_shutdown_sequence(self, label, records):
        """The whole teardown boundary: exactly `before`, `joined`, `after`.

        `before` and `joined` are taken while the driver still owns the
        resource table, so both must be complete censuses. Joining the tasks
        settles everything the tasks were holding; it does not end the role,
        whose peer and listener roots survive until the role process is freed,
        so their release is proved by `after` instead.
        """
        self.assert_equal(
            f"{label}-phase-sequence",
            [record.get("phase") for record in records],
            list(SHUTDOWN_PHASES),
        )
        for record, phase in zip(records, SHUTDOWN_PHASES):
            self._assert_record_shape(f"{label}-{phase}", record, "shutdown", phase)
        phases = {
            "before": self.read_complete_census(f"{label}-before", records[0]),
            "joined": self.read_complete_census(f"{label}-joined", records[1]),
            "after": self.read_post_owner_record(f"{label}-after", records[2]),
        }
        joined = phases["joined"]
        for key in SETTLED_BY_JOIN_KEYS:
            self.assert_equal(f"{label}-joined-{key}", joined[key], 0)
        # Every committed slot and credit came back to its pool.
        self.assert_equal(
            f"{label}-joined-message-slots-returned",
            joined["msg_available"],
            joined["msg_capacity"],
        )
        self.assert_equal(
            f"{label}-joined-byte-credits-returned",
            joined["byte_available"],
            joined["byte_capacity"],
        )
        return phases

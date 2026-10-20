import os
import pathlib
import re
import subprocess
import tempfile
import unittest

import partition_cases

ROOT = pathlib.Path(__file__).resolve().parents[2]
FIXED_REGRESS = (
    ROOT
    / "_ref/progress/tmux-rust-port/tmp/20260912T041457Z"
    / "tmux-source/regress"
)
TMP_ROOT = ROOT / "_ref/tmp"
UPSTREAM_REGRESS = ROOT / "_ref/progress/upstream-sync/tmux-source-95c1c3d7/regress"


class PartitionCasesTests(unittest.TestCase):
    def test_upstream_sources_reconstruct_with_the_same_complete_scenario_groups(self):
        with tempfile.TemporaryDirectory(dir=TMP_ROOT) as temporary:
            regress = pathlib.Path(temporary)
            for case_name in partition_cases.CASES:
                (regress / case_name).write_bytes((UPSTREAM_REGRESS / case_name).read_bytes())
            partition_cases.adapt(regress)
            for case_name, original_case in partition_cases.CASES.items():
                with self.subTest(case=case_name):
                    source = (UPSTREAM_REGRESS / case_name).read_bytes()
                    case = partition_cases.case_for_source(case_name, source)
                    common, groups, footer = partition_cases.split(source, case)
                    self.assertEqual(common + b"".join(body for _, body in groups) + footer, source)
                    self.assertEqual([name for name, _ in groups], [group.name for group in original_case.groups])
                    for name, body in groups:
                        generated = regress / f".{case_name[:-3]}-groups" / f"{name}.sh"
                        self.assertEqual(generated.read_bytes(), common + body + footer)
                    if case_name == "alerts.sh":
                        body = b"".join(body for _, body in groups)
                        self.assertEqual(common.count(b"assert_session_flag()"), 1)
                        self.assertEqual(len(re.findall(rb"^assert_session_flag ", body, re.MULTILINE)), 11)
                        self.assertEqual(len(re.findall(rb"^(?:assert_unchanged|assert_fmt_unchanged) ", body, re.MULTILINE)), 14)
                        self.assertEqual(common.count(b"sleep 0.5"), 4)
                        self.assertEqual(body.count(b"sleep 3"), 1)

    def test_upstream_marker_changes_and_unknown_line_counts_are_rejected(self):
        source = (UPSTREAM_REGRESS / "alerts.sh").read_bytes()
        case = partition_cases.case_for_source("alerts.sh", source)
        changed = source.replace(case.groups[1].marker, b"# changed marker\n")
        with self.assertRaisesRegex(ValueError, "activity marker"):
            partition_cases.split(changed, case)
        with self.assertRaisesRegex(ValueError, "line count"):
            partition_cases.case_for_source("alerts.sh", source + b"# changed\n")

    def test_fixed_sources_reconstruct_and_groups_keep_every_line(self):
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        for case_name, case in partition_cases.CASES.items():
            with self.subTest(case=case_name):
                source = (FIXED_REGRESS / case_name).read_bytes()
                common, groups, footer = partition_cases.split(source, case)
                lines = source.splitlines(keepends=True)
                body = b"".join(body for _, body in groups)

                self.assertEqual(common, b"".join(lines[:case.common_lines]))
                self.assertEqual(footer, b"".join(lines[-case.footer_lines:]))
                self.assertEqual(common + body + footer, source)
                self.assertEqual(
                    [name for name, _ in groups],
                    [group.name for group in case.groups],
                )
                self.assertEqual(footer.splitlines(keepends=True)[-1], b"exit 0\n")

                with tempfile.TemporaryDirectory(dir=TMP_ROOT) as temporary:
                    regress = pathlib.Path(temporary)
                    for other_name in partition_cases.CASES:
                        (regress / other_name).write_bytes(
                            (FIXED_REGRESS / other_name).read_bytes()
                        )
                    partition_cases.adapt(regress)
                    stem = case_name[:-len(".sh")]
                    for name, group_body in groups:
                        generated = regress / f".{stem}-groups" / f"{name}.sh"
                        self.assertEqual(
                            generated.read_bytes(), common + group_body + footer
                        )

    def test_alerts_groups_keep_negative_assertions_and_waits(self):
        source = (FIXED_REGRESS / "alerts.sh").read_bytes()
        common, groups, _ = partition_cases.split(
            source, partition_cases.CASES["alerts.sh"]
        )
        body = b"".join(body for _, body in groups)

        self.assertEqual(
            len(re.findall(
                rb"^(?:assert_unchanged|assert_fmt_unchanged) ",
                body,
                re.MULTILINE,
            )),
            14,
        )
        self.assertEqual(common.count(b"while [ $i -lt 10 ]; do"), 2)
        self.assertEqual(common.count(b"while [ $i -lt 30 ]; do"), 2)
        self.assertEqual(common.count(b"sleep 0.5"), 4)
        self.assertEqual(body.count(b"sleep 3"), 1)

    def test_osc_11colours_groups_are_only_self_contained_do_test_lines(self):
        source = (FIXED_REGRESS / "osc-11colours.sh").read_bytes()
        common, groups, _ = partition_cases.split(
            source, partition_cases.CASES["osc-11colours.sh"]
        )
        do_test = re.compile(rb"^do_test '[^']*' '[^']*' \|\| exit 1$")

        self.assertEqual(common.count(b"do_test()"), 1)
        self.assertEqual(common.count(b"sleep 0.25"), 1)
        self.assertEqual(common.count(b"remain-on-exit on"), 1)
        checks = 0
        for _, body in groups:
            for line in body.splitlines():
                if line:
                    self.assertRegex(line, do_test)
                    checks += 1
        self.assertEqual(checks, 216)

    def test_customize_mode_groups_are_only_test_calls_after_fresh_servers(self):
        source = (FIXED_REGRESS / "customize-mode.sh").read_bytes()
        common, groups, footer = partition_cases.split(
            source, partition_cases.CASES["customize-mode.sh"]
        )

        self.assertTrue(common.endswith(b"\ncleanup_servers\n"))
        self.assertEqual(footer, b"cleanup\nexit 0\n")
        calls = []
        for _, body in groups:
            calls.extend(body.splitlines())
        self.assertEqual(len(calls), 14)
        for call in calls:
            self.assertRegex(call, rb"^test_[a-z_]+$")
            self.assertEqual(common.count(b"\n" + call + b"()\n"), 1)
        self.assertEqual(len(set(calls)), 14)
        for call in calls:
            definition = common[common.index(b"\n" + call + b"()\n"):]
            first_statement = definition.split(b"\n", 3)[3]
            self.assertTrue(first_statement.startswith(b"\tstart_client\n"), call)

    def test_missing_or_changed_marker_is_rejected(self):
        for case_name, case in partition_cases.CASES.items():
            with self.subTest(case=case_name):
                source = (FIXED_REGRESS / case_name).read_bytes()
                changed = source.replace(
                    case.groups[1].marker, b"# changed marker\n"
                )

                with self.assertRaisesRegex(ValueError, f"{case.groups[1].name} marker"):
                    partition_cases.split(changed, case)

    def test_each_group_failure_is_nonzero_and_all_groups_finish(self):
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        for case_name, case in partition_cases.CASES.items():
            for failing_group in case.groups:
                with self.subTest(
                    case=case_name, failing_group=failing_group.name
                ), tempfile.TemporaryDirectory(dir=TMP_ROOT) as temporary:
                    work = pathlib.Path(temporary)
                    record = work / "groups.tsv"
                    for other_name, other_case in partition_cases.CASES.items():
                        (work / other_name).write_bytes(
                            self.synthetic_source(other_case, failing_group.name)
                        )
                    partition_cases.adapt(work)

                    environment = os.environ.copy()
                    environment["PARTITION_RECORD"] = str(record)
                    environment["TMPDIR"] = str(work)
                    result = subprocess.run(
                        ["/bin/sh", f"./{case_name}"],
                        cwd=work,
                        env=environment,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        text=True,
                        timeout=10,
                        check=False,
                    )

                    self.assertNotEqual(result.returncode, 0, result.stdout)
                    rows = [
                        line.split("\t")
                        for line in record.read_text().splitlines()
                    ]
                    names = [group.name for group in case.groups]
                    self.assertEqual({row[0] for row in rows}, set(names))
                    self.assertEqual(len({row[1] for row in rows}), len(names))
                    self.assertEqual(len({row[2] for row in rows}), len(names))
                    for name in names:
                        expected = "FAIL" if name == failing_group.name else "PASS"
                        self.assertIn(
                            f"PARTITION_GROUP case={case_name} name={name} "
                            f"status={expected}",
                            result.stdout,
                        )

    @staticmethod
    def synthetic_source(case, failing_group):
        # Same line shape as the frozen script: every group records its own
        # $$ and temporary directory, and the failing group exits early.
        # Markers that are commands (do_test ..., test_*) get no-op
        # definitions so only the injected exit can fail a group.
        common = [
            b"#!/bin/sh\n",
            b"OUT=$(mktemp -d)\n",
            b"trap 'rm -rf \"$OUT\"' EXIT\n",
        ]
        for group in case.groups:
            command = group.marker.split()[0]
            if not command.startswith(b"#"):
                common.append(command + b"() { :; }\n")
        common.extend(
            f"# common {index}\n".encode()
            for index in range(len(common) + 1, case.common_lines + 1)
        )

        bodies = []
        footer_start = case.line_count - case.footer_lines + 1
        boundaries = [group.first_line for group in case.groups] + [footer_start]
        for group, next_start in zip(case.groups, boundaries[1:]):
            record = (
                f"printf '{group.name}\\t%s\\t%s\\n' \"$$\" \"$OUT\" "
                ">>\"$PARTITION_RECORD\""
            )
            if group.name == failing_group:
                record += "; exit 7"
            body = [group.marker, f"{record}\n".encode()]
            length = next_start - group.first_line
            body.extend(
                f"# {group.name} filler {index}\n".encode()
                for index in range(len(body) + 1, length + 1)
            )
            bodies.extend(body)

        footer = [
            f"# footer {index}\n".encode()
            for index in range(1, case.footer_lines)
        ] + [b"exit 0\n"]
        source = b"".join(common + bodies + footer)
        if len(source.splitlines()) != case.line_count:
            raise AssertionError("synthetic fixture must keep the frozen line shape")
        return source


if __name__ == "__main__":
    unittest.main()

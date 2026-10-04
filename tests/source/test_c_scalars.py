import importlib.util
import pathlib
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("c_scalars", pathlib.Path(__file__).with_name("c-scalars.py"))
c_scalars = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(c_scalars)


def findings(source):
    with tempfile.TemporaryDirectory() as directory:
        path = pathlib.Path(directory) / "sample.rs"
        path.write_text(source, encoding="utf-8")
        lines = c_scalars.production_lines(path)
    rows = [*c_scalars.declaration_findings(lines), *c_scalars.return_findings(lines),
            *c_scalars.sentinel_findings(lines)]
    return sorted((kind, key) for _, kind, key in rows)


class DeclarationTest(unittest.TestCase):
    def test_integer_yes_no_flag_set_and_closed_set_names_are_reported(self):
        source = "struct Pane {\n    border_gc_set: i32,\n    flags: u32,\n    pane_status: i32,\n}\n"
        self.assertEqual(findings(source), [("int-bool", "border_gc_set"), ("int-enum", "pane_status"),
                                            ("int-flags", "flags")])

    def test_typed_fields_locals_and_quantities_are_not_reported(self):
        source = ("struct Pane {\n    border_gc_set: bool,\n    flags: PaneFlags,\n    width: u32,\n}\n"
                  "fn f() {\n    let flags: i32 = 0;\n}\n")
        self.assertEqual(findings(source), [])


class ReturnTest(unittest.TestCase):
    def test_literal_only_i32_returns_are_status_codes(self):
        source = "fn ready(x: u32) -> i32 {\n    if x == 0 {\n        return 0;\n    }\n    1\n}\n"
        self.assertEqual(findings(source), [("int-status", "ready")])

    def test_computed_i32_returns_are_quantities_unless_they_mix_in_minus_one(self):
        quantity = "fn width(x: u32) -> i32 {\n    x as i32 + 2\n}\n"
        sentinel = ("fn line(x: u32) -> i32 {\n    if x == 0 {\n        return -1;\n    }\n"
                    "    x as i32\n}\n")
        self.assertEqual(findings(quantity), [])
        self.assertEqual(findings(sentinel), [("sentinel-return", "line")])


class SentinelTest(unittest.TestCase):
    def test_comparison_assignment_and_arm_with_minus_one_are_reported(self):
        source = "fn f(x: i64) {\n    if x == -1 {}\n    let y = -1;\n    match x {\n        -1 => {}\n        _ => {}\n    }\n}\n"
        self.assertEqual([kind for kind, _ in findings(source)], ["sentinel", "sentinel", "sentinel"])

    def test_arithmetic_and_test_modules_are_not_reported(self):
        source = "fn f(x: i64) -> i64 {\n    x - 1\n}\n\n#[cfg(test)]\nmod tests {\n    const A: i64 = -1;\n    fn g(x: i64) -> bool {\n        x == -1\n    }\n}\n"
        self.assertEqual(findings(source), [])


if __name__ == "__main__":
    unittest.main()

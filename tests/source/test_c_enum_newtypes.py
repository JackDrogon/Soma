import importlib.util
import pathlib
import unittest

SPEC = importlib.util.spec_from_file_location(
    "c_enum_newtypes", pathlib.Path(__file__).with_name("c-enum-newtypes.py"))
c_enum_newtypes = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(c_enum_newtypes)


def names(source):
    return [name for _, name in c_enum_newtypes.findings(pathlib.Path("sample.rs"), source)]


class NewtypeTest(unittest.TestCase):
    def test_integer_newtype_with_enumerator_constants_is_reported(self):
        source = ("pub struct SortOrder(pub u32);\nimpl SortOrder {\n"
                  "    pub const SORT_INDEX: Self = Self(0);\n    pub const SORT_NAME: SortOrder = SortOrder(1);\n}\n")
        self.assertEqual(names(source), ["SortOrder"])

    def test_single_start_constant_and_ids_are_not_reported(self):
        source = ("pub(crate) struct WriteSequence(pub u64);\nimpl WriteSequence {\n"
                  "    pub(crate) const ZERO: Self = Self(0);\n}\npub struct PaneId(pub u32);\n")
        self.assertEqual(names(source), [])

    def test_private_field_newtype_is_the_target_form(self):
        source = ("pub struct SortOrder(u32);\nimpl SortOrder {\n"
                  "    pub const INDEX: Self = Self(0);\n    pub const NAME: Self = Self(1);\n}\n")
        self.assertEqual(names(source), [])

    def test_enums_and_test_modules_are_not_reported(self):
        source = ("pub enum Align {\n    Left,\n}\n\n#[cfg(test)]\nmod tests {\n    struct Kind(pub u32);\n"
                  "    impl Kind {\n        const A: Self = Self(0);\n        const B: Self = Self(1);\n    }\n}\n")
        self.assertEqual(names(source), [])


if __name__ == "__main__":
    unittest.main()

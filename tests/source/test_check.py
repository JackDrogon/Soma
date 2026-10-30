import contextlib
import io
import json
from pathlib import Path
import re
import subprocess
import tempfile
import time
import unittest
from unittest import mock

import check

TMP_ROOT = Path(__file__).resolve().parents[2] / "_ref/tmp"


class NormalizationTests(unittest.TestCase):
    def test_locations_do_not_change_finding_identity(self):
        samples = {
            "mod-tests-last": "src/a.rs:{line}: `mod tests` followed by production code (line {next})\n",
            "cfg-test-on-mod-only": "src/a.rs\t{line}\titem\tfn helper() {{}}\n",
            "no-for-test-names": "src/a.rs:{line}:{column}: foo_for_test\n",
            "test-backdoors": "src/a.rs:{line}: impl: mod tests: impl Example\n",
            "prefixed-free-fns": "src/a.rs\t{line}\tpane_example\tPane\tpub\t2\tcross\n",
            "dead-fns": "src/a.rs:{line} helper\n",
            "path-attributes": 'src/a.rs:{line}: #[path = "x.rs"]\n',
            "inline-unit-tests": 'src/a.rs:{line}: include\tinclude!("cases.rs")\n',
            "bare-std-result": "src/a.rs:{line}: two-arg\t#1\n",
        }
        for rule, sample in samples.items():
            with self.subTest(rule=rule):
                first = check.normalize(rule, sample.format(line=12, column=3, next=19))
                second = check.normalize(rule, sample.format(line=300, column=20, next=900))
                self.assertEqual(first, second)
                self.assertEqual(len(first), 1)
                self.assertTrue(next(iter(first)).startswith("src/a.rs\t"))

    def test_typos_drop_line_and_byte_offsets(self):
        record = {"type": "typo", "path": "./src/a.rs", "line_num": 12,
                  "byte_offset": 3, "typo": "word", "corrections": ["words"]}
        first = check.normalize("typos", json.dumps(record))
        record.update(line_num=300, byte_offset=20)
        self.assertEqual(first, check.normalize("typos", json.dumps(record)))
        self.assertEqual(first, {"src/a.rs\tword"})

    def test_single_mod_dir_identity_has_no_location_or_count(self):
        self.assertEqual(check.normalize("single-mod-dir", "src/client/input\tsingle-mod\n"), {
            "src/client/input\tsingle-mod",
        })
        for output in ("src/client/input:1: single-mod\n", "src/client/input\tsingle-mod\t1\n"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                check.normalize("single-mod-dir", output)

    def test_port_shape_identity_preserves_kind_and_written_trait_without_locations(self):
        row = "root-impl\tsrc/app/core.rs\timpl crate::ui::Port for CoreState"
        self.assertEqual(check.normalize("port-shape", row + "\n" + row + "\n"), {row})
        for output in ("src/app/core.rs:1: impl Port for CoreState", row + "\t1", "unknown\tsrc/app/core.rs\tx"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                check.normalize("port-shape", output)

    def test_only_non_module_cfg_and_cross_prefix_rows_are_findings(self):
        self.assertEqual(check.normalize("cfg-test-on-mod-only", (
            "src/a.rs\t1\tmodule\tmod tests {\n"
            "src/a.rs\t2\tinline\tfield: 1,\n"
        )), {"src/a.rs\tinline\tfield: 1,"})
        self.assertEqual(check.normalize("prefixed-free-fns", (
            "src/a.rs\t1\tpane_example\tPane\tprivate\t0\tprivate\n"
            "src/a.rs\t2\tpane_exec\tPane\tpub\t1\tcallback\n"
            "src/a.rs\t3\tpane_other\tPane\tpub\t1\tcross\n"
        )), {"src/a.rs\tpane_other\tPane\tpub\t1\tcross"})

    def test_unsafe_counts_preserve_categories_and_paths(self):
        output = (
            "    2  production\n    1  test\n    3  lint-attr\n"
            "    0  comment\n    0  other\n    6  total (= rg unsafe src | wc -l)\n"
            "--- production lines by file (top 100)\n    2  src/app/a.rs\n"
            "--- test lines by file (top 100)\n    1  src/app/a.rs\n"
        )
        self.assertEqual(check.normalize("unsafe-allowlist", output), {
            "production\tsrc/app/a.rs\t2", "test\tsrc/app/a.rs\t1",
        })
        with self.assertRaisesRegex(ValueError, "incomplete"):
            check.normalize("unsafe-allowlist", output.replace("    2  src/app/a.rs\n", ""))


class RatchetTests(unittest.TestCase):
    def test_new_finding_fails(self):
        new, stale = check.ratchet("dead-fns", {"src/a.rs\thelper"}, set())
        self.assertEqual(new, {"src/a.rs\thelper"})
        self.assertFalse(stale)

    def test_stale_allowance_passes(self):
        new, stale = check.ratchet("dead-fns", set(), {"src/a.rs\thelper"})
        self.assertFalse(new)
        self.assertEqual(stale, {"src/a.rs\thelper"})

    def test_comments_and_blank_lines_are_ignored(self):
        self.assertEqual(check.known_entries(
            "# reason\n\n  # another reason\nsrc/a.rs\thelper\n\n"
        ), {"src/a.rs\thelper"})

    def test_unsafe_count_rise_and_new_file_fail(self):
        allowed = {"production\tsrc/a.rs\t2"}
        new, stale = check.ratchet("unsafe-allowlist", {
            "production\tsrc/a.rs\t3", "test\tsrc/new.rs\t1",
        }, allowed)
        self.assertEqual(new, {"production\tsrc/a.rs\t3", "test\tsrc/new.rs\t1"})
        self.assertFalse(stale)

    def test_unsafe_drop_and_disappeared_file_are_stale(self):
        allowed = {"production\tsrc/a.rs\t2", "test\tsrc/a.rs\t1"}
        new, stale = check.ratchet("unsafe-allowlist", {"production\tsrc/a.rs\t1"}, allowed)
        self.assertFalse(new)
        self.assertEqual(stale, allowed)


class ArchitectureTests(unittest.TestCase):
    def setUp(self):
        boundaries = mock.patch.object(check, "BOUNDARY_PORTS", {})
        boundaries.start()
        self.addCleanup(boundaries.stop)
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        self.work = tempfile.TemporaryDirectory(prefix="soma-ddd-unit-", dir=TMP_ROOT)
        self.addCleanup(self.work.cleanup)
        self.root = Path(self.work.name)

    def fixture(self, path, text=""):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def c_string_findings(self, path, text):
        self.fixture(path, text)
        return check.normalize("c-strings", check.scan_c_strings(self.root, time.monotonic() + 5))

    def test_c_strings_report_types_and_literals_everywhere_once_per_kind(self):
        text = (
            'use std::ffi::CStr;\nfn a(x: &CStr) -> CString { c"x".into() }\n'
            '// CStr in a comment\nconst B: &str = "CString c\\"x";\nconst C: &[u8] = b"x";\n'
            'fn abc() { let s = br"c"; }\n#[cfg(test)]\nmod tests { const T: &CStr = cr"y"; }\n'
        )
        for path in ("src/a.rs", "crates/x/src/b.rs", "tests/c.rs", "benches/d.rs"):
            with self.subTest(path=path):
                self.assertEqual(self.c_string_findings(path, text), {
                    f"{path}\tCStr", f"{path}\tCString", f'{path}\tc"',
                })
                (self.root / path).unlink()
        self.assertEqual(self.c_string_findings("src/e.rs", "fn f(p: *const c_char) {}\n"), {"src/e.rs\tc_char"})

    def test_c_strings_allow_private_representation_in_boundary_files(self):
        private = (
            'fn f(name: &[u8]) -> CString { CString::new(name).unwrap() }\n'
            'pub fn g(name: &[u8]) -> i32 {\n    let c = CString::new(name);\n    open(c"/dev/null")\n}\n'
            "pub(super) struct Image {\n    value: CString,\n    pub(super) len: usize,\n}\n"
            "impl Image {\n    pub(super) fn ptr(&self) -> *const u8 { self.value.as_ptr().cast::<c_char>().cast() }\n}\n"
            "struct Hidden(CString);\nenum Inner { A(CString) }\nconst LOCAL: &CStr = c\"x\";\n"
        )
        with mock.patch.object(check, "C_STRING_BOUNDARY_FILES", {"src/os.rs"}):
            self.assertEqual(self.c_string_findings("src/os.rs", private), set())

    def test_c_strings_report_every_visible_interface_in_boundary_files(self):
        leaks = {
            "pub fn h(x: &CStr) {}\n": "CStr",
            "pub(crate) fn h(x: &CStr) {}\n": "CStr",
            "pub fn h(\n    value: &std::ffi::CStr,\n) {}\n": "CStr",
            "pub(super) fn h() -> CString { todo!() }\n": "CString",
            "pub enum E {\n    A,\n    B(\n        CString,\n    ),\n}\n": "CString",
            "pub(crate) struct S {\n    pub(crate) value: CString,\n}\n": "CString",
            "pub struct T(pub CString);\n": "CString",
            "pub type P = *const c_char;\n": "c_char",
            "pub(crate) const N: &CStr = c\"x\";\n": "CStr",
            "pub trait Q {\n    fn q(&self) -> &CStr;\n}\n": "CStr",
            "impl From<S> for CString {\n    fn from(_: S) -> Self { todo!() }\n}\n": "CString",
        }
        with mock.patch.object(check, "C_STRING_BOUNDARY_FILES", {"src/os.rs"}):
            for text, kind in leaks.items():
                with self.subTest(text=text):
                    self.assertEqual(self.c_string_findings("src/os.rs", text), {f"src/os.rs\tpub {kind}"})

    def findings(self, rule):
        scan = {"layer-deps": check.scan_layer_deps, "foreign-impl": check.scan_foreign_impl,
                "impl-placement": check.scan_impl_placement, "doc-gap": check.scan_doc_gap,
                "fn-complexity": check.scan_fn_complexity, "port-shape": check.scan_port_shape,
                "doc-examples": check.scan_doc_examples, "address-identity": check.scan_address_identity,
                "slot-wrapper": check.scan_slot_wrapper}[rule]
        return check.normalize(rule, scan(self.root, time.monotonic() + 5))

    def test_given_addresses_used_as_names_when_scanning_then_production_sites_are_findings(self):
        self.fixture("src/mux/mod.rs", (
            'fn log(client: &Client) {\n    log_debug!("client {client:p} ready");\n}\n'
            'fn positional(job: &Job) {\n    log_debug!("job {:p}", job);\n}\n'
            "fn tag(object: &T) -> u64 {\n    ptr::from_ref(object).addr() as u64\n}\n"
            "fn cast(object: &T) -> usize {\n    ptr::from_ref(object) as usize\n}\n"
            'fn keyed(key: K) {\n    log_debug!("client {key:#x} {{:p}} {:?}", key);\n}\n'
            "// log_debug!(\"client {client:p}\");\n"
            '#[cfg(test)]\nmod tests {\n    fn probe(x: &u8) -> usize {\n        log_debug!("{x:p}");\n'
            "        ptr::from_ref(x).addr()\n    }\n}\n"
        ))
        self.assertEqual(self.findings("address-identity"), {
            'src/mux/mod.rs\tpointer-format log_debug!("client {client:p} ready");',
            'src/mux/mod.rs\tpointer-format log_debug!("job {:p}", job);',
            "src/mux/mod.rs\tpointer-integer ptr::from_ref(object).addr() as u64",
            "src/mux/mod.rs\tpointer-integer ptr::from_ref(object) as usize",
        })

    def test_given_equivalent_spellings_when_scanning_addresses_then_each_is_a_finding(self):
        spellings = {
            'log_debug!(r"value {value:p}");': "pointer-format",
            'log_debug!(r#"value {value:p}"#);': "pointer-format",
            'log_debug!("value {value:016p}");': "pointer-format",
            'log_debug!("{{{value:p}}}");': "pointer-format",
            "let n = (value as *const Value) as usize;": "pointer-integer",
        }
        for line, kind in spellings.items():
            with self.subTest(line=line):
                self.fixture("src/mux/mod.rs", f"fn f(value: &Value) {{\n    {line}\n}}\n")
                self.assertEqual(self.findings("address-identity"), {f"src/mux/mod.rs\t{kind} {line}"})
        for line in ('log_debug!("{{value:p}}");', 'log_debug!("{value:x} {value:?}");', "let n = value as usize;"):
            with self.subTest(line=line):
                self.fixture("src/mux/mod.rs", f"fn f(value: &Value) {{\n    {line}\n}}\n")
                self.assertEqual(self.findings("address-identity"), set())

    def test_given_slot_table_wrappers_when_scanning_then_only_pure_forwarders_are_findings(self):
        self.fixture("src/mux/mod.rs", (
            "pub struct Forwarder {\n    table: SlotMap<K, V>,\n}\n"
            "impl Forwarder {\n    pub fn insert(&mut self, value: V) -> K {\n        self.table\n            .insert(value)\n    }\n"
            "    pub fn get(&self, key: K) -> Option<&V> {\n        self.table.get(key).map(Box::as_ref)\n    }\n}\n"
            "pub struct Counted {\n    table: SlotMap<K, V>,\n}\n"
            "impl Counted {\n    pub fn bump(&mut self, key: K) -> Option<usize> {\n        let entry = self.table.get_mut(key)?;\n"
            "        Some(entry.count)\n    }\n}\n"
            "pub struct Indexed {\n    table: SlotMap<K, V>,\n    index: BTreeMap<u32, K>,\n}\n"
            "impl Indexed {\n    pub fn get(&self, key: K) -> Option<&V> {\n        self.table.get(key)\n    }\n}\n"
            "pub struct Borrowed {\n    table: RefCell<SlotMap<K, V>>,\n}\n"
            "impl Borrowed {\n    pub fn get(&self) -> usize {\n        self.table.borrow().len()\n    }\n}\n"
        ))
        self.assertEqual(self.findings("slot-wrapper"), {"src/mux/mod.rs\tstruct Forwarder"})

    def test_given_a_statement_forwarder_when_scanning_wrappers_then_the_semicolon_changes_nothing(self):
        for body in ("self.values.register(key, value).unwrap()", "self.values.register(key, value).unwrap();"):
            with self.subTest(body=body):
                self.fixture("src/mux/mod.rs", (
                    "pub struct Wrapper {\n    values: CompanionSlots<K, V>,\n}\n"
                    f"impl Wrapper {{\n    pub fn register(&mut self, key: K, value: V) {{\n        {body}\n    }}\n}}\n"
                ))
                self.assertEqual(self.findings("slot-wrapper"), {"src/mux/mod.rs\tstruct Wrapper"})

    def test_given_standalone_crate_api_when_scanning_then_items_without_a_code_example_are_findings(self):
        example = "/// Adds.\n///\n/// ```\n/// assert!(true);\n/// ```\n"
        self.fixture("crates/c/src/lib.rs", (
            f"{example}pub fn documented() {{}}\n"
            "/// No example.\npub fn bare() {}\n"
            "/// Crate-private.\npub(crate) fn internal() {}\n"
            "/// A type.\npub struct S;\n"
            f"impl S {{\n    {example.replace(chr(10), chr(10) + '    ')}pub fn method(&self) {{}}\n"
            "    /// No example.\n    pub const LIMIT: usize = 1;\n}\n"
            "impl Clone for S {\n    fn clone(&self) -> Self { S }\n}\n"
            "/// No example.\n#[macro_export]\nmacro_rules! m { () => {}; }\n"
            "#[cfg(test)]\nmod tests {\n    pub fn helper() {}\n}\n"
        ))
        self.fixture("crates/c/src/test_support.rs", "pub fn fixture() {}\n")
        # Context crates under `src/` are not this rule's subject.
        self.fixture("src/mux/mod.rs", "pub fn context_api() {}\n")
        self.assertEqual(self.findings("doc-examples"), {
            "crates/c/src/lib.rs\tfn bare",
            "crates/c/src/lib.rs\tstruct S",
            "crates/c/src/lib.rs\tconst S::LIMIT",
            "crates/c/src/lib.rs\tmacro m",
        })

    def test_given_doc_comment_forms_when_scanning_then_only_real_fences_count(self):
        self.fixture("crates/c/src/lib.rs", (
            "/**\n * Block doc.\n *\n * ```\n * assert!(true);\n * ```\n */\npub fn block_doc() {}\n"
            "/// Tilde fence.\n///\n/// ~~~rust\n/// assert!(true);\n/// ~~~\npub fn tilde() {}\n"
            "/// Mentions ``` in prose without a block.\npub fn prose() {}\n"
            "/* not a doc\n ```\n */\npub fn plain_comment() {}\n"
            "/*\n#[macro_export]\nmacro_rules! commented { () => {}; }\n*/\n"
            "#[cfg(test)]\nmod tests {\n    #[macro_export]\n    macro_rules! test_only { () => {}; }\n}\n"
            "/// A trait.\n///\n/// ```\n/// assert!(true);\n/// ```\npub trait T {\n"
            "    /// No example.\n    fn bare(&self);\n"
            "    /// Example.\n    ///\n    /// ```\n    /// assert!(true);\n    /// ```\n    fn shown(&self) {}\n}\n"
            "/// Private trait.\ntrait Hidden {\n    fn hidden(&self);\n}\n"
        ))
        self.assertEqual(self.findings("doc-examples"), {
            "crates/c/src/lib.rs\tfn prose",
            "crates/c/src/lib.rs\tfn plain_comment",
            "crates/c/src/lib.rs\tfn T::bare",
        })

    def test_given_doc_attributes_and_inline_code_when_scanning_then_only_real_fences_count(self):
        self.fixture("crates/c/src/lib.rs", (
            '#[doc = "Attribute doc.\\n\\n```rust\\nassert!(true);\\n```"]\npub fn attribute_doc() {}\n'
            '#[doc = r#"Raw attribute doc.\n\n```\nassert!(true);\n```"#]\npub fn raw_attribute_doc() {}\n'
            "/// ```inline``` code only, no block.\npub fn inline_code() {}\n"
            '#[doc = "No example."]\npub fn attribute_without_example() {}\n'
        ))
        self.assertEqual(self.findings("doc-examples"), {
            "crates/c/src/lib.rs\tfn inline_code",
            "crates/c/src/lib.rs\tfn attribute_without_example",
        })

    def test_given_overlapping_prefixes_when_mapping_then_longest_owner_wins(self):
        cases = {
            'src/emulator/grid/mod.rs': "emulator",
            'src/tty/client_tty/attributes.rs': "tty",
            'src/tty/keys.rs': "tty",
            'src/tty/driver/tty_restore.rs': "tty",
            'src/tty/dispatch.rs': "tty",
            'src/ui/overlay/menu_draw.rs': "ui",
            "src/kernel/colour.rs": "kernel",
            "src/kernel/style.rs": "kernel",
            "src/kernel/attributes.rs": "kernel",
            "src/kernel/utf8.rs": "kernel",
            "src/emulator/screen_write/combined.rs": "emulator",
            "src/kernel/name.rs": "kernel",
            'src/buffer/mod.rs': "buffer",
            'src/server/actions.rs': "server",
            'src/server/option_changes.rs': "server",
            'src/client/mod.rs': "client",
            'src/events/payload/client.rs': "events",
            'src/client/file/mod.rs': "client",
            'src/client/file/files.rs': "client",
            'src/client/file/driver.rs': "client",
            'src/platform/log.rs': "platform",
            'src/platform/shell.rs': "platform",
            'src/platform/signal.rs': "platform",
            'src/app/role/server.rs': "app",
            'src/app/role/client.rs': "app",
            'src/ui/mode/entry.rs': "ui",
            'src/ui/mode/stack.rs': "ui",
            'src/ui/pane_prompt.rs': "ui",
            'src/events/payload/window.rs': "events",
            "src/kernel/theme.rs": "kernel",
            "src/mux/window/geometry.rs": "mux",
            "src/kernel/key.rs": "kernel",
            "src/kernel/environment.rs": "kernel",
            "src/kernel/geometry.rs": "kernel",
            "src/kernel/error.rs": "kernel",
            "src/reach.rs": "app",
            "src/main.rs": "app",
        }
        for context in ("command", "config", "control", "events", "format", "mux",
                        "platform", "process", "ui", "kernel", "tty", "emulator", "deadline", "resource_probe",
                          "buffer", "server", "client", "language", "parser", "queue"):
            cases[f"src/{context}/nested/item.rs"] = context
        for path, expected in cases.items():
            with self.subTest(path=path):
                self.assertEqual(check.context_for_source(path), expected)
        # The runtime and text are standalone crates under `crates/`, not `src/` contexts.
        for path in ("src/unmapped.rs", "src/runtime/io.rs", "src/text/vis.rs"):
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "ownership"):
                check.context_for_source(path)
        kernel_prefixes = [prefix for prefix, context in check.CONTEXT_PREFIXES if context == "kernel"]
        self.assertEqual(kernel_prefixes, ["src/kernel/"])
        nested = [prefix for prefix, _ in check.CONTEXT_PREFIXES
                  if prefix not in ("src/reach.rs", "src/main.rs") and not re.fullmatch(r"src/\w+/", prefix)]
        self.assertEqual(nested, [], "ownership is by top-level directory only")
        self.assertEqual([len(prefix) for prefix, _ in check.CONTEXT_PREFIXES],
                         sorted((len(prefix) for prefix, _ in check.CONTEXT_PREFIXES), reverse=True))

    def test_given_brace_imports_when_extracting_then_each_leaf_and_inline_path_survives(self):
        code = (
            'use crate::{app::core::CoreState, emulator::grid::{self as grid, Cell as C}, kernel::utf8::*};\nuse {crate::mux::window::Pane, crate::config::options::Options};\nfn f() { crate :: app :: driver :: IoContext::new(); }\n'
        )
        self.assertEqual({reference for _, reference in check.crate_references(code)}, {
            "crate::app::core::CoreState", 'crate::emulator::grid', 'crate::emulator::grid::Cell',
            "crate::kernel::utf8::*", "crate::mux::window::Pane", "crate::config::options::Options",
            "crate::app::driver::IoContext::new",
        })

    def test_given_layer_edges_when_scanning_then_only_forbidden_references_are_findings(self):
        self.fixture('src/mux/registry.rs', (
            'use crate::emulator::grid::Cell;\nuse crate::config::options::Options;\nuse crate::runtime::io::Io;\nuse crate::kernel::geometry::Rect;\nuse crate::mux::window::Pane;\nuse crate::ui::overlay::menu::Menu;\nfn f() { crate::app::core::CoreState::new(); }\n'
        ))
        # `crate::runtime::…` resolves through the crate-root alias, with no `src/runtime` file behind it.
        for path in ('src/emulator/grid/mod.rs', "src/config/options/mod.rs",
                     "src/kernel/geometry.rs", "src/mux/window/mod.rs", 'src/ui/overlay/menu.rs', "src/app/core.rs"):
            self.fixture(path)
        self.assertEqual(self.findings("layer-deps"), {
            'src/mux/registry.rs\tmux -> ui\tcrate::ui::overlay::menu::Menu',
            'src/mux/registry.rs\tmux -> app\tcrate::app::core::CoreState::new',
        })

    def test_given_the_terminfo_crate_alias_when_scanning_then_only_tty_may_name_it(self):
        # `crate::terminfo::…` resolves through the crate-root alias; tty is the crate's only user.
        self.fixture("src/tty/term.rs", "use crate::terminfo::{LoadError, load};\n")
        self.fixture("src/mux/registry.rs", "fn f() { crate::terminfo::tparm::expand(); }\n")
        self.assertEqual(self.findings("layer-deps"), {
            "src/mux/registry.rs\tmux -> terminfo\tcrate::terminfo::tparm::expand",
        })

    def test_given_the_edge_table_when_checked_then_infrastructure_and_same_layer_directions_hold(self):
        for source, target in (("deadline", "runtime"), ("deadline", "kernel"), ("resource_probe", "runtime"),
                               ("process", "resource_probe"),
                               ("client", "tmux_transport"), ("server", "tmux_transport"),
                               ("mux", "config"), ("emulator", "buffer"), ("buffer", "runtime"),
                               ("command", "server"), ("client", "tty"), ("server", "events"),
                               ("ui", "format"), ("control", "client"), ("server", "format"),
                               ("server", "tty"), ("events", "format"), ("app", "command"),
                               ("queue", "language"), ("events", "language"), ("mux", "queue"), ("mux", "language"),
                               ("server", "queue"), ("parser", "kernel"), ("parser", "platform"),
                               ("parser", "language"), ("config", "parser"), ("command", "parser"),
                               ("ui", "parser"), ("events", "parser"), ("ui", "client"),
                               # Decision 005 order client < format < events; M-APP MA-1 reads client storage from events.
                               ("events", "client")):
            with self.subTest(source=source, target=target):
                self.assertIn(target, check.ALLOWED_DEPS[source])
        for source, target in (("platform", "runtime"), ("kernel", "runtime"),
                               ("resource_probe", "kernel"),
                               # Only the endpoints reach the tmux transport (docs/tmux-ipc-design.md §1).
                               ("process", "tmux_transport"), ("mux", "tmux_transport"), ("command", "tmux_transport"), ("format", "tmux_transport"),
                               ("config", "mux"), ("buffer", "emulator"), ("emulator", "mux"),
                               ("tty", "ui"), ("ui", "command"), ("client", "ui"),
                               # M-APP MACLI-1 removed the client -> control/events back edges (cycle with format/events).
                               ("client", "control"), ("client", "events"),
                               ("format", "server"), ("language", "queue"), ("queue", "command"),
                               ("queue", "mux"), ("language", "config"), ("language", "parser"),
                               ("queue", "parser"), ("parser", "command"), ("parser", "config")):
            with self.subTest(source=source, target=target):
                self.assertNotIn(target, check.ALLOWED_DEPS[source])
        for context, targets in check.ALLOWED_DEPS.items():
            self.assertNotIn("app", targets)
            if context not in ("kernel", "resource_probe"):
                self.assertIn("kernel", targets)
            self.assertIn("text", targets)
        self.assertEqual(check.ALLOWED_DEPS["kernel"], {"text"})
        self.assertEqual(check.ALLOWED_DEPS["resource_probe"], {"runtime", "text"})
        # docs/text-terminfo-extraction-design.md §3.2: text is a standalone crate every context may use, and it
        # depends on no Soma package at all.
        self.assertNotIn("text", check.ALLOWED_DEPS)
        self.assertEqual(check.STANDALONE_DEPS["soma-text"], {"bitflags", "unicode-width"})
        self.assertEqual(check.STANDALONE_PACKAGES["soma-text"], set(check.ALLOWED_DEPS))
        # §3.4: terminfo is a standalone crate on text and its decoder only, and tty is its only user.
        self.assertNotIn("terminfo", check.ALLOWED_DEPS)
        self.assertEqual(check.STANDALONE_DEPS["soma-terminfo"], {"soma-text", "terminfokit", "bstr", "rustix"})
        self.assertEqual(check.STANDALONE_PACKAGES["soma-terminfo"], {"tty"})
        # docs/runtime-extraction-design.md §1: the runtime is a standalone crate, not a context, and the only Soma
        # package it may depend on is `soma-slots`; its users are exactly the contexts the matrix grants the label.
        self.assertNotIn("runtime", check.ALLOWED_DEPS)
        self.assertEqual({dep for dep in check.STANDALONE_DEPS["soma-runtime"] if dep.startswith("soma-")}, {"soma-slots"})
        self.assertEqual(check.STANDALONE_PACKAGES["soma-runtime"],
                         {context for context, targets in check.ALLOWED_DEPS.items() if "runtime" in targets})
        self.assertIn("app", check.STANDALONE_PACKAGES["soma-runtime"])
        self.assertNotIn("kernel", check.STANDALONE_PACKAGES["soma-runtime"])
        # docs/transport-extraction-design.md: the tmux transport is a standalone crate on the runtime and the protocol
        # crate only, and exactly the protocol endpoints (docs/tmux-ipc-design.md §1) may use it.
        self.assertNotIn("tmux_transport", check.ALLOWED_DEPS)
        self.assertEqual({dep for dep in check.STANDALONE_DEPS["soma-tmux-transport"] if dep.startswith("soma-")},
                         {"soma-runtime", "soma-tmux-ipc"})
        self.assertEqual(check.STANDALONE_PACKAGES["soma-tmux-transport"], {"client", "server", "connection", "app"})
        # docs/test-placement-design.md §4: the test harness sits on nix and rustix only, and every context's tests may
        # use it (harness-edge keeps it out of the builds).
        self.assertEqual(check.STANDALONE_DEPS["soma-test-harness"], {"nix", "rustix"})
        self.assertEqual(check.STANDALONE_PACKAGES["soma-test-harness"], set(check.ALLOWED_DEPS))
        self.assertEqual(check.ALLOWED_DEPS["parser"], {"kernel", "platform", "language", "text"})

    def test_given_parser_when_scanning_then_language_values_do_not_depend_on_the_machine(self):
        self.fixture("src/language/command.rs", "pub struct Command;\nuse crate::parser::grammar::Parser;\n")
        self.fixture("src/parser/grammar.rs", "pub struct Parser;\nuse crate::language::command::Command;\n")
        for context in ("config", "command", "ui", "events"):
            self.fixture(f"src/{context}/mod.rs", "use crate::parser::grammar::Parser;\n")
        self.assertEqual(self.findings("layer-deps"), {
            "src/language/command.rs\tlanguage -> parser\tcrate::parser::grammar::Parser",
        })

    def test_given_each_context_when_using_text_then_the_dependency_is_allowed(self):
        # `crate::text::…` resolves through the crate-root alias, with no `src/text` file behind it.
        for context in check.ALLOWED_DEPS:
            self.fixture(f"src/{context}/mod.rs", "use crate::text::{vis::VisFlags, is_c_space};\n")
        self.assertEqual(self.findings("layer-deps"), set())

    def test_given_moved_types_when_implemented_then_only_foreign_inherent_impls_fail(self):
        self.fixture("src/kernel/name.rs", "pub struct NameRules;\nimpl NameRules {}\n")
        self.fixture("src/platform/log.rs", "impl NameRules {}\nimpl Trait for NameRules {}\n")
        self.assertEqual(self.findings("foreign-impl"), {
            "src/platform/log.rs\tplatform -> kernel\timpl NameRules",
        })

    def test_given_mapped_module_paths_when_resolving_then_the_longest_existing_prefix_wins(self):
        self.fixture("src/kernel/geometry.rs", (
            'use crate::{events::payload::client::Notice, emulator::grid::view::Grid, kernel::utf8::Utf8Char, server::actions::ServerActions, tty::client_tty::Tty};\n'
        ))
        for path in ('src/server/actions.rs', 'src/events/payload/client.rs',
                     'src/tty/mod.rs', 'src/tty/client_tty/mod.rs', 'src/emulator/grid/mod.rs',
                     "src/kernel/utf8.rs"):
            self.fixture(path)
        self.assertEqual(self.findings("layer-deps"), {
            'src/kernel/geometry.rs\tkernel -> server\tcrate::server::actions::ServerActions',
            'src/kernel/geometry.rs\tkernel -> events\tcrate::events::payload::client::Notice',
            'src/kernel/geometry.rs\tkernel -> tty\tcrate::tty::client_tty::Tty',
            'src/kernel/geometry.rs\tkernel -> emulator\tcrate::emulator::grid::view::Grid',
        })

    def test_given_root_exported_macros_when_referenced_then_the_defining_file_owns_them(self):
        self.fixture('src/platform/log.rs', "#[macro_export]\nmacro_rules! log_debug { () => {}; }\n")
        self.fixture('src/platform/bytes.rs', "#[macro_export]\nmacro_rules! fatalx { () => {}; }\n")
        self.fixture("src/kernel/geometry.rs", "fn f() { crate::log_debug!(); crate::fatalx!(); }\n")
        self.fixture('src/mux/registry.rs', "fn f() { crate::log_debug!(); }\n")
        self.assertEqual(self.findings("layer-deps"), {
            "src/kernel/geometry.rs\tkernel -> platform\tcrate::log_debug",
            "src/kernel/geometry.rs\tkernel -> platform\tcrate::fatalx",
        })

    def test_given_tests_and_literals_when_scanning_then_only_production_code_is_checked(self):
        self.fixture("src/kernel/geometry.rs", '''
// crate::app::core::Comment
/* crate::app::core::Block /* nested */ */
const TEXT: &str = "crate::app::core::String";
const RAW: &str = r##"crate::app::core::Raw \" #"##;
#[cfg(test)]
#[allow(dead_code)]
mod tests {
    use crate::app::core::Test;
    mod nested { use crate::app::core::Nested; }
}
use crate::app::core::Production;
#[cfg(test)]
mod fixture;
''')
        self.fixture("src/app/core.rs")
        for path in ("src/kernel/geometry/fixture.rs", "src/mux/tests.rs", "src/mux/pane_tests.rs",
                     "src/mux/tests/helper.rs", "src/mux/test_support.rs"):
            self.fixture(path, "use crate::app::core::TestOnly;")
        self.assertEqual(self.findings("layer-deps"), {
            "src/kernel/geometry.rs\tkernel -> app\tcrate::app::core::Production",
        })

    def test_given_an_allowed_violation_when_a_new_item_is_used_then_the_ratchet_fails(self):
        self.fixture("src/kernel/geometry.rs", "use crate::app::core::Existing;\n")
        self.fixture("src/app/core.rs")
        known = self.findings("layer-deps")
        self.fixture("src/kernel/geometry.rs", "\n\nuse crate::app::core::{Existing, New};\n")
        found = self.findings("layer-deps")
        new, stale = check.ratchet("layer-deps", found, known)
        self.assertEqual(new, {"src/kernel/geometry.rs\tkernel -> app\tcrate::app::core::New"})
        self.assertFalse(stale)
        self.assertEqual(check.ratchet("layer-deps", known, found), (set(), new))

    def test_given_inherent_and_trait_impls_when_scanning_then_only_foreign_inherent_impls_fail(self):
        self.fixture("src/app/core.rs", "pub struct CoreState;\n")
        self.fixture("src/kernel/geometry.rs", "pub struct Rect;\n")
        self.fixture('src/mux/registry.rs', (
            "impl CoreState {}\nimpl<T: Clone>\ncrate::kernel::geometry::Rect\nwhere T: Copy\n{}\n"
            "impl Trait for CoreState {}\nimpl<T> Trait<T> for Rect {}\n"
            "struct Local;\nimpl Local {}\n"
            "#[cfg(test)]\nmod tests {\n    impl Rect {}\n    struct CoreState;\n}\n"
        ))
        self.fixture("src/app/driver.rs", "impl CoreState {}\n")
        self.fixture("src/mux/other.rs", "impl Local {}\n")
        self.fixture("src/mux/impl_tests.rs", "impl CoreState {}\n")
        self.assertEqual(self.findings("foreign-impl"), {
            'src/mux/registry.rs\tmux -> app\timpl CoreState',
            'src/mux/registry.rs\tmux -> kernel\timpl Rect',
        })

    def test_given_type_kinds_and_ambiguous_names_when_scanning_then_ambiguous_contexts_are_skipped(self):
        self.fixture('src/mux/registry.rs', (
            "struct Shared;\nenum Choice { A }\nunion Value { n: u32 }\ntype Alias = Value;\n"
        ))
        self.fixture("src/config/options.rs", "struct Shared;\n")
        self.fixture('src/command/table.rs', "impl Shared {}\nimpl Choice {}\nimpl Value {}\nimpl Alias {}\n")
        self.assertEqual(self.findings("foreign-impl"), {
            'src/command/table.rs\tcommand -> mux\timpl Choice',
            'src/command/table.rs\tcommand -> mux\timpl Value',
            'src/command/table.rs\tcommand -> mux\timpl Alias',
        })

    def test_given_impls_in_type_trait_and_third_files_when_scanning_then_only_third_place_impls_fail(self):
        self.fixture("src/app/core.rs", "pub struct CoreState;\nimpl CoreState {}\nimpl Display for CoreState {}\n")
        self.fixture("src/ui/port.rs", (
            "pub trait Port {}\nimpl Port for CoreState {}\n"
            "pub trait Mixin {}\nimpl<T: Hook> Mixin for T {}\n"
        ))
        self.fixture("src/kernel/colour.rs", "pub struct Colour;\n")
        self.fixture("src/kernel/blend.rs", "pub trait Blend {}\nimpl Blend for Colour {}\n")
        self.fixture("src/app/port_ports.rs", (
            "impl crate::ui::port::Port for CoreState {}\nimpl From<u8> for Colour {}\nimpl !Send for CoreState {}\n"
            "impl CoreState {}\n#[cfg(test)]\nmod tests {\n    impl Extra for CoreState {}\n}\n"
        ))
        self.fixture("src/mux/a.rs", "struct Twin;\n")
        self.fixture("src/mux/b.rs", "struct Twin;\n")
        self.fixture("src/mux/c.rs", "impl Port for Twin {}\nimpl Twin {}\n")
        self.assertEqual(self.findings("impl-placement"), {
            "src/app/port_ports.rs\timpl Port for CoreState",
            "src/app/port_ports.rs\timpl From for Colour",
            "src/app/port_ports.rs\timpl Send for CoreState",
            "src/app/port_ports.rs\timpl CoreState",
        })

    def test_port_shape_legacy_rules_miss_root_impl_in_core(self):
        self.fixture("Cargo.toml", "[dependencies]\n")
        self.fixture("src/kernel/error.rs")
        self.fixture("src/ui/port.rs", "/// Boundary.\npub trait Port {\n    /// Relay.\n    fn relay(&self);\n}\n")
        self.fixture("src/app/core.rs", (
            "/// Composition root.\npub struct CoreState;\n"
            "impl Port for CoreState {\n    fn relay(&self) { self.target.relay(); }\n}\n"
        ))
        run = self.root / "_ref/tmp/legacy"
        run.mkdir(parents=True)
        # crate-manifest and field-privacy read repository files (context manifests, the reviewed POD list) whose
        # entries this source-only fixture does not have.
        for rule in check.RULES:
            if rule not in ("port-shape", "crate-manifest", "field-privacy"):
                with self.subTest(rule=rule):
                    result = check.check_rule(self.root, run, rule, time.monotonic() + 5)
                    self.assertEqual(result[0], "PASS", (run / f"{rule}.log").read_text())

    def test_port_shape_roots_are_found_in_ports_type_and_other_context_files(self):
        self.fixture("src/ui/port.rs", "trait Port { fn relay(&self); fn flush(&self); }\n")
        text = "impl<T> crate::ui::port::Port<T> for CoreState<T> { fn relay(&self) { self.target.relay(); } }\n"
        for path in ("src/app/port_ports.rs", "src/app/core.rs", "src/ui/root.rs"):
            self.fixture(path, text)
        self.fixture("src/app/driver.rs", "impl Port for RoleDriver {}\nimpl Port for IoContext<'_> {}\n")
        found = self.findings("port-shape")
        self.assertEqual(found, {
            *(f"root-impl\t{path}\timpl crate::ui::port::Port for CoreState"
              for path in ("src/app/port_ports.rs", "src/app/core.rs", "src/ui/root.rs")),
            "root-impl\tsrc/app/driver.rs\timpl Port for RoleDriver",
            "root-impl\tsrc/app/driver.rs\timpl Port for IoContext",
        })
        self.fixture("src/app/core.rs", "\n\n" + text + text)
        self.assertEqual(self.findings("port-shape"), found)

    def test_port_shape_external_traits_are_not_ports_but_crate_homonyms_are(self):
        self.fixture("src/app/core.rs", "\n".join(
            f"impl {name} for CoreState {{}}"
            for name in ("Drop", "Default", "From<u8>", "Debug", "Display", "Wake", "Iterator")
        ) + "\nfn iter<'a>(&self) -> impl Iterator<Item = Key> + use<'a> { let keys = self.keys(); keys }\n")
        self.assertEqual(self.findings("port-shape"), set())
        self.fixture("src/mux/port.rs", "trait Default {}\n")
        self.assertEqual(self.findings("port-shape"), {
            "root-impl\tsrc/app/core.rs\timpl Default for CoreState",
        })

    def test_port_shape_reports_std_conversions_from_the_root_into_lower_types(self):
        self.fixture("src/emulator/clock.rs", "pub struct HistoryClock;\n")
        self.fixture("src/app/clock_ports.rs", (
            "impl From<&CoreState> for HistoryClock { fn from(core: &CoreState) -> Self { Self } }\n"
            "impl<'a> TryFrom<&'a IoContext<'a>>\n    for Lease where Lease: Sized {}\n"
            "impl From<u8> for HistoryClock { fn from(_: u8) -> Self { Self } }\n"
        ))
        self.assertEqual(self.findings("port-shape"), {
            "root-conversion\tsrc/app/clock_ports.rs\timpl From<&CoreState> for HistoryClock",
            "root-conversion\tsrc/app/clock_ports.rs\timpl<'a> TryFrom<&'a IoContext<'a>> for Lease",
        })

    def test_port_shape_aliases_expand_plain_brace_nested_and_self_imports(self):
        self.fixture("src/ui/port.rs", "trait Port { fn relay(&self); }\n")
        imports = (
            "use crate::ui::port::Port as Alias;",
            "use crate::ui::port::{Port as Alias};",
            "use crate::{ui::{port::{Port as Alias}}};",
            "use crate::ui::port::Port::{self as Alias};",
            "use {std::fmt::Debug, crate::ui::{port::Port as Alias}};",
        )
        for declaration in imports:
            with self.subTest(declaration=declaration):
                self.fixture("src/app/core.rs", declaration + "\nimpl Alias for CoreState {}\n")
                self.assertEqual(self.findings("port-shape"), {
                    "root-impl\tsrc/app/core.rs\timpl Alias for CoreState",
                    "single-method-port\tsrc/ui/port.rs\ttrait Port",
                })

    def test_port_shape_two_aliases_keep_same_named_traits_distinct(self):
        for context in ("mux", "ui"):
            self.fixture(f"src/{context}/port.rs", "trait Port { fn relay(&self); }\n")
        self.fixture("src/app/core.rs", (
            "use crate::{mux::port::Port as MuxPort, ui::port::Port as UiPort};\n"
            "impl MuxPort for CoreState {}\nimpl UiPort for CoreState {}\n"
            "use std::fmt::Debug as External;\nimpl External for CoreState {}\n"
        ))
        self.assertEqual(self.findings("port-shape"), {
            "root-impl\tsrc/app/core.rs\timpl MuxPort for CoreState",
            "root-impl\tsrc/app/core.rs\timpl UiPort for CoreState",
            "single-method-port\tsrc/mux/port.rs\ttrait Port",
            "single-method-port\tsrc/ui/port.rs\ttrait Port",
        })

    def test_port_shape_qualified_trait_keeps_same_named_impls_distinct(self):
        for context in ("mux", "ui"):
            self.fixture(f"src/{context}/port.rs", "trait Port {}\n")
        self.fixture("src/app/core.rs", (
            "use crate::mux::port::Port;\nimpl Port for CoreState {}\n"
            "impl crate :: ui :: port :: Port<T> for CoreState {}\n"
        ))
        self.assertEqual(self.findings("port-shape"), {
            "root-impl\tsrc/app/core.rs\timpl Port for CoreState",
            "root-impl\tsrc/app/core.rs\timpl crate::ui::port::Port for CoreState",
        })

    def test_port_shape_forward_adapters_require_every_method_to_be_one_call(self):
        self.fixture("src/ui/port.rs", "trait Port { fn relay(&self); fn flush(&self); }\n")
        self.fixture("src/app/adapter.rs", (
            "impl Port for Adapter {\n"
            "    fn relay(&self) { self.target.relay(); }\n"
            "    fn flush(&self) { Target::with::<T>(self.target(), |target| -> Output { target.flush() }) }\n}\n"
        ))
        self.fixture("src/ui/adapter.rs", "impl Port for Outside { fn relay(&self) { self.target.relay() } }\n")
        self.assertEqual(self.findings("port-shape"), {
            "forward-impl\tsrc/app/adapter.rs\timpl Port for Adapter",
        })
        bodies = (
            "let target = self.target(); target.relay()", "match self.target() { target => target.relay() }",
            "if ready { self.target.relay() }", "for target in targets { target.relay(); }",
            "while ready { self.target.relay(); }", "loop { self.target.relay(); }",
            "return self.target.relay()", "self.target.relay()?", "{ self.target.relay() }",
            "self.target.relay(); self.target.flush()", "self.target.relay();;", "self.target",
            "self.count = self.target.relay()", "self.target.relay() + self.target.flush()",
        )
        for body in bodies:
            with self.subTest(body=body):
                self.fixture("src/app/adapter.rs", (
                    "impl Port for Adapter {\n    fn relay(&self) { self.target.relay() }\n"
                    f"    fn flush(&self) {{ {body} }}\n}}\n"
                ))
                self.assertEqual(self.findings("port-shape"), set())

    def test_port_shape_single_method_requires_app_or_root_impl_and_no_associated_items(self):
        self.fixture("src/ui/ports.rs", (
            "trait Port { fn relay(&self); }\n"
            "trait Domain { fn relay(&self); }\n"
            "trait Typed { type Output; fn relay(&self); }\n"
            "trait Constant { const SIZE: usize; fn relay(&self); }\n"
            "trait Multiple { fn relay(&self); fn flush(&self); }\n"
            "trait Empty {}\n"
            "trait DefaultBody { fn relay(&self) { helper(|| { nested() }) } }\n"
        ))
        self.fixture("src/app/adapter.rs", "\n".join(
            f"impl {name} for Adapter {{}}" for name in ("Port", "Typed", "Constant", "Multiple", "Empty", "DefaultBody")
        ))
        self.fixture("src/mux/domain.rs", "impl Domain for DomainModel {}\n")
        self.assertEqual(self.findings("port-shape"), {
            "single-method-port\tsrc/ui/ports.rs\ttrait Port",
            "single-method-port\tsrc/ui/ports.rs\ttrait DefaultBody",
        })

    def test_port_shape_borrow_dyn_fields_exclude_plain_references_and_other_structs(self):
        self.fixture("src/mux/borrow.rs", (
            "struct MuxBorrow<'a> {\n"
            "    pub output: &'a dyn Output, input: &'_ dyn Input,\n"
            "    #[allow(dead_code)] pub(crate) sink: &'a mut dyn Sink,\n"
            "    plain: &'a State, callbacks: Pair<A, B>, callback: fn(A, B),\n"
            "    nested: Option<&'a dyn Output>,\n}\n"
            "struct Ordinary<'a> { output: &'a dyn Output }\n"
        ))
        self.assertEqual(self.findings("port-shape"), {
            f"borrow-dyn\tsrc/mux/borrow.rs\tMuxBorrow::{field}" for field in ("output", "input", "sink")
        })

    def test_port_shape_masks_comments_literals_and_all_test_inputs(self):
        self.fixture("src/ui/port.rs", "trait Port {}\n")
        self.fixture("src/app/core.rs", r'''
// impl Port for CoreState {}
/* impl Port for CoreState {} /* nested */ */
const TEXT: &str = "impl Port for CoreState {}";
const RAW: &str = r##"impl Port for CoreState {}"##;
#[cfg(test)]
#[allow(dead_code)]
mod cases {
    impl Port for CoreState {}
    mod nested { struct TestBorrow<'a> { field: &'a dyn Port } }
}
#[cfg(test)] mod fixture;
impl Port for RoleDriver {}
''')
        for path in ("src/app/core/fixture.rs", "src/app/tests.rs", "src/app/adapter_tests.rs",
                     "src/app/test_support.rs", "src/app/tests/helper.rs", "src/app/test_support/helper.rs"):
            self.fixture(path, "impl Port for CoreState {}\n")
        self.fixture("src/app/fake.rs", "#[cfg(test)] mod tests { trait Fake {} }\nimpl Fake for CoreState {}\n")
        self.assertEqual(self.findings("port-shape"), {
            "root-impl\tsrc/app/core.rs\timpl Port for RoleDriver",
        })

    def test_port_shape_boundary_borrow_and_single_method_are_exempt(self):
        self.fixture("src/emulator/screen_output.rs", "trait ScreenOutput { fn write(&self); }\n")
        self.fixture("src/app/adapter.rs", "impl ScreenOutput for OutputAdapter {}\n")
        self.fixture("src/emulator/borrow.rs", (
            "use crate::emulator::screen_output::ScreenOutput as Output;\n"
            "struct WriterBorrow<'a> {\n"
            "    output: &'a dyn ScreenOutput, alias: &'a mut dyn Output,\n"
            "    qualified: &'_ dyn crate::emulator::screen_output::ScreenOutput, other: &'a dyn Other,\n}\n"
        ))
        with mock.patch.dict(check.BOUNDARY_PORTS, {"ScreenOutput": "terminal boundary"}):
            self.assertEqual(self.findings("port-shape"), {
                "borrow-dyn\tsrc/emulator/borrow.rs\tWriterBorrow::other",
            })

    def test_port_shape_boundaries_never_exempt_root_or_forward_impls(self):
        self.fixture("src/emulator/screen_output.rs", "trait ScreenOutput { fn write(&self); }\n")
        self.fixture("src/app/core.rs", "impl ScreenOutput for CoreState { fn write(&self) { self.tty.write() } }\n")
        self.fixture("src/app/adapter.rs", "impl ScreenOutput for Adapter { fn write(&self) { self.tty.write() } }\n")
        with mock.patch.dict(check.BOUNDARY_PORTS, {"ScreenOutput": "terminal boundary"}):
            self.assertEqual(self.findings("port-shape"), {
                "root-impl\tsrc/app/core.rs\timpl ScreenOutput for CoreState",
                "forward-impl\tsrc/app/adapter.rs\timpl ScreenOutput for Adapter",
            })

    def test_port_shape_unknown_boundary_trait_is_an_error(self):
        self.fixture("src/emulator/port.rs", '// trait Missing {}\nconst TEXT: &str = "trait Missing {}";\n')
        with mock.patch.dict(check.BOUNDARY_PORTS, {"Missing": "not defined"}):
            with self.assertRaisesRegex(ValueError, "unknown boundary-port trait: Missing"):
                self.findings("port-shape")

    def test_port_shape_boundary_existence_includes_test_definitions(self):
        self.fixture("src/emulator/port.rs", "#[cfg(test)] mod tests { trait TestBoundary {} }\n")
        with mock.patch.dict(check.BOUNDARY_PORTS, {"TestBoundary": "test-only boundary"}):
            self.assertEqual(self.findings("port-shape"), set())

    def test_port_shape_unmapped_production_file_is_an_error(self):
        self.fixture("src/unmapped/port.rs", "trait Port {}\nimpl Port for CoreState {}\n")
        with self.assertRaisesRegex(ValueError, "ownership"):
            self.findings("port-shape")

    def test_port_shape_unresolved_crate_reference_is_an_error(self):
        self.fixture("src/app/core.rs", "use crate::unknown::Port as Alias; impl Alias for CoreState {}\n")
        with self.assertRaisesRegex(ValueError, "unresolved crate reference"):
            self.findings("port-shape")

    def test_given_items_with_and_without_docs_when_scanning_then_only_required_gaps_fail(self):
        self.fixture("src/mux/pane.rs", (
            "/// Documented.\n#[derive(Clone)]\npub struct Pane;\n"
            "struct Bare;\n"
            "impl Pane {\n"
            "    /// Documented accessor.\n    pub(crate) fn id(&self) -> u32 { 1 }\n"
            "    pub(crate) fn key(&self) -> u32 { 2 }\n"
            "    fn short(&self) {}\n"
            "    fn long(&self) {\n        let a = 1;\n        let b = 2;\n        let c = 3;\n        let _ = (a, b, c);\n    }\n"
            "}\n"
            "/// Contract.\npub trait Port {\n    fn effect(&self);\n    /// Documented.\n    fn other(&self);\n}\n"
            "impl Port for Pane {\n    fn effect(&self) {}\n    fn other(&self) {}\n}\n"
            "#[cfg(test)]\nmod tests {\n    pub fn helper() {}\n}\n"
        ))
        self.assertEqual(self.findings("doc-gap"), {
            "src/mux/pane.rs\tstruct Bare",
            "src/mux/pane.rs\tfn Pane::key",
            "src/mux/pane.rs\tfn Pane::long",
            "src/mux/pane.rs\tfn Port::effect",
        })

    def test_given_long_or_deep_functions_when_ratcheting_then_recorded_ones_may_only_shrink(self):
        nested = "fn deep() {\n" + "".join("    " * i + "{\n" for i in range(1, 6)) \
            + "".join("    " * i + "}\n" for i in range(5, 0, -1)) + "}\n"
        commented = "fn signposted() {\n" + "    // Step: explain why.\n\n    let _ = 0;\n" * 40 + "}\n"
        self.fixture("src/mux/shape.rs", nested + "fn long() {\n" + "    let _ = 0;\n" * 80 + "}\nfn small() {}\n"
                     + commented)
        found = self.findings("fn-complexity")
        self.assertEqual(found, {"src/mux/shape.rs\tfn deep\t12\t5", "src/mux/shape.rs\tfn long\t82\t0"})
        grown = {"src/mux/shape.rs\tfn deep\t12\t5", "src/mux/shape.rs\tfn long\t90\t0"}
        self.assertEqual(check.ratchet("fn-complexity", grown, found),
                         ({"src/mux/shape.rs\tfn long\t90\t0"}, {"src/mux/shape.rs\tfn long\t82\t0"}))
        shrunk = {"src/mux/shape.rs\tfn deep\t12\t5"}
        self.assertEqual(check.ratchet("fn-complexity", shrunk, found),
                         (set(), {"src/mux/shape.rs\tfn long\t82\t0"}))

    def test_given_an_expired_deadline_when_scanning_then_both_rules_report_timeout(self):
        self.fixture("src/kernel/geometry.rs")
        for scan in (check.scan_layer_deps, check.scan_foreign_impl, check.scan_impl_placement,
                     check.scan_doc_gap, check.scan_fn_complexity, check.scan_port_shape):
            with self.subTest(scan=scan.__name__), self.assertRaises(TimeoutError):
                scan(self.root, time.monotonic() - 1)


class RunnerTests(unittest.TestCase):
    def setUp(self):
        boundaries = mock.patch.object(check, "BOUNDARY_PORTS", {})
        boundaries.start()
        self.addCleanup(boundaries.stop)
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        self.work = tempfile.TemporaryDirectory(prefix="soma-source-unit-", dir=TMP_ROOT)
        self.addCleanup(self.work.cleanup)
        self.root = Path(self.work.name)
        (self.root / "src").mkdir()
        self.source = self.root / "runner"
        (self.source / "known").mkdir(parents=True)
        self.patch = mock.patch.object(check, "SOURCE", self.source)
        self.patch.start()
        self.addCleanup(self.patch.stop)

    def test_hygiene_rules_reach_standalone_crates(self):
        """A violation that exists only in a crate under `crates/` fails each hygiene rule (runtime-extraction R1)."""
        real = Path(check.__file__).resolve().parent
        for script in real.glob("*.py"):
            (self.source / script.name).symlink_to(script)
        violations = {
            "cfg-test-on-mod-only": "#[cfg(test)]\nfn helper() {}\n",
            "unsafe-allowlist": "fn f() { unsafe { g() } }\n",
            "no-for-test-names": "fn helper_for_test() {}\n",
            "inline-unit-tests": "#[cfg(test)]\nmod cases;\n",
            "doc-gap": "pub fn undocumented() {}\n",
        }
        crate = self.root / "crates/x/src/lib.rs"
        crate.parent.mkdir(parents=True)
        for rule, text in violations.items():
            with self.subTest(rule=rule):
                crate.write_text(text, encoding="utf-8")
                (self.source / f"known/{rule}.txt").write_text("", encoding="utf-8")
                run = self.root / f"evidence-{rule}"
                run.mkdir()
                status, *_ = check.check_rule(self.root, run, rule, time.monotonic() + 60)
                self.assertEqual(status, "FAIL", (run / f"{rule}.log").read_text())
        crate.write_text("mod item;\nmod other;\nmod nested;\n", encoding="utf-8")
        (crate.parent / "item.rs").write_text("/// Doc.\npub struct Item;\n", encoding="utf-8")
        (crate.parent / "other.rs").write_text("impl Item {}\n", encoding="utf-8")
        (crate.parent / "nested").mkdir()
        (crate.parent / "nested/mod.rs").write_text("", encoding="utf-8")
        for rule in ("impl-placement", "single-mod-dir"):
            with self.subTest(rule=rule):
                (self.source / f"known/{rule}.txt").write_text("", encoding="utf-8")
                run = self.root / f"evidence-{rule}"
                run.mkdir()
                status, *_ = check.check_rule(self.root, run, rule, time.monotonic() + 60)
                self.assertEqual(status, "FAIL", (run / f"{rule}.log").read_text())

    def test_test_only_crates_are_test_code_for_every_rule(self):
        """The test harness is test code throughout: production rules skip it and its `unsafe` counts as test code."""
        real = Path(check.__file__).resolve().parent
        for script in real.glob("*.py"):
            (self.source / script.name).symlink_to(script)
        self.fixture_file("crates/soma-test-harness/src/lib.rs", "pub fn undocumented() {\n    unsafe { g() }\n}\n")
        known = {"doc-gap": "", "doc-examples": "", "fn-complexity": "",
                 "unsafe-allowlist": "test\tcrates/soma-test-harness/src/lib.rs\t1\n"}
        for rule, entries in known.items():
            with self.subTest(rule=rule):
                (self.source / f"known/{rule}.txt").write_text(entries, encoding="utf-8")
                run = self.root / f"evidence-{rule}"
                run.mkdir()
                status, *_ = check.check_rule(self.root, run, rule, time.monotonic() + 60)
                self.assertEqual(status, "PASS", (run / f"{rule}.log").read_text())

    def test_fixture_gates_are_test_code_like_cfg_test(self):
        """A `test-support` fixture gate hides what it gates like `cfg(test)`; a production cfg mentioning test does not."""
        scanner = Path(check.__file__).resolve().parent / "cfg-test-scan.py"
        self.fixture_file("src/a/mod.rs", (
            '#[cfg(any(test, feature = "test-support"))]\npub mod test_support;\n'
            '#[cfg(any(test, feature = "test-support"))]\npub mod inline {\n    #[cfg(test)]\n    fn hidden() {}\n}\n'
            '#[cfg(all(probe, any(test, feature = "test-support")))]\npub(crate) use x::fixture;\n'
            '#[cfg(any(test, feature = "test-support"))]\nfn fixture_item() {}\n'
            '#[cfg(not(test))]\nfn production() {}\n'
        ))
        self.fixture_file("src/a/test_support.rs", "#[cfg(test)]\nfn inside_fixture_file() {}\n")
        output = subprocess.run(["python3", "-B", str(scanner), str(self.root), "src"], check=True,
                                capture_output=True, text=True, timeout=30).stdout
        rows = [line.split("\t") for line in output.splitlines()]
        self.assertEqual([(row[2], row[3]) for row in rows], [
            ("module", "pub mod test_support;"),
            ("module", "pub mod inline {"),
            ("item", "pub(crate) use x::fixture;"),
            ("item", "fn fixture_item() {}"),
        ])

    def test_impl_placement_resolves_names_per_source_tree(self):
        """A crate's impl of its own type is not judged against a homonym in another tree."""
        self.fixture_file("crates/x/src/lib.rs", "/// Doc.\npub struct Item;\nimpl Item {}\n")
        self.fixture_file("src/app/item.rs", "/// Doc.\npub struct Item;\n")
        self.fixture_file("src/app/other.rs", "impl Item {}\n")
        self.assertEqual(check.scan_impl_placement(self.root, time.monotonic() + 5), "src/app/other.rs:1: impl Item\n")

    def fixture_file(self, path, text):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def run_rule(self, output=b"", returncode=0, known="", stderr=b"", error=None):
        (self.source / "known/dead-fns.txt").write_text(known)
        run = self.root / "evidence"
        run.mkdir()
        completed = subprocess.CompletedProcess(["scanner"], returncode, output, stderr)
        with mock.patch.object(check.subprocess, "run", return_value=completed, side_effect=error) as scan:
            result = check.check_rule(self.root, run, "dead-fns", time.monotonic() + 115)
        self.assertLessEqual(scan.call_args.kwargs["timeout"], 60)
        self.assertEqual(scan.call_args.kwargs["cwd"], self.root)
        return result, run

    def test_rule_fail_writes_new_and_raw_log(self):
        result, run = self.run_rule(b"src/a.rs:12 helper\n", stderr=b"TRACE done\n")
        self.assertEqual(result, ("FAIL", 1, 1, 0))
        self.assertEqual((run / "dead-fns.new").read_text(), "src/a.rs\thelper\n")
        self.assertEqual((run / "dead-fns.found").read_bytes(), (run / "dead-fns.new").read_bytes())
        self.assertEqual((run / "dead-fns.log").read_bytes(), b"src/a.rs:12 helper\nTRACE done\n")

    def test_rule_stale_passes_and_is_reported_in_log(self):
        result, run = self.run_rule(known="# reason\nsrc/a.rs\thelper\n")
        self.assertEqual(result, ("PASS", 0, 0, 1))
        self.assertIn("STALE", (run / "dead-fns.log").read_text())
        self.assertFalse((run / "dead-fns.new").exists())

    def test_scanner_crash_is_error(self):
        result, run = self.run_rule(returncode=1, stderr=b"Traceback (most recent call last):\n")
        self.assertEqual(result, ("ERROR", 0, 0, 0))
        self.assertIn("scanner exit 1", (run / "dead-fns.log").read_text())

    def test_scanner_timeout_preserves_partial_output(self):
        error = subprocess.TimeoutExpired(["scanner"], 60, output=b"partial\n", stderr=b"trace\n")
        result, run = self.run_rule(error=error)
        self.assertEqual(result, ("ERROR", 0, 0, 0))
        self.assertIn("partial\ntrace\n", (run / "dead-fns.log").read_text())

    def test_missing_typos_is_error_not_a_clean_scan(self):
        with mock.patch.object(check.shutil, "which", return_value=None), \
                mock.patch.object(check.Path, "home", return_value=self.root):
            with self.assertRaisesRegex(FileNotFoundError, "typos missing"):
                check.scanner_command("typos")

    def test_run_root_is_fresh_absolute_and_contained(self):
        run = check.new_run(self.root, None)
        self.assertRegex(run.name, r"^soma-source-[a-f0-9]{8}$")
        self.assertEqual(run.parent, self.root / "_ref/tmp")
        for requested in (str(run), "relative", str(self.root / "outside")):
            with self.subTest(requested=requested), self.assertRaises(ValueError):
                check.new_run(self.root, requested)
        nested = run / "child"
        self.assertEqual(check.new_run(self.root, str(nested)), nested)
        link = run / "escape"
        link.symlink_to(self.root, target_is_directory=True)
        with self.assertRaises(ValueError):
            check.new_run(self.root, str(link / "child"))

    def test_builtin_rules_read_only_the_fixture(self):
        fixture = self.root / "src/a.rs"
        fixture.write_text('#[path = "x.rs"]\nfn foo_for_test() {}\nfn _for_test() {}\n')
        deadline = time.monotonic() + 5
        self.assertEqual(check.normalize("no-for-test-names", check.scan_source(
            self.root, "no-for-test-names", deadline
        )), {"src/a.rs\tfoo_for_test", "src/a.rs\t_for_test"})
        self.assertEqual(check.normalize("path-attributes", check.scan_source(
            self.root, "path-attributes", deadline
        )), {'src/a.rs\t#[path = "x.rs"]'})

    def inline_scan(self, text):
        (self.root / "src/a.rs").write_text(text, encoding="utf-8")
        return check.scan_inline_unit_tests(self.root, time.monotonic() + 5)

    def test_inline_external_test_modules_are_findings(self):
        output = self.inline_scan(
            "#[cfg(test)]\nmod tests;\n"
            "#[allow(dead_code)]\n#[cfg(test)]\n#[allow(unused_imports)]\npub(crate) mod cases;\n"
            "#[cfg(test)] pub mod test_support_cases;\n"
        )
        self.assertEqual(check.normalize("inline-unit-tests", output), {
            "src/a.rs\texternal-mod\ttests", "src/a.rs\texternal-mod\tcases",
            "src/a.rs\texternal-mod\ttest_support_cases",
        })
        self.assertIn("src/a.rs:2: external-mod\ttests\n", output)
        self.assertIn("src/a.rs:6: external-mod\tcases\n", output)

    def test_inline_external_test_support_is_allowed(self):
        self.assertEqual(self.inline_scan(
            "#[cfg(test)]\n#[allow(dead_code)]\npub(crate) mod test_support;\n"
        ), "")

    def test_inline_test_modules_are_allowed(self):
        self.assertEqual(self.inline_scan(
            "#[cfg(test)]\nmod tests { #[test] fn case() { assert!(true); } }\n"
        ), "")

    def test_inline_production_modules_are_allowed(self):
        self.assertEqual(self.inline_scan("mod foo;\npub(crate) mod tests;\n"), "")

    def test_inline_include_in_nested_test_module_is_a_finding(self):
        output = self.inline_scan(
            "#[cfg(test)]\n#[allow(dead_code)]\nmod tests {\n"
            "    mod fixture { include!(concat!(env!(\"ROOT\"), \"/cases.rs\")); }\n"
            "    #[cfg(test)] mod nested { include!(\"other.rs\"); }\n"
            "}\n"
        )
        self.assertEqual(check.normalize("inline-unit-tests", output), {
            'src/a.rs\tinclude\tinclude!(concat!(env!("ROOT"), "/cases.rs"))',
            'src/a.rs\tinclude\tinclude!("other.rs")',
        })
        self.assertEqual(len(output.splitlines()), 2)
        self.assertIn('src/a.rs:4: include\tinclude!(concat!(env!("ROOT"), "/cases.rs"))\n', output)

    def test_inline_include_outside_tests_is_allowed(self):
        self.assertEqual(self.inline_scan(
            'include!("production.rs");\nmod ordinary { include!("ordinary.rs"); }\n'
            '#[cfg(test)] mod tests { const DATA: &str = include_str!("fixture.txt"); }\n'
            'fn f() { include!("after.rs"); }\n'
        ), "")

    def test_inline_comments_and_literals_are_ignored(self):
        self.assertEqual(self.inline_scan('''
// #[cfg(test)] mod tests;
/* #[cfg(test)] mod cases; /* nested */ */
const TEXT: &str = "#[cfg(test)] mod tests;";
const RAW: &str = r##"#[cfg(test)] mod tests { include!("fake.rs"); }"##;
#[cfg(test)] /* attribute gap */ mod tests {
    // include!("comment.rs");
    /* include!("block.rs"); /* nested } */ */
    const TEXT: &str = "include!(\\\"string.rs\\\"); }";
    const RAW: &[u8] = br#"include!("raw.rs"); }"#;
}
'''), "")

    def test_inline_include_identity_survives_line_moves(self):
        text = '#[cfg(test)] mod tests { include!("cases.rs"); }\n'
        first = check.normalize("inline-unit-tests", self.inline_scan(text))
        moved = check.normalize("inline-unit-tests", self.inline_scan("\n\n" + text))
        self.assertEqual(first, moved)
        self.assertEqual(first, {'src/a.rs\tinclude\tinclude!("cases.rs")'})

    def test_inline_rule_is_registered_and_ratchets(self):
        self.assertIn("inline-unit-tests", check.RULES)
        (self.source / "known/inline-unit-tests.txt").write_text(
            '# reviewed fixture\nsrc/a.rs\tinclude\tinclude!("existing.rs")\n', encoding="utf-8"
        )
        (self.root / "src/a.rs").write_text(
            '#[cfg(test)] mod tests { include!("existing.rs"); include!("new.rs"); }\n', encoding="utf-8"
        )
        run = self.root / "evidence"
        run.mkdir()
        self.assertEqual(check.check_rule(
            self.root, run, "inline-unit-tests", time.monotonic() + 5
        ), ("FAIL", 2, 1, 0))
        self.assertEqual((run / "inline-unit-tests.new").read_text(),
                         'src/a.rs\tinclude\tinclude!("new.rs")\n')
        (self.root / "src/a.rs").write_text("#[cfg(test)] mod tests {}\n", encoding="utf-8")
        self.assertEqual(check.check_rule(
            self.root, run, "inline-unit-tests", time.monotonic() + 5
        ), ("PASS", 0, 0, 1))
        self.assertIn("STALE", (run / "inline-unit-tests.log").read_text())

    def test_inline_expired_deadline_is_an_error(self):
        (self.root / "src/a.rs").write_text("#[cfg(test)] mod tests;\n", encoding="utf-8")
        with self.assertRaises(TimeoutError):
            check.scan_inline_unit_tests(self.root, time.monotonic() - 1)

    def result_scan(self, text):
        (self.root / "src/a.rs").write_text(text, encoding="utf-8")
        return check.scan_bare_std_result(self.root, time.monotonic() + 5)

    def test_bare_result_two_arg_types_and_nested_function_returns(self):
        cases = (
            "Result<A, B>", "Result < Vec<(A, B)>, E >", "field:Result<A, B>",
            "Result<fn(A, B) -> Result<C>, E>", "Result<Box<dyn Fn(A) -> Result<C>>, E>",
            "Result<[fn(A, B) -> C; N], E>", "Result<fn() -> fn() -> C, E>",
            "Result<Array<{ match N { 0 => 1, _ => 2 } }>, E>", "Result<A,>",
        )
        for text in cases:
            with self.subTest(text=text):
                self.assertEqual(check.normalize("bare-std-result", self.result_scan(text)), {
                    "src/a.rs\ttwo-arg\t#1",
                })
        self.assertEqual(check.normalize("bare-std-result", self.result_scan(
            "Result<fn(A) -> Result<B, C>, E>"
        )), {"src/a.rs\ttwo-arg\t#1", "src/a.rs\ttwo-arg\t#2"})

    def test_bare_result_std_imports_expand_brace_groups(self):
        cases = (
            "use std::io::Result;", "use std::fmt::Result;", "use std::result::Result;",
            "use core::result::Result;", "use std::io::{self, Result};",
            "pub(crate) use ::std :: io :: {self, Result,};",
            "use {crate::kernel::error::Error, core::result::{Result}};",
            "use std::{io::{self, Error, Result}, fmt::{self}, result::{self}};",
            "use std::result::Result::{self};",
        )
        for text in cases:
            with self.subTest(text=text):
                self.assertEqual(check.normalize("bare-std-result", self.result_scan(text)), {
                    "src/a.rs\tstd-import\t#1",
                })
        self.assertEqual(check.normalize("bare-std-result", self.result_scan(
            "use std::{io::{Result}, fmt::Result, result::{Result}};"
        )), {f"src/a.rs\tstd-import\t#{number}" for number in (1, 2, 3)})

    def test_bare_result_renamed_imports_are_findings(self):
        cases = (
            "use crate::kernel::error::Result as LayoutParseResult;",
            "use crate::kernel::error::{MuxError, Result as LayoutParseResult};",
            "use crate::{kernel::{error::{Result as LocalResult}}};",
            "use std::result::{Result as StdResult};", "use core::result::Result as Result;",
            "use other::Result as r#type;",
        )
        for text in cases:
            with self.subTest(text=text):
                self.assertEqual(check.normalize("bare-std-result", self.result_scan(text)), {
                    "src/a.rs\trename\t#1",
                })

    def test_bare_result_allowed_types_and_imports(self):
        cases = (
            "std::result::Result<T, E>", "io::Result<T>", "fmt::Result",
            "use crate::kernel::error::Result; fn f() -> Result<T> {}",
            "use crate::kernel::error::{MuxError, Result};",
            "Result<T>", "Result<Vec<(A, B)>>", "Result<(A, B)>", "Result<[Pair<A, B>; N]>",
            "Result<fn(A, B) -> Result<C>>", "Fn(A, B) -> Result<C>",
            "Result<Array<{ match N { 0 => 1, _ => 2 } }>>",
            "x::Result<A, B>", "x :: /* gap */ Result < A, B >", "MyResult<A, B>",
            "use std::io::{self};", "use std::{io, fmt, result::{self}};",
            "use std::result::Result::{Ok, Err};", "use std::result::Result as _;",
            "use std::io as Result;", "use other::MyResult as LocalResult;",
            "fn f() { value as Result<A>; }",
        )
        for text in cases:
            with self.subTest(text=text):
                self.assertEqual(self.result_scan(text), "")

    def test_bare_result_comments_and_literals_are_ignored(self):
        self.assertEqual(self.result_scan(r'''
// Result<A, B>; use std::io::Result;
/// Result<A, B>; use std::fmt::Result;
//! Result<A, B>; use crate::kernel::error::Result as Alias;
/* Result<A, B>; /* use core::result::Result; */ */
const TEXT: &str = "Result<A, B>; use std::io::Result; \"Result<C, D>\"";
const RAW: &str = r##"Result<A, B>; use std::result::Result as Alias; "#"##;
const BYTES: &[u8] = br#"Result<A, B>; use core::result::Result;"#;
const C_TEXT: &CStr = c"Result<A, B>; use std::fmt::Result;";
const RAW_C: &CStr = cr#"Result<A, B>; use std::fmt::Result;"#;
const C: char = '>'; const B: u8 = b','; const QUOTE: char = '\'';
type Allowed = Result<Array<{ ('>', ',', "Result<A, B>") }>>;
'''), "")
        self.assertEqual(check.normalize("bare-std-result", self.result_scan(
            "Result/* comment */<A, B>; use std::io::{/* comment */ Result};"
        )), {"src/a.rs\ttwo-arg\t#1", "src/a.rs\tstd-import\t#1"})

    def test_bare_result_test_module_bodies_are_checked(self):
        self.assertEqual(check.normalize("bare-std-result", self.result_scan(
            "#[cfg(test)]\nmod tests {\n"
            "    use std::io::Result;\n"
            "    use crate::kernel::error::{Result as Alias};\n"
            "    fn f() -> Result<A, B> {}\n}\n"
        )), {"src/a.rs\tstd-import\t#1", "src/a.rs\trename\t#1", "src/a.rs\ttwo-arg\t#1"})

    def test_bare_result_scope_excludes_only_frozen_parser_fixtures(self):
        included = (
            "src/a.rs", "src/tests.rs", "src/test_support/helper.rs", "tests/integration.rs",
            "build.rs", "benches/main.rs", "benches/parser/nested/bench.rs",
            "benches/parser/fixtures_copy/bench.rs",
        )
        excluded = (
            "benches/parser/fixtures/old.rs", "benches/parser/fixtures/nested/old.rs",
            "tests/support/helper.rs", "unrelated.rs",
        )
        for relative in (*reversed(included), *excluded):
            path = self.root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("Result<A, B>\n", encoding="utf-8")
        output = check.scan_bare_std_result(self.root, time.monotonic() + 5)
        self.assertEqual(check.normalize("bare-std-result", output), {
            f"{path}\ttwo-arg\t#1" for path in included
        })
        self.assertEqual([row.split(":", 1)[0] for row in output.splitlines()], sorted(included))

    def test_bare_result_identity_counts_each_file_and_kind_without_line_numbers(self):
        text = (
            "use std::io::Result; use other::Result as Alias;\n"
            "Result<A, B>; Result<A, B>;\n"
        )
        first = check.normalize("bare-std-result", self.result_scan(text))
        self.assertEqual(first, {
            "src/a.rs\tstd-import\t#1", "src/a.rs\trename\t#1",
            "src/a.rs\ttwo-arg\t#1", "src/a.rs\ttwo-arg\t#2",
        })
        self.assertEqual(first, check.normalize("bare-std-result", self.result_scan("\n\n" + text)))
        (self.root / "src/b.rs").write_text(text, encoding="utf-8")
        self.assertEqual(check.normalize("bare-std-result", self.result_scan(text)),
                         first | {row.replace("src/a.rs", "src/b.rs") for row in first})

    def test_bare_result_rule_is_registered_and_ratchets(self):
        self.assertIn("bare-std-result", check.RULES)
        (self.source / "known/bare-std-result.txt").write_text("# No exceptions.\n", encoding="utf-8")
        self.result_scan("Result<A, B>\n")
        run = self.root / "evidence"
        run.mkdir()
        self.assertEqual(check.check_rule(
            self.root, run, "bare-std-result", time.monotonic() + 5
        ), ("FAIL", 1, 1, 0))
        self.assertEqual((run / "bare-std-result.found").read_text(), "src/a.rs\ttwo-arg\t#1\n")
        self.assertEqual((run / "bare-std-result.new").read_bytes(), (run / "bare-std-result.found").read_bytes())
        self.assertEqual((run / "bare-std-result.log").read_text(), "src/a.rs:1: two-arg\t#1\n")
        self.result_scan("std::result::Result<A, B>\n")
        self.assertEqual(check.check_rule(
            self.root, run, "bare-std-result", time.monotonic() + 5
        ), ("PASS", 0, 0, 0))

    def test_bare_result_runner_caps_the_scanner_deadline_at_sixty_seconds(self):
        (self.source / "known/bare-std-result.txt").write_text("", encoding="utf-8")
        run = self.root / "evidence"
        run.mkdir()
        with mock.patch.object(check, "scan_bare_std_result", return_value="") as scan:
            started = time.monotonic()
            self.assertEqual(check.check_rule(
                self.root, run, "bare-std-result", started + 115
            ), ("PASS", 0, 0, 0))
        self.assertLessEqual(scan.call_args.args[1] - started, 60.1)

    def test_bare_result_expired_deadline_is_an_error(self):
        self.result_scan("Result<A, B>\n")
        with self.assertRaises(TimeoutError):
            check.scan_bare_std_result(self.root, time.monotonic() - 1)
        (self.source / "known/bare-std-result.txt").write_text("", encoding="utf-8")
        run = self.root / "evidence"
        run.mkdir()
        self.assertEqual(check.check_rule(
            self.root, run, "bare-std-result", time.monotonic() - 1
        ), ("ERROR", 0, 0, 0))
        self.assertIn("deadline exceeded", (run / "bare-std-result.log").read_text())

    def single_mod_scan(self, *paths):
        for relative in paths:
            path = self.root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("", encoding="utf-8")
        return check.scan_single_mod_dir(self.root, time.monotonic() + 5)

    def test_single_mod_dir_reports_nested_directories_in_sorted_order(self):
        directories = ("src/client/a", "src/client/z", "src/control/nested/deeper")
        output = self.single_mod_scan(
            *(f"{directory}/mod.rs" for directory in reversed(directories)),
            "src/client/a/AGENTS.md", "src/client/a/fixture.txt", "tests/example/mod.rs",
        )
        self.assertEqual(output, "".join(f"{directory}\tsingle-mod\n" for directory in directories))

    def test_single_mod_dir_exempts_top_level_context_directories(self):
        self.assertEqual(self.single_mod_scan("src/buffer/mod.rs", "src/example/mod.rs"), "")

    def test_single_mod_dir_allows_another_rust_file(self):
        self.assertEqual(self.single_mod_scan("src/client/input/mod.rs", "src/client/input/keys.rs"), "")

    def test_single_mod_dir_allows_even_an_empty_subdirectory(self):
        (self.root / "src/client/input/assets").mkdir(parents=True)
        self.assertEqual(self.single_mod_scan("src/client/input/mod.rs"), "")

    def test_single_mod_dir_requires_mod_rs(self):
        self.assertEqual(self.single_mod_scan("src/client/foo/foo.rs"), "")

    def crate_manifest_scan(self, crates, allowed=None, extra_packages=()):
        """crates: context -> (dependencies, crate-root imports), as `cargo metadata` would report them.

        A dependency is a context name (a normal `soma-<ctx>` dependency) or a metadata record overriding one; an
        import is a context name (`use soma_<ctx>::<ctx>;`) or a whole `use` path.
        """
        packages = list(extra_packages)
        for context, (declared, imported) in crates.items():
            directory = self.root / "src" / context
            directory.mkdir(parents=True, exist_ok=True)
            imports = "".join(f"use {name};\n" if "::" in name else f"use soma_{name}::{name};\n" for name in imported)
            (directory / "lib.rs").write_text(
                f"use soma_platform::log_debug;\n{imports}\n#[path = \"mod.rs\"]\npub mod {context};\n", encoding="utf-8"
            )
            dependencies = [{"name": "bstr", "rename": None, "kind": None, "target": None, "optional": False}]
            for dependency in declared:
                record = {"name": f"soma-{dependency.replace('_', '-')}"} if isinstance(dependency, str) else dependency
                dependencies.append({"rename": None, "kind": None, "target": None, "optional": False, **record})
            packages.append({"name": f"soma-{context.replace('_', '-')}", "manifest_path": str(directory / "Cargo.toml"),
                             "dependencies": dependencies})
        if allowed is None:
            allowed = {"tty": set(), "kernel": {"tty"}, "mux": {"kernel", "tty"}}
        with (mock.patch.object(check, "ALLOWED_DEPS", allowed),
              mock.patch.object(check, "cargo_metadata", return_value={"packages": packages})):
            return check.scan_crate_manifest(self.root)

    def test_crate_manifest_accepts_matching_declarations_and_imports(self):
        self.assertEqual(self.crate_manifest_scan({
            "tty": ((), ()), "kernel": (("tty",), ("tty",)), "mux": (("kernel",), ("kernel",)),
        }), "")

    def test_crate_manifest_reports_edges_outside_the_matrix_and_import_mismatches(self):
        output = self.crate_manifest_scan({
            "tty": (("kernel",), ("kernel",)),
            "kernel": (("tty",), ()),
            "mux": (("kernel",), ("kernel", "tty")),
        })
        self.assertEqual(output, "kernel\timport-mismatch\ttty\nmux\timport-mismatch\ttty\ntty\tmanifest-edge\tkernel\n")

    def test_crate_manifest_accepts_a_dependency_used_only_through_its_macros(self):
        output = self.crate_manifest_scan({
            "kernel": ((), ()),
            "resource_probe": (("kernel",), ("soma_kernel::{fatal, log_debug}",)),
            "mux": (("kernel",), ()),
        }, allowed={"kernel": set(), "resource_probe": {"kernel"}, "mux": {"kernel"}})
        # Declared and never used at the root is still reported.
        self.assertEqual(output, "mux\timport-mismatch\tkernel\n")

    def test_crate_manifest_missing_crate_root_raises(self):
        package = {"name": "soma-tty", "manifest_path": str(self.root / "src/tty/Cargo.toml"), "dependencies": []}
        with (mock.patch.object(check, "ALLOWED_DEPS", {"tty": set()}),
              mock.patch.object(check, "cargo_metadata", return_value={"packages": [package]}),
              self.assertRaises(FileNotFoundError)):
            check.scan_crate_manifest(self.root)

    def test_crate_manifest_counts_every_dependency_table_and_resolves_renames(self):
        output = self.crate_manifest_scan({
            "tty": (({"name": "soma-kernel", "kind": "build"},), ()),
            "kernel": (({"name": "soma-tty", "rename": "plain"},), ("plain::tty",)),
            "mux": (("kernel", {"name": "soma-ui", "kind": "dev"}, {"name": "soma-app", "target": "cfg(unix)"}),
                    ("kernel",)),
        })
        self.assertEqual(output, "mux\timport-mismatch\tapp\nmux\tmanifest-edge\tapp\nmux\tmanifest-edge\tui\n"
                                 "tty\tmanifest-edge\tkernel\n")

    def test_crate_manifest_rejects_members_outside_the_policy(self):
        stray = {"name": "soma-stray", "manifest_path": str(self.root / "src/stray/Cargo.toml"), "dependencies": []}
        with self.assertRaisesRegex(ValueError, "outside the dependency policy"):
            self.crate_manifest_scan({"tty": ((), ())}, allowed={"tty": set()}, extra_packages=[stray])
        with self.assertRaisesRegex(ValueError, "without a workspace member"):
            self.crate_manifest_scan({"tty": ((), ())}, allowed={"tty": set(), "kernel": set()})

    def field_privacy_scan(self, source, pod_lines=""):
        path = self.root / "src/mux/item.rs"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(source, encoding="utf-8")
        pod = self.root / "pod-structs.txt"
        pod.write_text("# fixture\n" + pod_lines, encoding="utf-8")
        with mock.patch.object(check, "SOURCE", self.root):
            return check.scan_field_privacy(self.root, time.monotonic() + 5)

    def test_field_privacy_reports_any_visible_field_outside_the_pod_list(self):
        output = self.field_privacy_scan(
            "struct Private { a: u32, b: Vec<(u8, u8)> }\n"
            "pub(crate) struct Crate { pub(crate) a: u32 }\n"
            "struct Super { b: u8, pub(super) c: HashMap<u8, (u8, u8)> }\n"
            "struct Tuple(pub(crate) u32);\n"
            "struct Plain(u32, Vec<u8>);\n"
            "struct Unit;\n"
            "// struct Comment { pub a: u8 }\n"
        )
        self.assertEqual(output, "src/mux/item.rs\tCrate\tfield-not-private\nsrc/mux/item.rs\tSuper\tfield-not-private\n"
                                 "src/mux/item.rs\tTuple\tfield-not-private\n")

    def test_field_privacy_requires_plain_pub_on_listed_pod_structs(self):
        output = self.field_privacy_scan(
            "struct Size { pub width: u32, pub height: u32 }\nstruct Point { pub x: i32, pub(crate) y: i32 }\n",
            "src/mux/item.rs\tSize\tR3\nsrc/mux/item.rs\tPoint\tR3\n",
        )
        self.assertEqual(output, "src/mux/item.rs\tPoint\tpod-field-not-pub\n")

    def test_field_privacy_listed_struct_that_vanished_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "not found"):
            self.field_privacy_scan("struct Size { width: u32 }\n", "src/mux/item.rs\tGone\tR3\n")

    def test_crate_manifest_reports_the_protocol_crate_outside_its_users_in_any_table(self):
        protocol = {"name": "soma-tmux-ipc", "manifest_path": str(self.root / "crates/soma-tmux-ipc/Cargo.toml"),
                    "dependencies": [{"name": "signal-hook-registry", "rename": None, "kind": None, "target": None}]}
        output = self.crate_manifest_scan({
            "client": (({"name": "soma-tmux-ipc"},), ()),
            "mux": (({"name": "soma-tmux-ipc", "kind": "dev"},), ()),
            "kernel": (({"name": "soma-tmux-ipc", "target": "cfg(unix)"},), ()),
            "tty": (({"name": "soma-tmux-ipc", "rename": "wire"},), ()),
        }, allowed={"client": set(), "mux": set(), "kernel": set(), "tty": set()}, extra_packages=[protocol])
        self.assertEqual(output, "kernel\tmanifest-edge\tsoma_tmux_ipc\nmux\tmanifest-edge\tsoma_tmux_ipc\n"
                                 "soma_tmux_ipc\tmanifest-edge\tsignal_hook_registry\n"
                                 "tty\tmanifest-edge\tsoma_tmux_ipc\n")

    def test_crate_manifest_keeps_the_test_harness_out_of_every_build(self):
        """Any member's tests may use the harness; a dependency that a build could reach is reported."""
        def member(name, optional, features):
            return {"name": name, "manifest_path": str(self.root / name / "Cargo.toml"), "features": features,
                    "dependencies": [{"name": "soma-test-harness", "rename": None, "kind": None, "target": None,
                                      "optional": optional}]}
        # A whole-tree package may reach it as a dev-dependency.
        unit = member("soma-reach", False, {})
        unit["dependencies"][0]["kind"] = "dev"
        output = self.crate_manifest_scan({
            "tty": (({"name": "soma-test-harness", "kind": "dev"},), ()),
            "mux": (({"name": "soma-test-harness"},), ()),
        }, allowed={"tty": set(), "mux": set()}, extra_packages=[
            unit,
            member("soma", False, {}),
            # Only its own `test-support` feature enables it: other crates' tests reach it through that fixture.
            member("soma-runtime", True, {"test-support": ["soma-slots/test-support", "dep:soma-test-harness"]}),
            # Without `dep:` Cargo also adds an implicit feature named after the dependency: a second way in.
            member("soma-slots", True, {"soma-test-harness": ["dep:soma-test-harness"],
                                        "test-support": ["soma-test-harness"]}),
            # Naming one of its features enables the dependency too.
            member("soma-text", True, {"test-support": ["dep:soma-test-harness"], "extra": ["soma-test-harness/x"]}),
        ])
        self.assertEqual(output, "mux\tharness-edge\tsoma_test_harness\nsoma\tharness-edge\tsoma_test_harness\n"
                                 "soma_slots\tharness-edge\tsoma_test_harness\nsoma_text\tharness-edge\tsoma_test_harness\n")

    def test_crate_manifest_limits_the_slots_crate_to_kernel_and_runtime(self):
        slots = {"name": "soma-slots", "manifest_path": str(self.root / "crates/soma-slots/Cargo.toml"),
                 "dependencies": [{"name": "soma-kernel", "rename": None, "kind": None, "target": None}]}
        # The standalone runtime may depend on `soma-slots` and its external crates, never on a context.
        runtime = {"name": "soma-runtime", "manifest_path": str(self.root / "crates/soma-runtime/Cargo.toml"),
                   "dependencies": [{"name": name, "rename": None, "kind": None, "target": None}
                                    for name in ("soma-slots", "tokio", "soma-kernel")]}
        output = self.crate_manifest_scan({
            "kernel": (({"name": "soma-slots"},), ()),
            "mux": (({"name": "soma-slots", "kind": "dev"},), ()),
        }, allowed={"kernel": set(), "mux": set()}, extra_packages=[slots, runtime])
        self.assertEqual(output, "mux\tmanifest-edge\tsoma_slots\nsoma_runtime\tmanifest-edge\tsoma_kernel\n"
                                 "soma_slots\tmanifest-edge\tsoma_kernel\n")

    def test_crate_manifest_maps_hyphenated_packages_to_underscored_contexts(self):
        self.assertEqual(self.crate_manifest_scan({
            "resource_probe": (("kernel",), ("kernel",)),
            "kernel": ((), ()),
            "client": (("resource_probe",), ("resource_probe",)),
            "mux": (("resource_probe",), ()),
        }, allowed={"resource_probe": {"kernel"}, "kernel": set(), "client": {"resource_probe"}, "mux": set()}),
            "mux\timport-mismatch\tresource_probe\nmux\tmanifest-edge\tresource_probe\n")

    def test_single_mod_dir_rule_is_registered_and_ratchets(self):
        self.assertEqual(len(check.RULES), 29)
        self.assertIn("single-mod-dir", check.RULES)
        self.assertIn("c-strings", check.RULES)
        (self.source / "known/single-mod-dir.txt").write_text(
            "# reviewed fixture\nsrc/client/existing\tsingle-mod\n", encoding="utf-8"
        )
        self.single_mod_scan("src/client/new/mod.rs", "src/client/existing/mod.rs")
        run = self.root / "evidence"
        run.mkdir()
        self.assertEqual(check.check_rule(
            self.root, run, "single-mod-dir", time.monotonic() + 5
        ), ("FAIL", 2, 1, 0))
        expected = "src/client/existing\tsingle-mod\nsrc/client/new\tsingle-mod\n"
        self.assertEqual((run / "single-mod-dir.found").read_text(), expected)
        self.assertEqual((run / "single-mod-dir.log").read_text(), expected)
        self.assertEqual((run / "single-mod-dir.new").read_text(), "src/client/new\tsingle-mod\n")
        self.single_mod_scan("src/client/existing/child.rs", "src/client/new/child.rs")
        stale_run = self.root / "stale-evidence"
        stale_run.mkdir()
        self.assertEqual(check.check_rule(
            self.root, stale_run, "single-mod-dir", time.monotonic() + 5
        ), ("PASS", 0, 0, 1))
        self.assertEqual((stale_run / "single-mod-dir.found").read_text(), "")
        self.assertFalse((stale_run / "single-mod-dir.new").exists())
        self.assertIn("STALE allowances (not a failure):\nsrc/client/existing\tsingle-mod\n",
                      (stale_run / "single-mod-dir.log").read_text())

    def test_single_mod_dir_runner_caps_the_scanner_deadline_at_sixty_seconds(self):
        (self.source / "known/single-mod-dir.txt").write_text("", encoding="utf-8")
        run = self.root / "evidence"
        run.mkdir()
        with mock.patch.object(check, "scan_single_mod_dir", return_value="") as scan:
            started = time.monotonic()
            self.assertEqual(check.check_rule(
                self.root, run, "single-mod-dir", started + 115
            ), ("PASS", 0, 0, 0))
        self.assertLessEqual(scan.call_args.args[1] - started, 60.1)

    def test_single_mod_dir_expired_deadline_is_an_error(self):
        self.single_mod_scan("src/client/input/mod.rs")
        with self.assertRaises(TimeoutError):
            check.scan_single_mod_dir(self.root, time.monotonic() - 1)
        (self.source / "known/single-mod-dir.txt").write_text("", encoding="utf-8")
        run = self.root / "evidence"
        run.mkdir()
        self.assertEqual(check.check_rule(
            self.root, run, "single-mod-dir", time.monotonic() - 1
        ), ("ERROR", 0, 0, 0))
        self.assertIn("deadline exceeded", (run / "single-mod-dir.log").read_text())

    def test_port_shape_rule_is_registered_and_ratchets(self):
        self.assertIn("port-shape", check.RULES)
        known = "root-impl\tsrc/app/core.rs\timpl Port for CoreState\n"
        (self.source / "known/port-shape.txt").write_text("# Reviewed fixture.\n" + known, encoding="utf-8")
        path = self.root / "src/app/core.rs"
        path.parent.mkdir()
        path.write_text("trait Port {}\nimpl Port for CoreState {}\nimpl Port for RoleDriver {}\n", encoding="utf-8")
        run = self.root / "evidence"
        run.mkdir()
        self.assertEqual(check.check_rule(self.root, run, "port-shape", time.monotonic() + 5), ("FAIL", 2, 1, 0))
        self.assertEqual((run / "port-shape.new").read_text(),
                         "root-impl\tsrc/app/core.rs\timpl Port for RoleDriver\n")
        path.write_text("trait Port {}\n", encoding="utf-8")
        self.assertEqual(check.check_rule(self.root, run, "port-shape", time.monotonic() + 5), ("PASS", 0, 0, 1))
        self.assertIn("STALE allowances", (run / "port-shape.log").read_text())

    def test_port_shape_runner_caps_deadline_and_reports_errors(self):
        (self.source / "known/port-shape.txt").write_text("", encoding="utf-8")
        run = self.root / "evidence"
        run.mkdir()
        started = time.monotonic()
        with mock.patch.object(check, "scan_port_shape", return_value="") as scan:
            self.assertEqual(check.check_rule(self.root, run, "port-shape", started + 115), ("PASS", 0, 0, 0))
        self.assertLessEqual(scan.call_args.args[1] - started, 60.1)
        for error in (TimeoutError("deadline exceeded"), ValueError("unmapped input")):
            with self.subTest(error=error), mock.patch.object(check, "scan_port_shape", side_effect=error):
                self.assertEqual(check.check_rule(self.root, run, "port-shape", started + 5), ("ERROR", 0, 0, 0))
                self.assertIn(str(error), (run / "port-shape.log").read_text())

    def test_port_shape_unknown_boundary_fails_the_rule(self):
        (self.source / "known/port-shape.txt").write_text("", encoding="utf-8")
        run = self.root / "evidence"
        run.mkdir()
        with mock.patch.dict(check.BOUNDARY_PORTS, {"Missing": "not defined"}):
            self.assertEqual(check.check_rule(self.root, run, "port-shape", time.monotonic() + 5),
                             ("ERROR", 0, 0, 0))
        self.assertIn("unknown boundary-port trait: Missing", (run / "port-shape.log").read_text())

    def test_error_deps_flags_paths_outside_the_kernel(self):
        (self.root / "Cargo.toml").write_text(
            '[dependencies]\nbstr = "1"\nxerror = "1"\nnix = "0.31"\nunicode-width = "0.2"\n'
        )
        (self.root / "src/kernel").mkdir()
        text = (
            "use std::{fmt, io};\nuse bstr::BString;\nuse crate::platform::bytes::ByteWriter;\n"
            "type E = xerror::Error<crate::kernel::error::Code>;\n// crate::mux::Pane in a comment\n"
            "use crate::mux::Pane;\nuse crate::{platform::bytes::ByteWriter};\nuse regex::bytes::Regex;\n"
            "fn f() { nix::unistd::getpid(); unicode_width::UnicodeWidthChar::width('a'); }\n"
            "use crate::platform::bytes_evil::Value;\nuse crate::kernel::error_other::Value;\n"
            "#[cfg(test)]\nmod tests { use crate::mux::Window; }\n"
        )
        details = {"crate::platform::bytes::ByteWriter", "crate::mux::Pane", "crate::{", "use regex", "nix::",
                   "unicode_width::", "crate::platform::bytes_evil::Value", "crate::kernel::error_other::Value",
                   "crate::mux::Window"}
        paths = [check.ERROR_DEPS_ROOT_FILE, "src/kernel/error/child.rs", "src/kernel/error/nested/child.rs"]
        expected = set()
        for relative in paths:
            with self.subTest(path=relative):
                path = self.root / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
                expected.update(f"{relative}\t{detail}" for detail in details)
                output = check.scan_error_deps(self.root)
                self.assertEqual(check.normalize("error-deps", output), expected)
                self.assertIn(f"{relative}:6: crate::mux::Pane\n", output)

    def test_error_deps_allows_the_same_paths_in_every_error_file(self):
        (self.root / "Cargo.toml").write_text('[dependencies]\nbstr = "1"\nxerror = "1"\nnix = "0.31"\n')
        text = (
            "use std::io;\nuse core::fmt;\nuse alloc::boxed::Box;\nuse bstr::BString;\nuse xerror::Context;\n"
            "use crate::kernel::error::bytes::ByteWriter;\nuse crate::kernel::error::NumberRefusal;\n"
            "use crate::kernel::error;\n"
            "use super::Message;\nuse self::Local;\n"
            "type E = xerror::Error<crate::kernel::error::Code>;\n// crate::mux::Pane and nix::unistd in comments\n"
            "#[cfg(test)]\nmod tests { use crate::kernel::error::MuxError; }\n"
        )
        for relative in (check.ERROR_DEPS_ROOT_FILE, "src/kernel/error/child.rs", "src/kernel/error/nested/child.rs"):
            with self.subTest(path=relative):
                path = self.root / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
                self.assertEqual(check.scan_error_deps(self.root), "")

    def test_error_deps_missing_root_is_an_error_even_with_children(self):
        (self.root / "Cargo.toml").write_text('[dependencies]\nxerror = "1"\n')
        (self.source / "known/error-deps.txt").write_text("")
        child = self.root / "src/kernel/error/child.rs"
        child.parent.mkdir(parents=True)
        child.write_text("use xerror::Context;\n")
        run = self.root / "evidence"
        run.mkdir()
        self.assertEqual(check.check_rule(self.root, run, "error-deps", time.monotonic() + 5), ("ERROR", 0, 0, 0))
        self.assertIn(check.ERROR_DEPS_ROOT_FILE, (run / "error-deps.log").read_text())

    def test_stringly_errors_skip_test_modules(self):
        (self.root / "src/a.rs").write_text(
            "fn a() -> Result<(), BString> {}\nfn b() -> Result<u8, ()> {}\n"
            "fn c() -> std::result::Result<u8, &'static str> {}\n"
            "fn d() -> Result<u8, Error> {}  // Result<u8, String>\n"
            "#[cfg(test)]\nmod tests {\n    fn t() -> Result<u8, String> {}\n}\n"
            "fn e() -> Result<Vec<u8>, Vec<u8>> {}\n"
        )
        found = check.normalize("stringly-errors", check.scan_stringly_errors(self.root, time.monotonic() + 5))
        self.assertEqual(found, {
            "src/a.rs\tResult<_, BString>", "src/a.rs\tResult<_, ()>", "src/a.rs\tResult<_, &'static str>",
            "src/a.rs\tResult<_, Vec<u8>>",
        })

    def test_result_exit_codes_and_error_precedence(self):
        for statuses, expected in ((["PASS", "PASS"], 0), (["PASS", "FAIL"], 1), (["FAIL", "ERROR"], 2)):
            with self.subTest(statuses=statuses), \
                    mock.patch.object(check.sys, "argv", ["check.py", "--only", "dead-fns,typos"]), \
                    mock.patch.object(check, "new_run", return_value=self.root), \
                    mock.patch.object(check, "check_rule", side_effect=[(s, 0, 0, 0) for s in statuses]), \
                    mock.patch.object(check.concurrent.futures, "ProcessPoolExecutor",
                                      check.concurrent.futures.ThreadPoolExecutor), \
                    contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertEqual(check.main(), expected)
                self.assertEqual(len(output.getvalue().splitlines()), 3)
                self.assertIn(f"RESULT {('PASS', 'FAIL', 'ERROR')[expected]} rules=2", output.getvalue())


if __name__ == "__main__":
    unittest.main()

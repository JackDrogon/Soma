"""Deterministic tests for ipc_boundary.py on hand-written typed-HIR text; no cargo, no real repository scan."""

import contextlib
import io
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest import mock

import ipc_boundary as boundary

TMP_ROOT = Path(__file__).resolve().parents[2] / "_ref/tmp"

# The shape rustc prints with `-Zunpretty=hir,typed`: every module inline, four spaces per level, each expression
# wrapped as `(expr as Type)`, doc comments kept.
UNIT_HIR = """\
mod tmux_transport {
    mod peer_message {
        struct PeerMessage { header: PeerMessageHeader, }
        struct PeerMessageHeader { message_type: u32, }
        const WIRE_INT_SIZE: usize = 4;
        fn local() { enum Out { A, } }
        mod tests {
            struct Fixture;
        }
    }
    mod peers {
        struct Peer;
        struct PeerSender;
        struct PeerId(u64);
    }
}
mod runtime {
    enum OwnerFamily {
        ""
        Resources,
        Peer,
        Task(u8),
        Slot {
                index: u8,
            },
    }
    fn census() { ((OwnerFamily::Peer as OwnerFamily)); }
}
mod client {
    struct Client;
    fn give(client: &Client) -> Option<PeerSender> { (None as Option<PeerSender>) }
}
mod app {
    mod driver {
        fn f() { ((m as PeerMessage)); }
    }
    mod core {
        /// Fused endpoints and PeerSender, in a doc comment.
        fn f() { (("PeerSender" as &str)); }
    }
}
mod format {
    struct Fixture;
    struct DecodeError;
    mod jobs {
        fn f() {
            ((|peer| (peer.close() as ()) as {closure}));
            ((peer as PeerSender));
            ((queue as Rc<RefCell<Vec<PeerSender>>>));
            ((e as terminfokit::DecodeError));
            ((e as format::DecodeError));
            ((e as tmux_transport::codec::DecodeError));
        }
    }
}
mod ui {
    fn f() { ((s as for<'a> fn(&'a Client) -> Option<PeerSender> {Client::peer_sender})); }
    fn g() { ((id as Option<tmux_transport::peers::PeerId>)); ((t as soma_tmux_ipc::MessageType)); }
}
mod test_support {
    fn fixture() -> PeerSender { (s as PeerSender) }
}
"""

PROTOCOL_HIR = """\
mod frame {
    const WIRE_HEADER_LEN: usize = 4 * size_of::<u32>();
}
mod message_type {
    struct MessageType(u32);
    impl MessageType {
        const MSG_VERSION: Self = Self(12);
    }
    const PROTOCOL_VERSION: u32 = 8 as u32;
}
mod message {
    mod lifecycle {
        struct Ready;
    }
}
"""


def facts():
    unit = UNIT_HIR.splitlines()
    return boundary.inventory(unit, PROTOCOL_HIR.splitlines(), boundary.declarations_elsewhere(unit))


class InventoryTests(unittest.TestCase):
    def test_module_paths_follow_indentation(self):
        paths = {"::".join(path) for path, line in boundary.modules(UNIT_HIR.splitlines()) if "struct Fixture" in line}
        self.assertEqual(paths, {"tmux_transport::peer_message::tests", "format"})

    def test_transport_and_protocol_items_are_listed_and_shared_names_are_not_named(self):
        inventory = facts()
        self.assertEqual(inventory.types, {"PeerMessage", "PeerMessageHeader", "Fixture", "MessageType",
                                           "Peer", "PeerSender", "PeerId"})
        # Locals inside function bodies are not items; a name another context declares is not a protocol name.
        self.assertNotIn("Out", inventory.types)
        # Message payload values are plain data reachable only through the crate path, not handles or protocol names.
        self.assertNotIn("Ready", inventory.types | inventory.names)
        self.assertEqual(inventory.names, {"PeerMessage", "PeerMessageHeader", "WIRE_INT_SIZE", "WIRE_HEADER_LEN",
                                           "MessageType", "PROTOCOL_VERSION", "PeerSender", "PeerId"})

    def test_an_enum_variant_elsewhere_is_that_context_s_own_name(self):
        declared = boundary.declarations_elsewhere(UNIT_HIR.splitlines())
        # `OwnerFamily::Peer` is runtime's name; a variant's field and the transport's own items are not.
        self.assertTrue({"OwnerFamily", "Resources", "Peer", "Task", "Slot"} <= declared)
        self.assertNotIn("index", declared)
        self.assertNotIn("PeerSender", declared)
        self.assertNotIn("Peer", facts().names)


class HandleFlowTests(unittest.TestCase):
    def test_every_non_endpoint_expression_holding_a_transport_type_is_reported(self):
        types = facts().types | {"DecodeError"}
        output = boundary.scan_handle_flow([UNIT_HIR.splitlines()], types)
        self.assertEqual(output, "".join(f"{row}\n" for row in sorted((
            "format::jobs\tPeerSender", "format::jobs\tDecodeError", "ui\tPeerSender", "ui\tPeerId",
            "ui\tMessageType",
        ))))

    def test_qualified_names_count_only_when_their_path_is_the_transport(self):
        types = {"DecodeError", "PeerId"}
        self.assertTrue(boundary.is_transport_path("", "DecodeError", types))
        self.assertTrue(boundary.is_transport_path("tmux_transport::codec::", "DecodeError", types))
        self.assertTrue(boundary.is_transport_path("crate::tmux_transport::peers::", "PeerId", types))
        # The peer types live only in the transport: a process path is someone else's name.
        self.assertFalse(boundary.is_transport_path("crate::process::", "PeerId", types))
        self.assertFalse(boundary.is_transport_path("terminfokit::", "DecodeError", types))
        self.assertFalse(boundary.is_transport_path("format::", "DecodeError", types))
        self.assertFalse(boundary.is_transport_path("", "Other", types))

    def test_every_configuration_is_built_and_shares_targets_only_across_cfg_test(self):
        configurations = boundary.configurations(["soma-a", "soma-b"], ["soma-b"])
        # soma-reach in all four builds; each crate's tests in the two plain-feature builds, the usdt ones only for
        # the crate that declares the feature.
        self.assertEqual(len({configuration.label for configuration in configurations}), 4 + 2 * 2 + 2)
        self.assertEqual(len({configuration.target for configuration in configurations}), 4)
        self.assertEqual({c.package for c in configurations if c.usdt and c.test}, {"soma-b"})
        self.assertEqual({c.package for c in configurations if not c.test}, {"soma-reach"})

    def test_context_packages_skip_standalone_and_whole_tree_members(self):
        packages = [{"name": name, "features": features} for name, features in (
            ("soma-app", {"usdt-probes": []}), ("soma-format", {}), ("soma-runtime", {"usdt-probes": []}),
            ("soma-reach", {"usdt-probes": []}), ("soma", {}))]
        self.assertEqual(boundary.context_packages(packages), (["soma-app", "soma-format"], ["soma-app"]))


class UseTreeTests(unittest.TestCase):
    def test_trees_expand_to_paths_with_globs_and_renamed_sources(self):
        self.assertEqual(boundary.use_paths("crate::{app::driver::{service_peer, read_peer as rp}, client::*, self}"), [
            ["crate", "app", "driver", "service_peer"], ["crate", "app", "driver", "read_peer"],
            ["crate", "client", "*"], ["crate", "self"],
        ])
        self.assertEqual(boundary.use_paths("{crate::a, super::b::*}"), [["crate", "a"], ["super", "b", "*"]])

    def test_relative_paths_resolve_from_the_module_and_leave_foreign_crates(self):
        self.assertEqual(boundary.resolve(["super", "super", "client"], ["format", "x", "tests"]), ["format", "client"])
        self.assertEqual(boundary.resolve(["soma_client", "client", "view"], ["format"]), ["client", "view"])
        self.assertIsNone(boundary.resolve(["std", "io"], ["format"]))
        self.assertEqual(boundary.module_of("src/format/mod.rs"), ["format"])
        self.assertEqual(boundary.module_of("src/format/jobs/format_job.rs"), ["format", "jobs", "format_job"])


class ProtocolBoundaryTests(unittest.TestCase):
    def setUp(self):
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(dir=TMP_ROOT)
        self.root = Path(self.temporary.name)

    def tearDown(self):
        self.temporary.cleanup()

    def scan(self, files):
        for relative, text in files.items():
            target = self.root / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text, encoding="utf-8")
        return boundary.scan_protocol_boundary(self.root, facts().names, time.monotonic() + 5)

    def test_every_spelling_outside_the_endpoints_is_reported(self):
        output = self.scan({
            "src/format/mod.rs": "#[cfg(test)]\nmod tests {\n    use super::super::tmux_transport::PeerMessage;\n}\n",
            "src/format/glob.rs": "use crate::app::driver::*;\n",
            "src/format/nested.rs": "mod a {\n    mod b {\n        use super::super::super::super::client::*;\n    }\n}\n",
            "src/format/brace.rs": "use crate::app::driver::{service_peer, read_peer as rp};\n",
            "src/ui/item.rs": ("use soma_tmux_ipc::PROTOCOL_VERSION;\nfn f() {\n"
                               "    let id: Option<PeerId> = None; ClientView::r#close_loss_peer(&view); }\n"),
        })
        self.assertEqual(output, "".join(f"{finding}\n" for finding in sorted((
            "src/format/mod.rs\tpath\ttmux_transport", "src/format/mod.rs\tname\tPeerMessage",
            "src/format/glob.rs\tglob\tcrate::app::driver", "src/format/nested.rs\tglob\tcrate::client",
            "src/format/brace.rs\tmember\tservice_peer", "src/format/brace.rs\tmember\tread_peer",
            "src/ui/item.rs\tpath\tsoma_tmux_ipc", "src/ui/item.rs\tname\tPROTOCOL_VERSION",
            "src/ui/item.rs\tname\tPeerId", "src/ui/item.rs\tmember\tclose_loss_peer",
        ))))

    def test_endpoints_wiring_masked_text_and_unrelated_names_are_not_reported(self):
        output = self.scan({
            "src/client/view.rs": "use soma_tmux_ipc::MessageType;\nfn f() { view.close_loss_peer(); }\n",
            "src/app/driver.rs": "use crate::tmux_transport::PeerMessage;\n",
            "src/app/role/server.rs": "use soma_tmux_ipc::MessageType;\n",
            "src/format/lib.rs": "use soma_tmux_transport::tmux_transport;\n",
            "src/test_support.rs": "use soma_tmux_ipc::PROTOCOL_VERSION;\n",
            "src/kernel/error.rs": ("mod ipc {\n    use super::Category;\n    fn f() { Category::Ipc; }\n}\n"
                                    "// PeerMessage tmux_transport\nconst A: &str = \"crate::tmux_transport::X\";\n"),
            "src/ui/other.rs": ("use super::*;\nuse crate::app::core::*;\nfn f() { let close_loss_peer_count = 1;\n"
                                "    let read_peer = 2; let fixture = Fixture; let out = Out::A; }\n"),
        })
        self.assertEqual(output, "")


class MainTests(unittest.TestCase):
    def run_main(self, root, collect):
        arguments = ["ipc_boundary.py", "--root", str(root), "--run-root", str(root / "_ref/tmp/run")]
        with (mock.patch.object(sys, "argv", arguments), mock.patch.object(boundary, "collect", side_effect=collect),
              contextlib.redirect_stdout(io.StringIO()) as printed, contextlib.redirect_stderr(io.StringIO())):
            code = boundary.main()
        return code, printed.getvalue()

    def test_findings_ratchet_against_the_known_lists(self):
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=TMP_ROOT) as directory:
            root = Path(directory)
            (root / "_ref/tmp").mkdir(parents=True)
            (root / "src/format").mkdir(parents=True)
            (root / "src/format/x.rs").write_text("use soma_tmux_ipc::MessageType;\n", encoding="utf-8")
            source = root / "runner"
            (source / "known").mkdir(parents=True)
            for rule in boundary.RULES:
                (source / f"known/{rule}.txt").write_text("# fixture\n", encoding="utf-8")
            built = [(configuration, UNIT_HIR.splitlines())
                     for configuration in boundary.configurations(["soma-format"], [])]
            with mock.patch.object(boundary.check, "SOURCE", source):
                code, printed = self.run_main(root, lambda _root, _run: (built, PROTOCOL_HIR.splitlines()))
            self.assertEqual(code, 1)
            self.assertIn("RULE handle-flow FAIL findings=4 new=4", printed)
            self.assertIn("RULE protocol-boundary FAIL findings=2 new=2", printed)
            self.assertEqual((root / "_ref/tmp/run/protocol-boundary.new").read_text(),
                             "src/format/x.rs\tname\tMessageType\nsrc/format/x.rs\tpath\tsoma_tmux_ipc\n")

    def test_a_failed_compiler_run_is_an_error_for_every_rule(self):
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=TMP_ROOT) as directory:
            root = Path(directory)
            (root / "_ref/tmp").mkdir(parents=True)
            code, printed = self.run_main(root, ValueError("typed HIR failed"))
            self.assertEqual(code, 2)
            self.assertIn("RESULT ERROR rules=2 failed=2", printed)


if __name__ == "__main__":
    unittest.main()

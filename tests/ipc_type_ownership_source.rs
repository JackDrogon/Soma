const IMSG: &str = include_str!("../src/ipc/imsg.rs");
const IMSG_BUFFER: &str = include_str!("../src/ipc/imsg_buffer.rs");
const PROC: &str = include_str!("../src/process/proc.rs");
const TRANSPORT: &str = include_str!("../src/ipc/transport.rs");

fn grouped_import_members<'a>(source: &'a str, prefix: &str) -> Vec<&'a str> {
    let start = source
        .match_indices(prefix)
        .find(|(offset, _)| *offset == 0 || source.as_bytes()[offset - 1] == b'\n')
        .map(|(offset, _)| offset)
        .unwrap_or_else(|| panic!("missing grouped import: {prefix}"));
    let body = &source[start + prefix.len()..];
    let end = body.find("};").expect("unterminated grouped import");
    let mut members = body[..end]
        .split(',')
        .map(str::trim)
        .filter(|member| !member.is_empty())
        .collect::<Vec<_>>();
    members.sort_unstable();
    members
}

#[test]
fn ipc_buffer_types_have_one_owner_and_are_reexported_to_imsg() {
    let boundary = [PROC, IMSG, IMSG_BUFFER].join("\n");

    for owned_type in ["ibuf", "ibufqueue", "msgbuf"] {
        assert_eq!(
            boundary
                .matches(&format!("pub struct {owned_type} {{"))
                .count(),
            1,
            "{owned_type} must only be defined by imsg_buffer"
        );
        assert!(
            IMSG_BUFFER.contains(&format!("pub struct {owned_type} {{")),
            "imsg_buffer must own {owned_type}"
        );
        assert!(
            !IMSG.contains(&format!("pub type {owned_type};")),
            "imsg must not retain an opaque {owned_type} shell"
        );
        assert!(
            !PROC.contains(&format!("pub type {owned_type};")),
            "proc must not retain an opaque {owned_type} shell"
        );
    }

    assert_eq!(
        grouped_import_members(IMSG, "pub use crate::ipc::imsg_buffer::{"),
        ["ibuf", "ibufqueue", "msgbuf"]
    );
}

#[test]
fn imsgbuf_is_owned_by_imsg_and_proc_uses_direct_rust_calls() {
    assert_eq!(IMSG.matches("pub struct imsgbuf {").count(), 1);
    assert!(!PROC.contains("pub struct imsgbuf {"));
    assert!(
        !PROC.contains("imsgbuf"),
        "native peer owner must not retain imsgbuf"
    );

    for function in [
        "imsgbuf_read_event",
        "imsgbuf_write_event",
        "imsgbuf_queuelen",
    ] {
        assert!(
            !PROC.contains(function),
            "production peer path must retire legacy {function}"
        );
    }
    assert!(TRANSPORT.contains("recvmsg(stream.as_fd()"));
    assert!(TRANSPORT.contains("sendmsg("));
    assert!(TRANSPORT.contains("SendAncillaryMessage::ScmRights"));
    assert!(TRANSPORT.contains("RecvAncillaryMessage::ScmRights"));
}

#[test]
fn imsg_calls_the_canonical_message_buffer_module_directly() {
    let direct_calls = [
        "ibuf_add",
        "ibuf_add_ibuf",
        "ibuf_close",
        "ibuf_data",
        "ibuf_dynamic",
        "ibuf_fd_avail",
        "ibuf_fd_get",
        "ibuf_fd_set",
        "ibuf_free",
        "ibuf_get",
        "ibuf_get_ibuf",
        "ibuf_get_strbuf",
        "ibuf_open",
        "ibuf_read",
        "ibuf_read_event",
        "ibuf_rewind",
        "ibuf_set_h32",
        "ibuf_set_maxsize",
        "ibuf_size",
        "ibuf_skip",
        "ibuf_write",
        "ibuf_write_event",
        "ibufq_pop",
        "ibufq_push",
        "msgbuf_free",
        "msgbuf_get",
        "msgbuf_new_reader",
        "msgbuf_queuelen",
        "msgbuf_read",
        "msgbuf_read_event",
        "msgbuf_write",
        "msgbuf_write_event",
    ];
    let imports = grouped_import_members(IMSG, "use crate::ipc::imsg_buffer::{");
    for function in direct_calls {
        assert!(
            imports.contains(&function),
            "imsg must import {function} directly from imsg_buffer"
        );
        assert!(
            !IMSG.contains(&format!("unsafe fn {function}(")),
            "imsg must not redeclare {function} through self-FFI"
        );
    }
}

const FILE: &str = include_str!("../src/app/file.rs");
const CLIENT: &str = include_str!("../src/app/client.rs");
const SERVER_CLIENT: &str = include_str!("../src/app/server_client.rs");
const CMD_CAPTURE_PANE: &str = include_str!("../src/command/cmd_capture_pane.rs");
const CMD_LOAD_BUFFER: &str = include_str!("../src/command/cmd_load_buffer.rs");
const CMD_QUEUE: &str = include_str!("../src/command/cmd_queue.rs");
const CMD_SAVE_BUFFER: &str = include_str!("../src/command/cmd_save_buffer.rs");
const CMD_SOURCE_FILE: &str = include_str!("../src/command/cmd_source_file.rs");
const WINDOW: &str = include_str!("../src/mux/window.rs");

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
fn client_file_family_has_one_owner_across_its_callers() {
    let boundary = [
        FILE,
        CLIENT,
        SERVER_CLIENT,
        CMD_CAPTURE_PANE,
        CMD_LOAD_BUFFER,
        CMD_QUEUE,
        CMD_SAVE_BUFFER,
        CMD_SOURCE_FILE,
        WINDOW,
    ]
    .join("\n");

    for definition in [
        "pub struct client_files {",
        "pub struct client_file {",
        "pub type client_file_cb = Option<",
    ] {
        assert_eq!(
            boundary.matches(definition).count(),
            1,
            "client-file caller boundary must have one `{definition}` owner"
        );
        assert!(FILE.contains(definition), "file.rs must own `{definition}`");
    }

    let tree_entry = "pub struct C2Rust_Unnamed_12 {\n    pub rbe_left: *mut client_file,";
    assert_eq!(boundary.matches(tree_entry).count(), 1);
    assert!(FILE.contains(tree_entry));
    assert!(!FILE.contains("as *mut client_files"));
}

#[test]
fn client_file_callers_use_direct_rust_imports() {
    let callers = [
        (
            SERVER_CLIENT,
            "use crate::app::file::{",
            &[
                "client_files_RB_MINMAX",
                "client_files_RB_NEXT",
                "file_fire_done",
                "file_print",
                "file_read_data",
                "file_read_done",
                "file_write_done",
                "file_write_ready",
            ][..],
        ),
        (
            CLIENT,
            "use crate::app::file::{",
            &[
                "file_read_cancel",
                "file_read_open",
                "file_write_close",
                "file_write_data",
                "file_write_left",
                "file_write_open",
            ][..],
        ),
        (
            CMD_CAPTURE_PANE,
            "use crate::app::file::{",
            &["file_can_print", "file_print", "file_print_buffer"][..],
        ),
        (
            WINDOW,
            "use crate::app::file::{",
            &["file_cancel", "file_read"][..],
        ),
    ];

    for (source, prefix, functions) in callers {
        let imports = grouped_import_members(source, prefix);
        for function in functions {
            assert!(
                imports.contains(function),
                "caller must import {function} directly from app::file"
            );
            assert!(
                !source.contains(&format!("unsafe fn {function}(")),
                "caller must not redeclare {function} through self-FFI"
            );
        }
    }

    for (source, function) in [
        (CMD_LOAD_BUFFER, "file_read"),
        (CMD_SAVE_BUFFER, "file_write"),
        (CMD_SOURCE_FILE, "file_read"),
        (CMD_QUEUE, "file_error"),
    ] {
        assert!(source.contains(&format!("use crate::app::file::{function};")));
        assert!(!source.contains(&format!("unsafe fn {function}(")));
    }
}

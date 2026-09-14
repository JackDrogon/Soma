use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const LIBEVENT_APIS: [&str; 33] = [
    "event_init",
    "event_reinit",
    "event_set",
    "event_add",
    "event_del",
    "event_active",
    "event_once",
    "event_initialized",
    "event_pending",
    "event_loop",
    "event_get_version",
    "event_get_method",
    "event_set_log_callback",
    "evbuffer_new",
    "evbuffer_free",
    "evbuffer_add",
    "evbuffer_add_printf",
    "evbuffer_add_vprintf",
    "evbuffer_get_length",
    "evbuffer_pullup",
    "evbuffer_readln",
    "evbuffer_readline",
    "evbuffer_drain",
    "evbuffer_read",
    "evbuffer_write",
    "bufferevent_new",
    "bufferevent_free",
    "bufferevent_get_output",
    "bufferevent_write",
    "bufferevent_write_buffer",
    "bufferevent_enable",
    "bufferevent_disable",
    "bufferevent_setwatermark",
];

const ADDITIONAL_NATIVE_LIBEVENT_APIS: [&str; 4] = [
    "event_new",
    "event_free",
    "event_base_free",
    "bufferevent_get_input",
];

const LEGACY_NATIVE_LAYOUT_TYPES: [&str; 7] = [
    "event",
    "event_callback",
    "bufferevent",
    "bufferevent_event_cb",
    "bufferevent_data_cb",
    "event_watermark",
    "evbuffer_eol_style",
];

const DECLARATION_MODULES: [&str; 37] = [
    "alerts.rs",
    "cmd_capture_pane.rs",
    "cmd_display_message.rs",
    "cmd_load_buffer.rs",
    "cmd_paste_buffer.rs",
    "cmd_pipe_pane.rs",
    "cmd_queue.rs",
    "cmd_run_shell.rs",
    "cmd_save_buffer.rs",
    "cmd_source_file.rs",
    "control.rs",
    "events_payload.rs",
    "file.rs",
    "format.rs",
    "input_keys.rs",
    "input.rs",
    "job.rs",
    "json.rs",
    "log.rs",
    "monitor.rs",
    "names.rs",
    "osdep_linux.rs",
    "popup.rs",
    "proc.rs",
    "screen_write.rs",
    "server_client.rs",
    "server_fn.rs",
    "server.rs",
    "session.rs",
    "spawn.rs",
    "status.rs",
    "tty_keys.rs",
    "tty.rs",
    "window_clock.rs",
    "window_copy.rs",
    "window_panes.rs",
    "window.rs",
];

const BUFFER_FIELD_MODULES: [&str; 8] = [
    "control.rs",
    "file.rs",
    "window.rs",
    "cmd_run_shell.rs",
    "format.rs",
    "cmd_pipe_pane.rs",
    "server_client.rs",
    "popup.rs",
];

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn rust_sources(directory: &Path) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    for entry in fs::read_dir(directory).expect("failed to read Rust source directory") {
        let path = entry.expect("failed to read Rust source entry").path();
        if path.is_dir() {
            sources.extend(rust_sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            sources.push(path);
        }
    }
    sources.sort();
    sources
}

#[derive(Debug, Eq, PartialEq)]
struct ForeignFunction<'a> {
    name: &'a str,
    link_name: Option<&'a str>,
}

// This is deliberately a lexical check for the current generated/rustfmt
// shapes, not a general Rust parser. It covers unsafe C foreign blocks with
// item-leading `fn`, `safe fn`, or `unsafe fn`, optional visibility, and
// one-line link_name attributes: the compiler-valid forms relevant to this
// routing guard.
fn foreign_blocks(source: &str) -> Vec<&str> {
    const MARKER: &str = "unsafe extern \"C\" {";
    let mut blocks = Vec::new();
    let mut remaining = source;

    while let Some(marker_offset) = remaining.find(MARKER) {
        let block_source = &remaining[marker_offset + MARKER.len()..];
        let mut depth = 1usize;
        let mut block_end = None;
        for (offset, character) in block_source.char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        block_end = Some(offset);
                        break;
                    }
                }
                _ => {}
            }
        }

        let block_end = block_end.expect("unterminated unsafe extern C block");
        blocks.push(&block_source[..block_end]);
        remaining = &block_source[block_end + 1..];
    }

    blocks
}

fn identifier(line: &str) -> Option<&str> {
    let length = line
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        .count();
    (length != 0).then(|| &line[..length])
}

fn strip_visibility(mut line: &str) -> Option<&str> {
    if let Some(tail) = line.strip_prefix("pub ") {
        line = tail.trim_start();
    } else if let Some(tail) = line.strip_prefix("pub(") {
        line = tail.split_once(')')?.1.trim_start();
    }
    Some(line)
}

fn foreign_function_name(statement: &str) -> Option<&str> {
    for raw_line in statement.lines() {
        let mut line = raw_line.trim_start();
        if line.is_empty() || line.starts_with("#[") {
            continue;
        }
        line = strip_visibility(line)?;
        if let Some(tail) = line
            .strip_prefix("unsafe ")
            .or_else(|| line.strip_prefix("safe "))
        {
            line = tail.trim_start();
        }
        if let Some(tail) = line.strip_prefix("fn ") {
            return identifier(tail);
        }
    }
    None
}

// This likewise recognizes only item-leading declarations in the generated
// and rustfmt shapes used here. It intentionally is not a general Rust parser.
fn item_declaration(line: &str) -> Option<(&str, &str)> {
    let line = strip_visibility(line.trim_start())?;
    for kind in ["struct", "union", "enum", "type", "mod"] {
        if let Some(tail) = line
            .strip_prefix(kind)
            .and_then(|tail| tail.strip_prefix(' '))
        {
            return Some((kind, identifier(tail)?));
        }
    }
    None
}

fn native_layout_declarations(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(item_declaration)
        .filter(|(kind, name)| {
            (*kind == "mod" && *name == "native_event_layout")
                || LEGACY_NATIVE_LAYOUT_TYPES.contains(name)
        })
        .map(|(kind, name)| format!("{kind} {name}"))
        .collect()
}

fn link_name(statement: &str) -> Option<&str> {
    statement.lines().find_map(|raw_line| {
        let line = raw_line.trim();
        if !line.starts_with("#[") {
            return None;
        }
        let tail = line.split_once("link_name")?.1.trim_start();
        let quoted = tail.strip_prefix('=')?.trim_start().strip_prefix('"')?;
        Some(quoted.split_once('"')?.0)
    })
}

fn foreign_functions(source: &str) -> Vec<ForeignFunction<'_>> {
    foreign_blocks(source)
        .into_iter()
        .flat_map(|block| block.split(';'))
        .filter_map(|statement| {
            Some(ForeignFunction {
                name: foreign_function_name(statement)?,
                link_name: link_name(statement),
            })
        })
        .collect()
}

fn native_libevent_resolutions(path: &Path, source: &str) -> Vec<String> {
    if path == Path::new("runtime/legacy.rs") {
        return Vec::new();
    }

    foreign_functions(source)
        .into_iter()
        .filter_map(|declaration| {
            let symbol = declaration.link_name.unwrap_or(declaration.name);
            (LIBEVENT_APIS.contains(&symbol) || ADDITIONAL_NATIVE_LIBEVENT_APIS.contains(&symbol))
                .then(|| format!("{} -> {symbol}", declaration.name))
        })
        .collect()
}

fn has_pointer_field_access(source: &str, field: &str) -> bool {
    source.split(&format!(").{field}")).skip(1).any(|tail| {
        tail.chars()
            .next()
            .is_none_or(|character| !character.is_ascii_alphanumeric() && character != '_')
    })
}

#[test]
fn all_application_declarations_route_to_the_legacy_facade() {
    let root = source_root();
    let expected_modules = DECLARATION_MODULES
        .into_iter()
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
    let mut actual_modules = BTreeSet::new();
    let mut declared_apis = BTreeSet::new();

    for path in rust_sources(&root) {
        let module = path
            .strip_prefix(&root)
            .expect("Rust source is outside src")
            .to_string_lossy()
            .into_owned();
        let source = fs::read_to_string(&path).expect("failed to read Rust source");

        for declaration in foreign_functions(&source) {
            let name = declaration.name;
            if !LIBEVENT_APIS.contains(&name) {
                continue;
            }

            actual_modules.insert(module.clone());
            declared_apis.insert(name.to_string());
            let expected_link_name = format!("soma_legacy_{name}");
            assert_eq!(
                declaration.link_name,
                Some(expected_link_name.as_str()),
                "{module}: {name} bypasses the project facade"
            );
        }
    }

    assert_eq!(actual_modules, expected_modules);
    assert_eq!(
        declared_apis,
        LIBEVENT_APIS.into_iter().map(str::to_string).collect()
    );
}

#[test]
fn only_legacy_rs_resolves_native_libevent_symbols() {
    let root = source_root();
    let legacy = fs::read_to_string(root.join("runtime/legacy.rs"))
        .expect("failed to read legacy facade");

    for api in LIBEVENT_APIS {
        if api != "evbuffer_add_printf" {
            assert!(
                legacy.contains(&format!("#[link_name = \"{api}\"]")),
                "legacy facade does not resolve {api}"
            );
        }
        assert!(
            legacy.contains(&format!("soma_legacy_{api}")),
            "legacy facade does not export soma_legacy_{api}"
        );
    }
    assert!(legacy.contains("#[link_name = \"bufferevent_get_input\"]"));
    assert!(legacy.contains("soma_legacy_bufferevent_get_input"));
    assert!(legacy.contains("#[link_name = \"event_new\"]"));
    assert!(legacy.contains("#[link_name = \"event_free\"]"));
    assert!(legacy.contains("#[link_name = \"event_base_free\"]"));

    for path in rust_sources(&root) {
        let relative_path = path.strip_prefix(&root).expect("Rust source is outside src");
        let source = fs::read_to_string(&path).expect("failed to read Rust source");
        let resolutions = native_libevent_resolutions(relative_path, &source);
        assert!(
            resolutions.is_empty(),
            "{} resolves native libevent symbols outside legacy.rs: {}",
            path.display(),
            resolutions.join(", ")
        );
    }
}

#[test]
fn native_ffi_audit_rejects_bare_nested_and_renamed_declarations() {
    let fixtures = [
        (
            "bare.rs",
            "unsafe extern \"C\" { fn event_add(); }",
            &["event_add -> event_add"] as &[&str],
        ),
        (
            "runtime/nested/legacy.rs",
            "unsafe extern \"C\" { fn event_new(); }",
            &["event_new -> event_new"],
        ),
        (
            "runtime/renamed.rs",
            r#"unsafe extern "C" {
                #[link_name="evbuffer_new"]
                fn allocate_buffer();
            }"#,
            &["allocate_buffer -> evbuffer_new"],
        ),
        (
            "runtime/nested/private.rs",
            r#"unsafe extern "C" {
                #[link_name = "event_free"]
                fn release_event();
            }"#,
            &["release_event -> event_free"],
        ),
    ];

    for (path, source, expected) in fixtures {
        let resolutions = native_libevent_resolutions(Path::new(path), source);
        assert_eq!(
            resolutions.iter().map(String::as_str).collect::<Vec<_>>(),
            expected,
            "{path}"
        );
    }
}

#[test]
fn native_ffi_audit_covers_every_guarded_resolution() {
    for symbol in LIBEVENT_APIS
        .into_iter()
        .chain(ADDITIONAL_NATIVE_LIBEVENT_APIS)
    {
        let source = format!(
            "unsafe extern \"C\" {{\n#[link_name = \"{symbol}\"]\nfn private_resolution();\n}}"
        );
        assert_eq!(
            native_libevent_resolutions(Path::new("nested/application.rs"), &source),
            [format!("private_resolution -> {symbol}")],
            "native resolution guard omitted {symbol}"
        );
    }
}

#[test]
fn native_ffi_audit_allows_project_prefixed_routing() {
    let source = r#"unsafe extern "C" {
        #[link_name = "soma_legacy_event_add"]
        unsafe fn event_add();
        #[link_name = "soma_legacy_bufferevent_get_input"]
        fn renamed_input_accessor();
        fn unrelated_native_api();
    }"#;

    assert!(native_libevent_resolutions(Path::new("application.rs"), source).is_empty());
    assert_eq!(
        foreign_functions(source),
        [
            ForeignFunction {
                name: "event_add",
                link_name: Some("soma_legacy_event_add"),
            },
            ForeignFunction {
                name: "renamed_input_accessor",
                link_name: Some("soma_legacy_bufferevent_get_input"),
            },
            ForeignFunction {
                name: "unrelated_native_api",
                link_name: None,
            },
        ]
    );
}

#[test]
fn native_layout_audit_rejects_cfg_disabled_and_stray_declarations() {
    let disabled_cohort = r#"
        #[cfg(any())]
        mod native_event_layout {
            pub struct event;
            pub struct event_callback;
            pub struct bufferevent;
            pub type bufferevent_event_cb = ();
            pub type bufferevent_data_cb = ();
            pub struct event_watermark;
            pub struct evbuffer_eol_style(pub u32);
        }
    "#;
    assert_eq!(
        native_layout_declarations(disabled_cohort),
        [
            "mod native_event_layout",
            "struct event",
            "struct event_callback",
            "struct bufferevent",
            "type bufferevent_event_cb",
            "type bufferevent_data_cb",
            "struct event_watermark",
            "struct evbuffer_eol_style",
        ]
    );

    assert_eq!(
        native_layout_declarations("struct event_watermark { low: usize, high: usize }"),
        ["struct event_watermark"]
    );
}

#[test]
fn native_layout_audit_allows_shared_imports_and_uses() {
    let source = r#"
        pub use crate::runtime::{
            bufferevent, bufferevent_data_cb, bufferevent_event_cb, evbuffer,
            evbuffer_eol_style, event,
        };
        struct application_state {
            timer: event,
            stream: *mut bufferevent,
        }
    "#;

    assert!(native_layout_declarations(source).is_empty());
}

#[test]
fn direct_bufferevent_fields_are_replaced_by_accessors() {
    let root = source_root();
    let mut input_accessors = 0;
    let mut output_accessors = 0;

    for module in BUFFER_FIELD_MODULES {
        let source = fs::read_to_string(root.join(module)).expect("failed to read field module");
        assert!(source.contains(
            "#[link_name = \"soma_legacy_bufferevent_get_input\"]\n    unsafe fn bufferevent_get_input"
        ));
        assert!(
            !has_pointer_field_access(&source, "input"),
            "{module} has direct bufferevent input access"
        );
        assert!(
            !has_pointer_field_access(&source, "output"),
            "{module} has direct bufferevent output access"
        );
        input_accessors += source.matches("bufferevent_get_input(").count()
            - source.matches("unsafe fn bufferevent_get_input(").count();
        output_accessors += source.matches("bufferevent_get_output(").count()
            - source.matches("unsafe fn bufferevent_get_output(").count();
    }

    assert_eq!(input_accessors, 17);
    assert_eq!(output_accessors, 8);
}

#[test]
fn application_layouts_use_the_shared_backend_neutral_handles() {
    let root = source_root();
    let mut shared_suites = 0;
    let mut proc_partial = false;

    for path in rust_sources(&root) {
        let relative_path = path.strip_prefix(&root).expect("Rust source is outside src");
        let source = fs::read_to_string(&path).expect("failed to read Rust source");

        if relative_path != Path::new("runtime/mod.rs") {
            let declarations = native_layout_declarations(&source);
            assert!(
                declarations.is_empty(),
                "{} retains native event layout declarations: {}",
                path.display(),
                declarations.join(", ")
            );
        }

        if relative_path.components().count() != 1 {
            continue;
        }
        if source.contains("pub use crate::runtime::{bufferevent,") {
            shared_suites += 1;
        }
        if path.file_name().is_some_and(|name| name == "proc.rs") {
            proc_partial = source.contains("pub use crate::runtime::event;");
        }
    }

    assert_eq!(shared_suites, 120);
    assert!(proc_partial);
}

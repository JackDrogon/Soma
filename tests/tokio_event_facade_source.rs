use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const PROJECT_FACADE_APIS: [&str; 31] = [
    "event_set",
    "event_add",
    "event_del",
    "event_active",
    "event_once",
    "event_initialized",
    "event_pending",
    "event_loop",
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
    "evbuffer_read_event",
    "evbuffer_write_event",
    "bufferevent_new",
    "bufferevent_free",
    "bufferevent_get_input",
    "bufferevent_get_output",
    "bufferevent_write",
    "bufferevent_write_buffer",
    "bufferevent_enable",
    "bufferevent_disable",
    "bufferevent_setwatermark",
];

const BACKEND_ONLY_FACADE_APIS: [&str; 3] = [
    "event_release",
    "evbuffer_add_buffer",
    "evbuffer_write",
];

const NATIVE_ONLY_LIBEVENT_APIS: [&str; 9] = [
    "event_init",
    "event_reinit",
    "event_get_version",
    "event_get_method",
    "event_new",
    "event_free",
    "event_base_free",
    "event_base_new",
    "evbuffer_add_buffer",
];

const SHARED_LAYOUT_TYPES: [&str; 7] = [
    "event",
    "event_callback",
    "bufferevent",
    "bufferevent_event_cb",
    "bufferevent_data_cb",
    "event_watermark",
    "evbuffer_eol_style",
];

const DECLARATION_MODULES: [&str; 36] = [
    "mux/alerts.rs",
    "command/cmd_capture_pane.rs",
    "command/cmd_display_message.rs",
    "command/cmd_load_buffer.rs",
    "command/cmd_paste_buffer.rs",
    "command/cmd_pipe_pane.rs",
    "command/cmd_queue.rs",
    "command/cmd_run_shell.rs",
    "command/cmd_save_buffer.rs",
    "command/cmd_source_file.rs",
    "control/mod.rs",
    "events/payload.rs",
    "app/file.rs",
    "format/mod.rs",
    "terminal/input_keys.rs",
    "terminal/input.rs",
    "process/job.rs",
    "format/json.rs",
    "app/log.rs",
    "events/monitor.rs",
    "mux/names.rs",
    "ui/popup.rs",
    "process/proc.rs",
    "terminal/screen_write.rs",
    "app/server_client.rs",
    "app/server_fn.rs",
    "app/server.rs",
    "mux/session.rs",
    "mux/spawn.rs",
    "ui/status.rs",
    "terminal/tty_keys.rs",
    "terminal/tty.rs",
    "ui/window_clock.rs",
    "ui/window_copy.rs",
    "ui/window_panes.rs",
    "mux/window.rs",
];

const BUFFER_FIELD_MODULES: [&str; 8] = [
    "control/mod.rs",
    "app/file.rs",
    "mux/window.rs",
    "command/cmd_run_shell.rs",
    "format/mod.rs",
    "command/cmd_pipe_pane.rs",
    "app/server_client.rs",
    "ui/popup.rs",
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
                || SHARED_LAYOUT_TYPES.contains(name)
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

fn native_libevent_resolutions(_path: &Path, source: &str) -> Vec<String> {
    foreign_functions(source)
        .into_iter()
        .filter_map(|declaration| {
            let symbol = declaration.link_name.unwrap_or(declaration.name);
            (PROJECT_FACADE_APIS.contains(&symbol)
                || BACKEND_ONLY_FACADE_APIS.contains(&symbol)
                || NATIVE_ONLY_LIBEVENT_APIS.contains(&symbol))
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
fn all_application_declarations_route_to_the_project_facade() {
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
            if !PROJECT_FACADE_APIS.contains(&name) {
                continue;
            }

            actual_modules.insert(module.clone());
            declared_apis.insert(name.to_string());
            let expected_link_name = format!("soma_{name}");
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
        PROJECT_FACADE_APIS
            .into_iter()
            .map(str::to_string)
            .collect()
    );
}

#[test]
fn sole_backend_has_no_legacy_or_feature_selected_fallback() {
    let root = source_root();
    assert!(!root.join("runtime/legacy.rs").exists());
    assert!(!root.join("runtime/legacy_tests.rs").exists());
    assert!(!root.join("runtime/legacy_owner_tests.rs").exists());

    let runtime = fs::read_to_string(root.join("runtime/mod.rs"))
        .expect("failed to read runtime module");
    assert!(runtime.contains("pub(crate) mod backend;"));
    assert!(runtime.contains("pub(crate) mod bootstrap;"));
    for forbidden in ["tokio-backend", "selected_backend", "mod legacy"] {
        assert!(
            !runtime.contains(forbidden),
            "runtime module retains backend selection `{forbidden}`"
        );
    }

    let backend = fs::read_to_string(root.join("runtime/backend.rs"))
        .expect("failed to read Tokio backend facade");
    for removed in [
        "fn soma_event_init(",
        "fn soma_event_reinit(",
        "fn soma_event_get_version(",
        "fn soma_event_get_method(",
    ] {
        assert!(
            !backend.contains(removed),
            "Tokio backend retains obsolete hook `{removed}`"
        );
    }
    for api in PROJECT_FACADE_APIS
        .into_iter()
        .chain(BACKEND_ONLY_FACADE_APIS)
    {
        assert!(
            backend.contains(&format!("fn soma_{api}(")),
            "Tokio backend does not export soma_{api}"
        );
    }
}

#[test]
fn production_sources_have_no_native_libevent_resolution_or_backend_fallback() {
    let root = source_root();

    for path in rust_sources(&root) {
        let relative_path = path.strip_prefix(&root).expect("Rust source is outside src");
        let source = fs::read_to_string(&path).expect("failed to read Rust source");
        for forbidden in [
            "tokio-backend",
            "selected_backend",
            "runtime::legacy",
            "#[link(name = \"event\")]",
            "#[link(name=\"event\")]",
            "#[link(name = \"event_core\")]",
            "#[link(name=\"event_core\")]",
            "#[link(name = \"event_extra\")]",
            "#[link(name=\"event_extra\")]",
        ] {
            assert!(
                !source.contains(forbidden),
                "{} retains backend fallback `{forbidden}`",
                path.display()
            );
        }
        let resolutions = native_libevent_resolutions(relative_path, &source);
        assert!(
            resolutions.is_empty(),
            "{} resolves native libevent symbols: {}",
            path.display(),
            resolutions.join(", ")
        );
    }
}

#[test]
fn native_libevent_dependency_metadata_is_absent() {
    for (path, source) in [
        ("Cargo.toml", include_str!("../Cargo.toml")),
        ("build.rs", include_str!("../build.rs")),
    ] {
        for forbidden in [
            "tokio-backend",
            "CARGO_FEATURE_TOKIO_BACKEND",
            "libevent",
            "event_core",
            "event_extra",
        ] {
            assert!(
                !source.contains(forbidden),
                "{path} retains native-libevent fallback `{forbidden}`"
            );
        }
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
    for symbol in PROJECT_FACADE_APIS
        .into_iter()
        .chain(BACKEND_ONLY_FACADE_APIS)
        .chain(NATIVE_ONLY_LIBEVENT_APIS)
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
        #[link_name = "soma_event_add"]
        unsafe fn event_add();
        #[link_name = "soma_bufferevent_get_input"]
        fn renamed_input_accessor();
        fn unrelated_native_api();
    }"#;

    assert!(native_libevent_resolutions(Path::new("application.rs"), source).is_empty());
    assert_eq!(
        foreign_functions(source),
        [
            ForeignFunction {
                name: "event_add",
                link_name: Some("soma_event_add"),
            },
            ForeignFunction {
                name: "renamed_input_accessor",
                link_name: Some("soma_bufferevent_get_input"),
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
            "#[link_name = \"soma_bufferevent_get_input\"]\n    unsafe fn bufferevent_get_input"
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
    // The private resource probe adds 15 observations to the 8 original uses.
    assert_eq!(output_accessors, 23);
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

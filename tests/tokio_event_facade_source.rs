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

const BACKEND_ONLY_FACADE_APIS: [&str; 3] =
    ["event_release", "evbuffer_add_buffer", "evbuffer_write"];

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

struct ForeignFunction<'a> {
    name: &'a str,
    link_name: Option<&'a str>,
}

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
            (*kind == "mod" && *name == "native_event_layout") || SHARED_LAYOUT_TYPES.contains(name)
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

fn native_libevent_resolutions(source: &str) -> Vec<String> {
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
fn sole_backend_has_no_legacy_or_feature_selected_fallback() {
    let root = source_root();
    assert!(!root.join("runtime/legacy.rs").exists());
    assert!(!root.join("runtime/legacy_tests.rs").exists());
    assert!(!root.join("runtime/legacy_owner_tests.rs").exists());

    let runtime =
        fs::read_to_string(root.join("runtime/mod.rs")).expect("failed to read runtime module");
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
        let resolutions = native_libevent_resolutions(&source);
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
fn direct_bufferevent_fields_are_replaced_by_accessors() {
    let root = source_root();

    for module in BUFFER_FIELD_MODULES {
        let source = fs::read_to_string(root.join(module)).expect("failed to read field module");
        assert!(
            !has_pointer_field_access(&source, "input"),
            "{module} has direct bufferevent input access"
        );
        assert!(
            !has_pointer_field_access(&source, "output"),
            "{module} has direct bufferevent output access"
        );
    }
}

#[test]
fn application_layouts_do_not_redeclare_runtime_handles() {
    let root = source_root();
    let mut proc_imports_runtime_event = false;

    for path in rust_sources(&root) {
        let relative_path = path
            .strip_prefix(&root)
            .expect("Rust source is outside src");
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

        if path.file_name().is_some_and(|name| name == "proc.rs") {
            proc_imports_runtime_event = source.contains("pub use crate::runtime::event;");
        }
    }

    assert!(
        !proc_imports_runtime_event,
        "native peer owner must not retain the legacy event handle"
    );
}

use std::fs;
use std::path::Path;

const MUX: &str = include_str!("../src/mux/mod.rs");
const SESSION: &str = include_str!("../src/mux/session.rs");
const WINDOW: &str = include_str!("../src/mux/window.rs");

fn collect_rust_sources(path: &Path, sources: &mut String) {
    for entry in fs::read_dir(path).expect("read source directory") {
        let path = entry.expect("read source entry").path();
        if path.is_dir() {
            collect_rust_sources(&path, sources);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            sources.push_str(&fs::read_to_string(path).expect("read Rust source"));
            sources.push('\n');
        }
    }
}

#[test]
fn public_mux_ids_have_one_canonical_owner_and_back_the_models() {
    let mut sources = String::new();
    collect_rust_sources(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src").as_path(),
        &mut sources,
    );

    for id in ["SessionId", "WindowId", "PaneId"] {
        let definition = format!("pub struct {id}(");
        assert_eq!(
            sources.matches(&definition).count(),
            1,
            "{id} must have exactly one canonical definition"
        );
        assert!(MUX.contains(&definition), "mux::mod must own {id}");
    }

    assert!(SESSION.contains("pub id: SessionId,"));
    assert!(WINDOW.contains("pub id: WindowId,"));
    assert!(WINDOW.contains("pub id: PaneId,"));

    for lookup in [
        "session_find_by_id",
        "window_find_by_id",
        "window_pane_find_by_id",
        "winlink_find_by_window_id",
    ] {
        assert_eq!(
            sources.matches(&format!("fn {lookup}(")).count(),
            1,
            "{lookup} must use its canonical direct Rust definition"
        );
    }
}

#[test]
fn public_mux_ids_have_no_cross_id_conversion_escape_hatches() {
    let mut sources = String::new();
    collect_rust_sources(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src").as_path(),
        &mut sources,
    );

    let ids = ["SessionId", "WindowId", "PaneId"];
    for from in ids {
        for to in ids {
            if from != to {
                assert!(!sources.contains(&format!("impl From<{from}> for {to}")));
                assert!(!sources.contains(&format!("transmute::<{from}, {to}>")));
            }
        }
    }
}

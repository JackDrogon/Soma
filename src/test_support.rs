//! Test fixtures of the crate roots that compile the whole source tree (`src/unit.rs` for `soma-unit`,
//! `benches/parser.rs` for the parser bench) rather than of any one context.

use std::path::Path;

/// The repository root, where tests place run directories (`_ref/tmp`) and find fixtures: the nearest ancestor of
/// the compiling package's manifest that holds the workspace lockfile (`soma-unit`'s manifest is `tests/unit/`).
pub(crate) fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| {
            dir.join("Cargo.lock")
                .is_file()
        })
        .expect("no Cargo.lock above the package manifest")
}

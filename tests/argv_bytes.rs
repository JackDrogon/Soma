//! Regression coverage for version output when Unix command-line arguments contain non-UTF-8 bytes.

#![cfg(unix)]

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::process::Command;

#[test]
fn version_accepts_non_utf8_argv_bytes() {
    use std::{path, process};
    let socket_path = path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("_ref/tmp")
        .join(format!("soma-argv-bytes-{}.sock", process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_tmux"))
        .arg("-S")
        .arg(socket_path)
        .arg("-f")
        .arg("/dev/null")
        .arg("-V")
        .arg(OsString::from_vec(b"a\xffb".to_vec()))
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .output()
        .expect("failed to execute tmux");

    assert_eq!(
        output
            .status
            .code(),
        Some(0),
        "stderr: {:?}",
        output.stderr
    );
    assert_eq!(output.stdout, b"tmux next-3.9\n");
    assert_eq!(output.stderr, b"");
}

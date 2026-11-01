//! A child test run in a private directory under `_ref/tmp`, and the log its logger leaves there.

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;
use std::{fs, process};

use crate::child_test;
use crate::child_test::ChildTest;

/// A private artifact directory; relative paths also fit the Unix socket pathname limit in pin trees.
pub fn new_run_root(case: &str) -> PathBuf {
    let root = child_test::repo_root()
        .join("_ref/tmp")
        .join(format!("{case}-{}", process::id()));
    fs::create_dir_all(&root).expect("failed to create test artifact directory");
    root
}

/// Runs one test with its own process-global logger and locale, bounded by a child timeout.
pub fn run_child(root: &Path, child_env: &str, child_test: &str) -> Output {
    ChildTest::new(child_test)
        .env(child_env, "1")
        .env("LC_ALL", "C")
        .current_dir(root)
        .timeout(Duration::from_secs(5))
        .output()
}

/// Reads the child logger's output, if it opened a log.
pub fn child_log(root: &Path, prefix: &str) -> String {
    let entries = fs::read_dir(root).expect("failed to inspect test artifact directory");
    let log = entries
        .map(|entry| {
            entry
                .expect("failed to inspect test artifact")
                .path()
        })
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix))
        });
    log.map(|path| fs::read_to_string(path).expect("failed to read child log"))
        .unwrap_or_default()
}

/// Checks the fatal text and the same seconds.microseconds prefix as other logger records.
pub fn assert_timestamped_fatal(log: &str, expected: &str) {
    let line = log
        .lines()
        .find(|line| line.ends_with(expected))
        .unwrap_or_else(|| panic!("no {expected:?} line in child log:\n{log}"));
    let (timestamp, text) = line
        .split_once(' ')
        .unwrap_or_else(|| panic!("fatal line has no timestamp: {line:?}"));
    let (seconds, microseconds) = timestamp
        .split_once('.')
        .unwrap_or_else(|| panic!("fatal timestamp is not seconds.microseconds: {line:?}"));
    assert!(
        !seconds.is_empty()
            && seconds
                .bytes()
                .all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no seconds: {line:?}"
    );
    assert!(
        microseconds.len() == 6
            && microseconds
                .bytes()
                .all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no six-digit microseconds: {line:?}"
    );
    assert_eq!(text, expected, "unexpected fatal text");
}

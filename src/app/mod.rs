pub mod client;
pub(crate) mod core;
pub(crate) mod driver;
pub(crate) mod endpoint;
pub mod file;
pub(crate) mod file_driver;
pub mod log;
pub mod option_changes;
pub mod paste;
pub mod server;
pub mod server_acl;
pub(crate) mod server_actions;
pub(crate) mod server_children;
pub mod server_client;
pub(crate) mod server_sessions;
pub(crate) mod server_socket;
pub mod tmux;

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    /// A private artifact directory; relative paths also fit the Unix socket pathname limit in pin trees.
    pub(crate) fn new_run_root(case: &str) -> PathBuf {
        let root = Path::new("_ref/tmp").join(format!("{case}-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("failed to create test artifact directory");
        root
    }

    /// Runs one test with its own process-global logger and locale, bounded by a child timeout.
    pub(crate) fn run_child(root: &Path, child_env: &str, child_test: &str) -> Output {
        let mut child = Command::new("/usr/bin/timeout");
        child
            .args(["--signal=TERM", "--kill-after=1s", "5s"])
            .arg(std::env::current_exe().expect("missing current unit-test executable"))
            .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
            .env(child_env, "1")
            .env("LC_ALL", "C")
            .current_dir(root);
        child
            .output()
            .expect("failed to launch test child")
    }

    /// Reads the child logger's output, if it opened a log.
    pub(crate) fn child_log(root: &Path, prefix: &str) -> String {
        let entries = std::fs::read_dir(root).expect("failed to inspect test artifact directory");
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
        log.map(|path| std::fs::read_to_string(path).expect("failed to read child log"))
            .unwrap_or_default()
    }

    /// Checks the fatal text and the same seconds.microseconds prefix as other logger records.
    pub(crate) fn assert_timestamped_fatal(log: &str, expected: &str) {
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
}

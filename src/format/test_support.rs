use super::jobs::OwnedFormatBytes;
use super::{FormatFlags, FormatJob, FormatTag, FormatTree};
use crate::app::core::CoreState;
use bstr::BString;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// An idle job built through the same constructor as the expansion cache.
pub(super) fn format_job_registry_fixture() -> Box<FormatJob> {
    Box::new(FormatJob::new(
        None,
        OwnedFormatBytes::from_payload(b"printf old"),
        OwnedFormatBytes::from_payload(b"printf old"),
    ))
}

/// A targetless tree whose root is kept alive by the caller.
pub(super) fn tree(core: &CoreState) -> Box<FormatTree<'_>> {
    FormatTree::new_no_jobs(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty())
}

/// Supplies the server value a bare tree still reads when visiting builtins.
pub(super) fn arm_builtin_table() -> crate::app::CoreOwner {
    let core = crate::app::core::test_support::test_core();
    core.set_socket_path(
        b"/nonexistent/soma-format-entry-tests"
            .as_slice()
            .into(),
    );
    core
}

/// A callback source with an independent counter for each test.
pub(super) struct LazySource {
    calls: AtomicUsize,
    value: Option<&'static [u8]>,
}

impl LazySource {
    pub(super) const fn new(value: Option<&'static [u8]>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            value,
        }
    }

    pub(super) fn produce(&self) -> Option<BString> {
        self.calls
            .fetch_add(1, Ordering::SeqCst);
        self.value
            .map(BString::from)
    }

    pub(super) fn calls(&self) -> usize {
        self.calls
            .load(Ordering::SeqCst)
    }
}

/// An exact libtest filter must select a test even when the child exits in fatal.
pub(super) fn assert_child_started(output: &Output) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("running 1 test"),
        "child filter selected no test: {}\nstdout:\n{stdout}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
    );
    eprintln!("child selected one test: {stdout}");
}

pub(super) fn timezone_test(test: &str, zones: &[&str]) -> Option<String> {
    if let Ok(zone) = std::env::var("SOMA_FORMAT_TIME_ZONE") {
        return Some(zone);
    }
    for zone in zones {
        let output = Command::new("/usr/bin/timeout")
            .arg("10")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", test])
            .env("TZ", zone)
            .env("LC_ALL", "C")
            .env("SOMA_FORMAT_TIME_ZONE", zone)
            .output()
            .unwrap();
        assert_child_started(&output);
        assert!(
            output
                .status
                .success(),
            "{zone}: {output:?}"
        );
    }
    None
}

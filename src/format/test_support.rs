use super::*;
use std::process::Output;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A targetless tree whose root is kept alive by the caller.
pub(super) fn tree(core: &CoreState) -> Box<FormatTree<'_>> {
    FormatTree::new_no_jobs(core, None, None, FormatTag::None, FormatFlags::empty())
}

/// Supplies the server value a bare tree still reads when visiting builtins.
pub(super) fn arm_builtin_table() -> crate::app::core::CoreOwner {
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

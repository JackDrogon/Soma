use super::*;
use crate::app::log::{log_add_level, log_open};
use crate::app::server::tests::message::global_options_guard;
use crate::config::options::OptionDef;
use crate::platform::alloc_failure_harness::{
    assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
};
use crate::terminal::grid::grid_default_cell;
use std::process::Output;
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) const SCRATCH_CHILD_ENV: &str = "SOMA_FORMAT_SCRATCH_ALLOC_FAILURE_CHILD";
const SCRATCH_LOG_PREFIX: &str = "tmux-format-scratch-allocation-";
const SCRATCH_PROCEEDED: &str = "proceeded";

pub(super) fn prove_scratch_fatal(case: &str, child_test: &str, fail_size: usize) {
    let run_root = new_run_root(case);
    let preload = compile_interposer(&run_root);
    let output = run_child(&run_root, SCRATCH_CHILD_ENV, child_test, fail_size, Some(&preload));
    assert_child_started(&output);
    let log = child_log(&run_root, SCRATCH_LOG_PREFIX);
    assert_eq!(
        output
            .status
            .code(),
        Some(1),
        "{case} refused growth did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}"
    );
    assert_timestamped_fatal(
        &log,
        &format!("fatal: Cannot allocate memory: xreallocarray: allocating {fail_size} bytes"),
    );
    assert!(
        !run_root
            .join(SCRATCH_PROCEEDED)
            .exists(),
        "{case} finished joining after a refused growth"
    );
    std::fs::remove_dir_all(&run_root).expect("failed to clean format scratch directory");
}

pub(super) fn prove_scratch_proceeds(child_test: &str, fail_size: usize) {
    let run_root = new_run_root("format-scratch-proceeds");
    let output = run_child(&run_root, SCRATCH_CHILD_ENV, child_test, fail_size, None);
    assert_child_started(&output);
    let log = child_log(&run_root, SCRATCH_LOG_PREFIX);
    assert_eq!(
        output
            .status
            .code(),
        Some(0),
        "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!log.contains("fatal:"), "proceeds child reported a fatal without an injected failure:\n{log}");
    assert!(
        run_root
            .join(SCRATCH_PROCEEDED)
            .is_file(),
        "proceeds child never finished joining"
    );
    std::fs::remove_dir_all(&run_root).expect("failed to clean format scratch directory");
}

pub(super) fn open_scratch_log() {
    log_add_level();
    log_open(b"format-scratch-allocation");
}

pub(super) fn mark_scratch_proceeded() {
    std::fs::write(SCRATCH_PROCEEDED, b"1").expect("failed to record format scratch progress");
}

/// Owns the grid and the role options read by the word producer.
pub(super) struct GridFixture {
    pub(super) grid: Grid,
    _options: MutexGuard<'static, ()>,
    core: crate::app::core::CoreOwner,
}

impl GridFixture {
    pub(super) fn core(&self) -> &CoreState {
        &self.core
    }

    pub(super) fn new(sx: u32, sy: u32) -> Self {
        let guard = global_options_guard();
        let core = crate::app::core::test_core();
        let options = core.global_session_options();
        let definition = OptionDef::find(b"word-separators").expect("word-separators is a known option");
        options
            .borrow_mut()
            .set_default(&core, definition);
        Self {
            grid: Grid::standalone(sx, sy, 0),
            _options: guard,
            core,
        }
    }

    pub(super) fn write(&mut self, x: u32, y: u32, text: &[u8]) {
        for (offset, byte) in text
            .iter()
            .enumerate()
        {
            self.put(x + offset as u32, y, &[*byte], 1, CellFlags::empty());
        }
    }

    pub(super) fn put(&mut self, x: u32, y: u32, bytes: &[u8], width: u8, flags: CellFlags) {
        let mut cell = grid_default_cell;
        cell.character = Utf8Char::from_parts(bytes, width);
        cell.flags
            .insert(flags);
        self.grid
            .set_cell(x, y, &cell);
    }

    pub(super) fn wrap(&mut self, y: u32) {
        self.grid
            .line_mut(y)
            .flags
            .insert(LineFlags::WRAPPED);
    }

    pub(super) fn word(&self, x: u32, y: u32) -> Option<Vec<u8>> {
        format_grid_word(&self.core, &self.grid, x, y).map(|value| value.into_bytes())
    }

    pub(super) fn line(&self, y: u32) -> Option<Vec<u8>> {
        format_grid_line(&self.grid, y).map(|value| value.into_bytes())
    }
}

/// A targetless tree whose root is kept alive by the caller.
pub(super) fn tree(core: &CoreState) -> Box<FormatTree<'_>> {
    FormatTree::new_no_jobs(core, None, None, 0, 0)
}

/// Supplies the server value a bare tree still reads when visiting builtins.
pub(super) fn arm_builtin_table() -> crate::app::core::CoreOwner {
    let core = crate::app::core::test_core();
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

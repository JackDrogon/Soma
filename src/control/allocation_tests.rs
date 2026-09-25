//! Exit behaviour of control line ownership when a heap reservation is refused.
//!
//! Control objects used to come from `xcalloc`, which logged the size it could
//! not get and left with status 1. The native holders now take the fallible
//! `Box`/`VecDeque`/`Vec` form -- including the registries that own the panes
//! and windows -- and end in [`super::control_out_of_memory`] instead of
//! aborting. That is a process-level fact, so every case re-runs this test
//! binary as a child under a `malloc` interposer that refuses exactly the one
//! reservation under test, after setup has already succeeded.
//!
//! [`VecDeque::try_reserve`]`(usize::MAX)` can synthesise a [`TryReserveError`]
//! without asking the allocator. That helper is not the proof: the child tests
//! refuse a real reservation on the production path.

use std::collections::VecDeque;
use std::mem::{ManuallyDrop, MaybeUninit, size_of};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::app::log::{log_add_level, log_open};
use crate::app::server_client::client;
use crate::mux::PaneId;
use crate::platform::libc_bindings::setenv;

use super::{
    DeferredLines, control_add_pane, control_append_block, control_block, control_get_window_size,
    control_notify_fmt, control_pane, control_set_window_size, control_state, control_state_new,
    control_window, size_t, u_int, window_pane, window_pane_offset,
};

const CHILD_ENV: &str = "SOMA_CONTROL_ALLOC_FAILURE_CHILD";
const SITE_ENV: &str = "SOMA_CONTROL_ALLOC_SITE";
const FAIL_SIZE_ENV: &str = "SOMA_CONTROL_ALLOC_FAIL_SIZE";
const CHILD_TEST: &str = "control::allocation_tests::allocation_failure_child";
const MARKER: &str = "control-allocation-marker";
const PROCEEDED: &str = "proceeded";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Site {
    DeferredHolder,
    State,
    LineHolder,
    Block,
    Reserve,
    Pane,
    PaneRegistry,
    WindowRegistry,
}

/// Every case, in the order the negative control exercises them.
const SITES: [Site; 8] = [
    Site::DeferredHolder,
    Site::State,
    Site::LineHolder,
    Site::Block,
    Site::Reserve,
    Site::Pane,
    Site::PaneRegistry,
    Site::WindowRegistry,
];

impl Site {
    fn name(self) -> &'static str {
        match self {
            Self::DeferredHolder => "deferred-holder",
            Self::State => "state",
            Self::LineHolder => "line-holder",
            Self::Block => "block",
            Self::Reserve => "reserve",
            Self::Pane => "pane",
            Self::PaneRegistry => "pane-registry",
            Self::WindowRegistry => "window-registry",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        SITES.into_iter().find(|site| site.name() == name)
    }

    /// Byte count the interposer refuses. This is the real reservation, not the
    /// diagnostic size [`super::control_out_of_memory`] reports for a grow.
    fn fail_size(self) -> usize {
        match self {
            Self::DeferredHolder => size_of::<DeferredLines>(),
            Self::State => size_of::<control_state>(),
            Self::LineHolder => size_of::<Vec<u8>>(),
            Self::Block => size_of::<control_block>(),
            Self::Reserve => deferred_reserve_malloc_size(),
            Self::Pane => size_of::<control_pane>(),
            Self::PaneRegistry => registry_reserve_malloc_size::<Box<control_pane>>(),
            Self::WindowRegistry => registry_reserve_malloc_size::<control_window>(),
        }
    }

    /// Size the fatal text quotes. A queue or registry grow reports the
    /// element, matching the production call, not the buffer the allocator
    /// actually saw.
    fn diagnostic_bytes(self) -> usize {
        match self {
            Self::DeferredHolder => size_of::<DeferredLines>(),
            Self::State => size_of::<control_state>(),
            Self::LineHolder | Self::Reserve => size_of::<Vec<u8>>(),
            Self::Block => size_of::<control_block>(),
            Self::Pane => size_of::<control_pane>(),
            Self::PaneRegistry => size_of::<Box<control_pane>>(),
            Self::WindowRegistry => size_of::<control_window>(),
        }
    }
}

/// Overflowing `try_reserve` never reaches malloc. The child tests below are
/// what prove the production allocation path.
#[test]
fn a_forced_try_reserve_error_is_not_the_allocation_path() {
    let mut deferred = DeferredLines::new();
    assert!(
        deferred.try_reserve(usize::MAX).is_err(),
        "capacity overflow should fail without asking the allocator"
    );
    assert!(
        deferred.is_empty(),
        "a synthesised reserve error must not queue a line"
    );
}

#[test]
fn deferred_holder_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::DeferredHolder);
}

#[test]
fn state_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::State);
}

#[test]
fn queued_line_holder_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::LineHolder);
}

#[test]
fn block_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Block);
}

#[test]
fn deferred_queue_reserve_failure_exits_like_fatal() {
    prove_fatal(Site::Reserve);
}

#[test]
fn pane_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Pane);
}

#[test]
fn pane_registry_growth_failure_exits_like_fatal() {
    prove_fatal(Site::PaneRegistry);
}

#[test]
fn window_registry_growth_failure_exits_like_fatal() {
    prove_fatal(Site::WindowRegistry);
}

/// Negative control: the same children and the same payloads with only the
/// interposer removed. Each path then finishes and writes `proceeded`, so the
/// fatal exits above are attributable to the injected failure rather than to
/// the payload or the child harness.
#[test]
fn control_allocation_paths_proceed_without_the_injected_failure() {
    for site in SITES {
        let run_root = new_run_root(&format!("control-{}", site.name()));
        let output = run_child(&run_root, site, None);
        let log = child_log(&run_root);

        assert_eq!(
            output.status.code(),
            Some(0),
            "{} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
            site.name(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(
            !log.contains("fatal:"),
            "{} control child reported a fatal without an injected failure:\n{log}",
            site.name(),
        );
        assert!(
            run_root.join(PROCEEDED).is_file(),
            "{} control child never reached the end of the production path",
            site.name(),
        );

        std::fs::remove_dir_all(&run_root)
            .expect("failed to clean control allocation control directory");
    }
}

fn prove_fatal(site: Site) {
    let run_root = new_run_root(site.name());
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, site, Some(&preload));
    let log = child_log(&run_root);

    assert_fatal_exit(&output, &log, site);
    assert_timestamped_fatal(
        &log,
        &format!(
            "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
            site.diagnostic_bytes()
        ),
    );
    assert_nothing_reached_a_sink(&output, &log, site);
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{} wrote proceeded after a refused allocation",
        site.name(),
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean control allocation failure directory");
}

fn assert_fatal_exit(output: &Output, log: &str, site: Site) {
    assert_eq!(
        output.status.code(),
        Some(1),
        "{} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        site.name(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{} aborted in the allocator instead of exiting like fatal:\n{stderr}",
        site.name(),
    );
}

fn assert_timestamped_fatal(log: &str, expected: &str) {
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
        !seconds.is_empty() && seconds.bytes().all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no seconds: {line:?}",
    );
    assert!(
        microseconds.len() == 6 && microseconds.bytes().all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no six-digit microseconds: {line:?}",
    );
    assert_eq!(text, expected, "unexpected fatal text");
}

fn assert_nothing_reached_a_sink(output: &Output, log: &str, site: Site) {
    assert!(
        !log.contains("writing line:") && !log.contains("storing line:"),
        "{} leaked a line toward the sink:\n{log}",
        site.name(),
    );
    for (stream, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
        assert!(
            !String::from_utf8_lossy(bytes).contains(MARKER),
            "{} leaked a line to {stream}:\n{}",
            site.name(),
            String::from_utf8_lossy(bytes),
        );
    }
}

fn new_run_root(case: &str) -> PathBuf {
    let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("_ref/tmp")
        .join(format!(
            "control-allocation-failure-{case}-{}",
            std::process::id()
        ));
    std::fs::create_dir_all(&run_root).expect("failed to create control allocation test directory");
    run_root
}

fn compile_interposer(run_root: &Path) -> PathBuf {
    let preload = run_root.join("control-allocation-failure.so");
    let compile = Command::new("/usr/bin/timeout")
        .args([
            "--kill-after=1s",
            "10s",
            "cc",
            "-shared",
            "-fPIC",
            "-Werror",
        ])
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/control_allocation_failure.c"),
        )
        .arg("-o")
        .arg(&preload)
        .output()
        .expect("failed to launch cc for the control allocation interposer");
    assert!(
        compile.status.success(),
        "failed to compile the control allocation interposer:\n{}",
        String::from_utf8_lossy(&compile.stderr),
    );
    preload
}

fn run_child(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let mut child = Command::new("/usr/bin/timeout");
    child
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(executable)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        .env(SITE_ENV, site.name())
        .env(FAIL_SIZE_ENV, site.fail_size().to_string())
        .env("LC_ALL", "C")
        .current_dir(run_root);
    if let Some(preload) = preload {
        child.env("LD_PRELOAD", preload);
    }
    child
        .output()
        .expect("failed to launch control allocation child")
}

fn child_log(run_root: &Path) -> String {
    std::fs::read_dir(run_root)
        .expect("failed to inspect control allocation test directory")
        .map(|entry| {
            entry
                .expect("failed to inspect control allocation artifact")
                .path()
        })
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tmux-control-allocation-"))
        })
        .map(|path| std::fs::read_to_string(path).expect("failed to read control allocation log"))
        .unwrap_or_default()
}

fn open_child_log() {
    unsafe {
        log_add_level();
        log_open(c"control-allocation".as_ptr());
    }
}

fn current_site() -> Option<Site> {
    std::env::var(SITE_ENV)
        .ok()
        .as_deref()
        .and_then(Site::parse)
}

/// Arms the interposer without a Rust heap allocation that could match the
/// refused size. `FAIL_SIZE` is already in the environment from the parent.
fn arm_interposer() {
    unsafe {
        setenv(
            b"SOMA_CONTROL_ALLOC_ARMED\0".as_ptr().cast(),
            b"1\0".as_ptr().cast(),
            1,
        );
    }
}

/// Called from the production notify path after the line exists and has been
/// logged, so a reserve failure cannot be mistaken for the line buffer or the
/// log formatter running out of memory.
pub(super) fn arm_deferred_reserve_fault() {
    if current_site() != Some(Site::Reserve) {
        return;
    }
    arm_interposer();
}

fn deferred_reserve_malloc_size() -> usize {
    let mut probe = VecDeque::<Vec<u8>>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for the empty deferred queue");
    probe
        .capacity()
        .checked_mul(size_of::<Vec<u8>>())
        .expect("deferred reserve size overflow")
}

/// Bytes the allocator sees when an empty registry takes its first entry. The
/// registries grow a vector, so the reservation is a whole capacity, not the
/// element the production call reports.
fn registry_reserve_malloc_size<T>() -> usize {
    let mut probe = Vec::<T>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for an empty registry");
    probe
        .capacity()
        .checked_mul(size_of::<T>())
        .expect("registry reserve size overflow")
}

fn mark_proceeded() {
    std::fs::write(PROCEEDED, b"1").expect("failed to record control allocation progress");
}

/// A `client` the paths under test can read without constructing the rest of
/// one. Only `name` and `control_state` are written; the box is leaked so Drop
/// never runs on the uninitialised remainder.
pub(super) fn control_client(cs: *mut control_state) -> *mut client {
    let mut storage = Box::new(MaybeUninit::<client>::uninit());
    let c = storage.as_mut_ptr().cast::<client>();
    unsafe {
        std::ptr::write(
            &raw mut (*c).name,
            b"control-alloc\0".as_ptr().cast::<core::ffi::c_char>(),
        );
        std::ptr::write(&raw mut (*c).control_state, cs);
    }
    let _ = ManuallyDrop::new(storage);
    c
}

/// The same client with a guard block open, which is what makes the notify
/// path defer its line instead of writing it.
fn notify_client(cs: *mut control_state) -> *mut client {
    let c = control_client(cs);
    unsafe { (*cs).guard_depth = 1 };
    c
}

/// A `window_pane` the pane registration path can read without constructing the
/// rest of one. Only `id` and `offset` are written; the box is leaked for the
/// same reason [`control_client`]'s is.
fn registration_pane(id: u_int) -> *mut window_pane {
    let mut storage = Box::new(MaybeUninit::<window_pane>::uninit());
    let wp = storage.as_mut_ptr().cast::<window_pane>();
    unsafe {
        std::ptr::write(&raw mut (*wp).id, PaneId::new(id));
        std::ptr::write(&raw mut (*wp).offset, window_pane_offset { used: 0 });
    }
    let _ = ManuallyDrop::new(storage);
    wp
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let site = current_site().expect("control allocation child missing site");
    open_child_log();

    match site {
        Site::DeferredHolder | Site::State => {
            arm_interposer();
            let cs = unsafe { control_state_new() };
            assert!(!cs.is_null(), "control_state_new returned null");
            mark_proceeded();
        }
        Site::LineHolder => {
            let cs = unsafe { control_state_new() };
            let line = MARKER.as_bytes().to_vec();
            arm_interposer();
            let cb = unsafe { control_append_block(cs, 0 as size_t, Some(line)) };
            assert!(!cb.is_null(), "line holder was not linked");
            assert!(
                unsafe { (*cs).all_blocks.tqh_first } == cb,
                "a refused line holder still linked a block"
            );
            mark_proceeded();
        }
        Site::Block => {
            let cs = unsafe { control_state_new() };
            arm_interposer();
            let cb = unsafe { control_append_block(cs, 12 as size_t, None) };
            assert!(!cb.is_null(), "block was not linked");
            assert!(
                unsafe { (*cs).all_blocks.tqh_first } == cb,
                "a refused block still linked itself"
            );
            mark_proceeded();
        }
        Site::Reserve => {
            let cs = unsafe { control_state_new() };
            let c = notify_client(cs);
            unsafe {
                control_notify_fmt(c, |line| {
                    line.bytes(MARKER.as_bytes());
                });
            }
            assert_eq!(
                unsafe { (*cs).deferred.len() },
                1,
                "deferred notify did not queue the line"
            );
            mark_proceeded();
        }
        // The pane itself and the registry that takes it are refused by size,
        // so one child arm covers both: 64 bytes is the pane, the capacity is
        // the registry.
        Site::Pane | Site::PaneRegistry => {
            let cs = unsafe { control_state_new() };
            let c = control_client(cs);
            let wp = registration_pane(7);
            arm_interposer();
            let cp = unsafe { control_add_pane(c, wp) };
            assert!(!cp.is_null(), "pane was not registered");
            assert_eq!(unsafe { (*cp).pane }, 7, "wrong pane was registered");
            mark_proceeded();
        }
        Site::WindowRegistry => {
            let cs = unsafe { control_state_new() };
            let c = control_client(cs);
            arm_interposer();
            unsafe { control_set_window_size(c, 3, 80, 24) };
            let mut sx: u_int = 0;
            let mut sy: u_int = 0;
            assert_eq!(
                unsafe { control_get_window_size(c, 3, &raw mut sx, &raw mut sy) },
                1,
                "window size was not registered"
            );
            assert_eq!((sx, sy), (80, 24), "wrong window size was registered");
            mark_proceeded();
        }
    }
}

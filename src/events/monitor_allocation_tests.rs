// Process-level proofs for refused monitor registry allocations.
//
// The shared interposer refuses the actual first reservation made by an empty
// item or target `Vec`. Each child arms immediately before the production
// operation, so an exit through `fatal` proves the native container keeps the
// old `xcalloc` failure policy rather than reaching Rust's aborting allocator.

use std::mem::size_of;
use std::path::Path;
use std::process::Output;

use crate::app::core::CoreState;
use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::super::*;

const CHILD_ENV: &str = "SOMA_EVENTS_MONITOR_ALLOC_FAILURE_CHILD";
const LOG_PREFIX: &str = "tmux-events-monitor-allocation-";
const PROCEEDED: &str = "proceeded";

#[derive(Clone, Copy)]
enum Site {
    ItemRoom,
    TargetRoom,
}

const SITES: [Site; 2] = [Site::ItemRoom, Site::TargetRoom];

impl Site {
    fn case(self) -> &'static str {
        match self {
            Self::ItemRoom => "item-room",
            Self::TargetRoom => "target-room",
        }
    }

    fn child_test(self) -> &'static str {
        match self {
            Self::ItemRoom => concat!(
                "events::monitor::monitor_registry_tests::monitor_allocation_tests::",
                "item_room_child"
            ),
            Self::TargetRoom => concat!(
                "events::monitor::monitor_registry_tests::monitor_allocation_tests::",
                "target_room_child"
            ),
        }
    }

    fn fail_size(self) -> usize {
        match self {
            Self::ItemRoom => first_reservation_size::<Box<MonitorItem>>(),
            Self::TargetRoom => first_reservation_size::<Box<MonitorTarget>>(),
        }
    }

    fn diagnostic_size(self) -> usize {
        match self {
            Self::ItemRoom => size_of::<Box<MonitorItem>>(),
            Self::TargetRoom => size_of::<Box<MonitorTarget>>(),
        }
    }
}

fn first_reservation_size<T>() -> usize {
    let mut probe = Vec::<T>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for an empty monitor container");
    probe
        .capacity()
        .checked_mul(size_of::<T>())
        .expect("monitor container reservation size overflow")
}

#[test]
fn item_container_allocation_failure_exits_one_without_abort() {
    prove_fatal(Site::ItemRoom);
}

#[test]
fn target_container_allocation_failure_exits_one_without_abort() {
    prove_fatal(Site::TargetRoom);
}

#[test]
fn monitor_container_paths_proceed_without_injected_failure() {
    for site in SITES {
        let run_root = new_run_root(&format!("events-monitor-control-{}", site.case()));
        let output = spawn(&run_root, site, None);
        let log = child_log(&run_root, LOG_PREFIX);

        assert_eq!(
            output.status.code(),
            Some(0),
            "{} control child failed: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
            site.case(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(
            !log.contains("fatal:"),
            "{} control child reported an uninjected fatal:\n{log}",
            site.case(),
        );
        assert!(
            run_root.join(PROCEEDED).is_file(),
            "{} control did not finish the production path",
            site.case(),
        );
        std::fs::remove_dir_all(&run_root)
            .expect("failed to clean monitor allocation control directory");
    }
}

fn prove_fatal(site: Site) {
    let run_root = new_run_root(&format!("events-monitor-{}", site.case()));
    let preload = compile_interposer(&run_root);
    let output = spawn(&run_root, site, Some(&preload));
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "{} refusal did not exit 1: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        site.case(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{} aborted in Rust's allocator instead of exiting through fatal:\n{stderr}",
        site.case(),
    );
    assert_timestamped_fatal(
        &log,
        &format!(
            "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
            site.diagnostic_size()
        ),
    );
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{} continued after its refused reservation",
        site.case(),
    );
    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean monitor allocation failure directory");
}

fn spawn(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
    run_child(
        run_root,
        CHILD_ENV,
        site.child_test(),
        site.fail_size(),
        preload,
    )
}

unsafe fn idle_monitor_cb(_change: *mut monitor_change, _data: *mut core::ffi::c_void) {}

fn run_item_site() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("monitor allocation runtime");
    let _entered = runtime.enter();
    let core = Box::new(CoreState::new());
    unsafe {
        log_add_level();
        log_open(c"events-monitor-allocation".as_ptr());
        let key = monitor_create_session(
            core::ptr::null_mut(),
            core.handle(),
            Some(idle_monitor_cb),
            core::ptr::null_mut(),
        );
        arm_interposer();
        monitor_add(
            core.handle(),
            key,
            c"item".as_ptr(),
            monitor_type::MONITOR_SESSION,
            -1,
            c"value".as_ptr(),
            0,
        );
        std::fs::write(PROCEEDED, b"1").expect("failed to record item allocation progress");
        monitor_destroy(core.handle(), key);
    }
}

fn run_target_site() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"events-monitor-allocation".as_ptr());
    }
    let mut targets = MonitorTargets::new();
    arm_interposer();
    let _ = unsafe { targets.observe(MonitorTargetKey { id: 37, idx: 11 }) };
    std::fs::write(PROCEEDED, b"1").expect("failed to record target allocation progress");
}

#[test]
fn item_room_child() {
    run_item_site();
}

#[test]
fn target_room_child() {
    run_target_site();
}

//! Exit behaviour of a hook monitor's own allocations when one is refused.
//!
//! A hook monitor used to be `xcalloc`ed with an `xstrdup`ed format, each of
//! which ended the process under its own diagnostic rather than leaving a
//! half-built subscription behind. Owning both natively keeps that policy, so
//! there are still exactly two allocations to keep it for.
//!
//! That is a process-level fact, so each case re-runs this test binary as a
//! child under the shared allocation interposer, which refuses exactly the one
//! reservation under test.

use std::mem::size_of;
use std::path::Path;
use std::process::Output;

use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

/// Length of the format a refused copy is asked to take. It is odd and unusual
/// so no unrelated allocation in the child matches it, and far from the size of
/// the hook monitor itself.
const FORMAT_SIZE: usize = 4093;

const CHILD_ENV: &str = "SOMA_EVENTS_HOOKS_MONITOR_ALLOC_FAILURE_CHILD";
const LOG_PREFIX: &str = "tmux-events-hooks-monitor-allocation-";
const PROCEEDED: &str = "proceeded";

#[derive(Clone, Copy)]
enum Site {
    /// The hook monitor's own copy of the format, the old `xstrdup`.
    Format,
    /// The hook monitor itself, the old `xcalloc(1, sizeof *hm)`.
    Parent,
}

const SITES: [Site; 2] = [Site::Format, Site::Parent];

impl Site {
    fn case(self) -> &'static str {
        match self {
            Self::Format => "format",
            Self::Parent => "parent",
        }
    }

    fn child_test(self) -> &'static str {
        match self {
            Self::Format => concat!(
                "events::hooks::hooks_monitor_tests::hooks_monitor_allocation_tests::",
                "format_child"
            ),
            Self::Parent => concat!(
                "events::hooks::hooks_monitor_tests::hooks_monitor_allocation_tests::",
                "parent_child"
            ),
        }
    }

    /// Byte count the interposer refuses. Both sites reserve exactly what they
    /// need, so this is also the size the diagnostic accounts for.
    fn fail_size(self) -> usize {
        match self {
            Self::Format => FORMAT_SIZE + 1,
            Self::Parent => size_of::<hooks_monitor>(),
        }
    }

    /// Text the refused reservation is fatal under, kept from the allocator C
    /// used at that step.
    fn expected_fatal(self) -> String {
        match self {
            Self::Format => "fatal: Cannot allocate memory: xstrdup".to_owned(),
            Self::Parent => format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                size_of::<hooks_monitor>()
            ),
        }
    }
}

#[test]
fn hook_monitor_format_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Format);
}

#[test]
fn hook_monitor_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Parent);
}

/// Negative control: the same children adding the same hook monitor with only
/// the interposer removed. Each path then finishes and records it, so the fatal
/// exits above are attributable to the injected failure rather than to the hook
/// monitor or the child harness.
#[test]
fn hook_monitor_allocation_paths_proceed_without_the_injected_failure() {
    for site in SITES {
        let run_root = new_run_root(&format!("events-hooks-monitor-control-{}", site.case()));

        let output = spawn(&run_root, site, None);
        let log = child_log(&run_root, LOG_PREFIX);

        assert_eq!(
            output.status.code(),
            Some(0),
            "{} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
            site.case(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(
            !log.contains("fatal:"),
            "{} control child reported a fatal without an injected failure:\n{log}",
            site.case(),
        );
        assert!(
            run_root.join(PROCEEDED).is_file(),
            "{} control child never reached the end of the production path",
            site.case(),
        );

        std::fs::remove_dir_all(&run_root)
            .expect("failed to clean the hook monitor control directory");
    }
}

fn prove_fatal(site: Site) {
    let run_root = new_run_root(&format!("events-hooks-monitor-{}", site.case()));
    let preload = compile_interposer(&run_root);

    let output = spawn(&run_root, site, Some(&preload));
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "{} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        site.case(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{} aborted in the allocator instead of exiting like fatal:\n{stderr}",
        site.case(),
    );
    assert_timestamped_fatal(&log, &site.expected_fatal());
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{} recorded progress after a refused allocation",
        site.case(),
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the hook monitor failure directory");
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

/// Adds one hook monitor in the child with the interposer already armed.
///
/// The option entry and every other allocation the first add needs are made
/// before arming, and the long format is built with spare capacity, so the only
/// reservations the armed add still makes are the format copy and the hook
/// monitor itself.
fn run_armed_add() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let _options = crate::app::server::server_message_tests::global_options_guard();
    let _events = crate::events::tests::registry_turn();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("hook monitor allocation runtime");
    let _entered = runtime.enter();
    let core = Box::new(CoreState::new());
    let handle = core.handle();

    let mut format = Vec::with_capacity(2 * FORMAT_SIZE);
    format.resize(FORMAT_SIZE, b'f');
    let format = CString::new(format).expect("the long format has no NUL");

    unsafe {
        log_add_level();
        log_open(c"events-hooks-monitor-allocation".as_ptr());
        let oo = options_create(::core::ptr::null_mut());
        add_hook_monitor_with_format(handle, oo, format.as_c_str());
        hooks_monitor_remove(oo, HOOK_NAME.as_ptr());

        arm_interposer();
        add_hook_monitor_with_format(handle, oo, format.as_c_str());

        std::fs::write(PROCEEDED, b"1").expect("failed to record hook monitor progress");
        hooks_monitor_remove(oo, HOOK_NAME.as_ptr());
        options_free(oo);
    }
}

/// The two children run the same path; which reservation is refused is the
/// size the parent armed the interposer with.
#[test]
fn format_child() {
    run_armed_add();
}

#[test]
fn parent_child() {
    run_armed_add();
}

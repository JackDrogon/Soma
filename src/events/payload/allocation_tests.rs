//! Exit behaviour of the payload's own allocations when one is refused.
//!
//! The payload used to build itself out of `xcalloc`, `xstrdup` and
//! `xvasprintf`, each of which ended the process under its own diagnostic
//! rather than leaving a half-built payload behind. The native storage keeps
//! that policy, and that is a process-level fact: every case re-runs this test
//! binary as a child under the shared allocation interposer, which refuses
//! exactly the one reservation under test once the setup before it has
//! succeeded.
//!
//! Each case has its own child test rather than its own environment variable,
//! so the parent never has to mutate its own environment to select one.

use std::mem::size_of;
use std::path::Path;
use std::process::Output;

use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

/// Bytes a refused string value carries. The length is odd and unusual so no
/// unrelated allocation in the child matches the message reservation.
const MESSAGE_SIZE: usize = 6173;

/// Length of the name a refused `xstrdup` is asked to copy, chosen for the same
/// reason.
const NAME_SIZE: usize = 4093;

const CHILD_ENV: &str = "SOMA_EVENT_PAYLOAD_ALLOC_FAILURE_CHILD";
const LOG_PREFIX: &str = "tmux-event-payload-allocation-";
const PROCEEDED: &str = "proceeded";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Site {
    /// The payload itself, the old `xcalloc(1, sizeof(struct event_payload))`.
    Payload,
    /// The vector that takes a new item, the old per-item `xcalloc`.
    Item,
    /// The payload's own copy of an item name, the old `xstrdup`.
    Name,
    /// A string value, the old `xvasprintf`.
    Value,
    /// The NUL-terminated buffer that value is handed out as. That is a second
    /// reservation, not the one the writer assembled.
    ValueNul,
}

const SITES: [Site; 5] = [
    Site::Payload,
    Site::Item,
    Site::Name,
    Site::Value,
    Site::ValueNul,
];

impl Site {
    fn case(self) -> &'static str {
        match self {
            Self::Payload => "payload",
            Self::Item => "item",
            Self::Name => "name",
            Self::Value => "value",
            Self::ValueNul => "value-nul",
        }
    }

    fn child_test(self) -> &'static str {
        match self {
            Self::Payload => "events::payload::allocation_tests::payload_child",
            Self::Item => "events::payload::allocation_tests::item_child",
            Self::Name => "events::payload::allocation_tests::name_child",
            Self::Value => "events::payload::allocation_tests::value_child",
            Self::ValueNul => "events::payload::allocation_tests::value_nul_child",
        }
    }

    /// Byte count the interposer refuses, which is the real reservation rather
    /// than the size the diagnostic quotes.
    fn fail_size(self) -> usize {
        match self {
            Self::Payload => size_of::<event_payload>(),
            Self::Item => item_reserve_malloc_size(),
            Self::Name => NAME_SIZE + 1,
            Self::Value => MESSAGE_SIZE,
            Self::ValueNul => MESSAGE_SIZE + 1,
        }
    }

    /// Text the refused reservation is fatal under, kept from the allocator C
    /// used at that step.
    fn expected_fatal(self) -> String {
        match self {
            Self::Payload => format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                size_of::<event_payload>()
            ),
            Self::Item => format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                size_of::<PayloadItem>()
            ),
            Self::Name => "fatal: Cannot allocate memory: xstrdup".to_owned(),
            Self::Value | Self::ValueNul => "fatal: Cannot allocate memory: xvasprintf".to_owned(),
        }
    }
}

/// Bytes the allocator sees when an empty item vector takes its first item. A
/// vector reserves a whole capacity, not the one element the diagnostic
/// reports.
fn item_reserve_malloc_size() -> usize {
    let mut probe = Vec::<PayloadItem>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for an empty payload");
    probe
        .capacity()
        .checked_mul(size_of::<PayloadItem>())
        .expect("item reserve size overflow")
}

#[test]
fn payload_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Payload);
}

#[test]
fn item_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Item);
}

#[test]
fn item_name_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Name);
}

#[test]
fn string_value_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Value);
}

#[test]
fn string_value_nul_buffer_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::ValueNul);
}

/// Negative control: the same children and the same payloads with only the
/// interposer removed. Each path then finishes and records it, so the fatal
/// exits above are attributable to the injected failure rather than to the
/// payload or the child harness.
#[test]
fn payload_allocation_paths_proceed_without_the_injected_failure() {
    for site in SITES {
        let run_root = new_run_root(&format!("event-payload-control-{}", site.case()));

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

        std::fs::remove_dir_all(&run_root).expect("failed to clean the payload control directory");
    }
}

fn prove_fatal(site: Site) {
    let run_root = new_run_root(&format!("event-payload-{}", site.case()));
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

    std::fs::remove_dir_all(&run_root).expect("failed to clean the payload failure directory");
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

/// Runs one case's production path in the child, arming the interposer only
/// once everything the case does not test already exists.
fn run_site(site: Site) {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"event-payload-allocation".as_ptr());
    }

    // Both payloads are built with spare capacity, before arming, so neither
    // their own buffers nor their lengths can be confused with the reservation
    // under test.
    let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
    text.resize(MESSAGE_SIZE, b'x');
    let mut name = Vec::with_capacity(2 * NAME_SIZE);
    name.resize(NAME_SIZE, b'n');
    let name = std::ffi::CString::new(name).expect("the long name has no NUL");

    unsafe {
        if site == Site::Payload {
            arm_interposer();
        }
        let ep = event_payload_create();

        match site {
            Site::Payload => {}
            Site::Item => {
                arm_interposer();
                event_payload_set_int(ep, c"item".as_ptr(), 1);
            }
            Site::Name => {
                arm_interposer();
                event_payload_set_int(ep, name.as_ptr(), 1);
            }
            Site::Value | Site::ValueNul => {
                arm_interposer();
                event_payload_set_string(ep, c"value".as_ptr(), |value| value.bytes(&text));
            }
        }

        std::fs::write(PROCEEDED, b"1").expect("failed to record payload allocation progress");
        event_payload_free(ep);
    }
}

#[test]
fn payload_child() {
    run_site(Site::Payload);
}

#[test]
fn item_child() {
    run_site(Site::Item);
}

#[test]
fn name_child() {
    run_site(Site::Name);
}

#[test]
fn value_child() {
    run_site(Site::Value);
}

#[test]
fn value_nul_child() {
    run_site(Site::ValueNul);
}

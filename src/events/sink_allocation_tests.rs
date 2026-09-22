//! Exit behaviour of a sink's own allocations when one is refused.
//!
//! A sink used to be `xcalloc`ed with an `xstrdup`ed name, each of which ended
//! the process under its own diagnostic rather than leaving a half-registered
//! sink behind. The native registry keeps that policy, and it now has three
//! allocations to keep it for: the name, the room the registry makes for one
//! more sink, and the sink itself.
//!
//! That is a process-level fact, so every case re-runs this test binary as a
//! child under the shared allocation interposer, which refuses exactly the one
//! reservation under test.

use std::mem::size_of;
use std::path::Path;
use std::process::Output;

use crate::app::log::{log_add_level, log_open};
use crate::events::hooks::hooks_add_event;
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

/// Length of the name a refused copy is asked to take. It is odd and unusual so
/// no unrelated allocation in the child matches it.
const NAME_SIZE: usize = 4093;

/// The name of the cases that do not test the name copy. It has to be short
/// enough that its own allocation cannot be confused with theirs.
const SHORT_NAME: &CStr = c"sink-alloc";

const CHILD_ENV: &str = "SOMA_EVENTS_SINK_ALLOC_FAILURE_CHILD";
const LOG_PREFIX: &str = "tmux-events-sink-allocation-";
const PROCEEDED: &str = "proceeded";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Site {
    /// The registry's own copy of the sink name, the old `xstrdup`.
    Name,
    /// The room the registry makes for one more sink, which the intrusive list
    /// it replaces did not need.
    Room,
    /// The sink itself, the old `xcalloc(1, sizeof(struct events_sink))`.
    Sink,
}

const SITES: [Site; 3] = [Site::Name, Site::Room, Site::Sink];

/// Which way into the registry the case takes. Both reach the same three
/// allocations, so a hook event has the same failure policy the sink it is made
/// of always had, and the dead node tmux would have allocated for it is gone
/// rather than replaced.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// A caller registering its own sink.
    AddSink,
    /// The registry recording a name as a hook event, through
    /// [`hooks_add_event`].
    AddHookEvent,
}

const ENTRIES: [Entry; 2] = [Entry::AddSink, Entry::AddHookEvent];

impl Entry {
    fn case(self) -> &'static str {
        match self {
            Self::AddSink => "sink",
            Self::AddHookEvent => "hook",
        }
    }
}

impl Site {
    fn case(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Room => "room",
            Self::Sink => "sink",
        }
    }

    fn child_test(self, entry: Entry) -> &'static str {
        match (entry, self) {
            (Entry::AddSink, Self::Name) => "events::sink_allocation_tests::name_child",
            (Entry::AddSink, Self::Room) => "events::sink_allocation_tests::room_child",
            (Entry::AddSink, Self::Sink) => "events::sink_allocation_tests::sink_child",
            (Entry::AddHookEvent, Self::Name) => "events::sink_allocation_tests::hook_name_child",
            (Entry::AddHookEvent, Self::Room) => "events::sink_allocation_tests::hook_room_child",
            (Entry::AddHookEvent, Self::Sink) => "events::sink_allocation_tests::hook_sink_child",
        }
    }

    /// Byte count the interposer refuses, which is the real reservation rather
    /// than the size the diagnostic quotes.
    fn fail_size(self) -> usize {
        match self {
            Self::Name => NAME_SIZE + 1,
            Self::Room => room_reserve_malloc_size(),
            Self::Sink => size_of::<events_sink>(),
        }
    }

    /// Text the refused reservation is fatal under, kept from the allocator C
    /// used at that step.
    fn expected_fatal(self) -> String {
        match self {
            Self::Name => "fatal: Cannot allocate memory: xstrdup".to_owned(),
            Self::Room => format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                size_of::<Box<events_sink>>()
            ),
            Self::Sink => format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                size_of::<events_sink>()
            ),
        }
    }
}

/// Bytes the allocator sees when an empty registry makes room for its first
/// sink. A vector reserves a whole capacity, not the one element the diagnostic
/// reports.
fn room_reserve_malloc_size() -> usize {
    let mut probe = Vec::<Box<events_sink>>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for an empty registry");
    probe
        .capacity()
        .checked_mul(size_of::<Box<events_sink>>())
        .expect("sink reserve size overflow")
}

#[test]
fn sink_name_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Name, Entry::AddSink);
}

#[test]
fn sink_room_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Room, Entry::AddSink);
}

#[test]
fn sink_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Sink, Entry::AddSink);
}

#[test]
fn hook_event_name_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Name, Entry::AddHookEvent);
}

#[test]
fn hook_event_room_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Room, Entry::AddHookEvent);
}

#[test]
fn hook_event_sink_allocation_failure_exits_like_fatal() {
    prove_fatal(Site::Sink, Entry::AddHookEvent);
}

/// Negative control: the same children registering the same sinks with only the
/// interposer removed. Each path then finishes and records it, so the fatal
/// exits above are attributable to the injected failure rather than to the
/// registry or the child harness.
#[test]
fn sink_allocation_paths_proceed_without_the_injected_failure() {
    for (entry, site) in ENTRIES
        .into_iter()
        .flat_map(|entry| SITES.into_iter().map(move |site| (entry, site)))
    {
        let run_root = new_run_root(&format!("events-{}-control-{}", entry.case(), site.case()));

        let output = spawn(&run_root, site, entry, None);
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

        std::fs::remove_dir_all(&run_root).expect("failed to clean the sink control directory");
    }
}

fn prove_fatal(site: Site, entry: Entry) {
    let run_root = new_run_root(&format!("events-{}-{}", entry.case(), site.case()));
    let preload = compile_interposer(&run_root);

    let output = spawn(&run_root, site, entry, Some(&preload));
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

    std::fs::remove_dir_all(&run_root).expect("failed to clean the sink failure directory");
}

fn spawn(run_root: &Path, site: Site, entry: Entry, preload: Option<&Path>) -> Output {
    run_child(
        run_root,
        CHILD_ENV,
        site.child_test(entry),
        site.fail_size(),
        preload,
    )
}

unsafe fn idle_cb(_name: *const c_char, _ep: *mut event_payload, _data: *mut c_void) {}

/// Registers one sink in the child with the interposer already armed, so the
/// only reservation that can be refused is the case's own.
fn run_site(site: Site, entry: Entry) {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"events-sink-allocation".as_ptr());
    }

    // The long name is built before arming, with spare capacity, so neither its
    // own buffer nor its length can be confused with the copy under test.
    let mut name = Vec::with_capacity(2 * NAME_SIZE);
    name.resize(NAME_SIZE, b'n');
    let name = CString::new(name).expect("the long name has no NUL");
    let name = match site {
        Site::Name => name.as_c_str(),
        Site::Room | Site::Sink => SHORT_NAME,
    };

    unsafe {
        arm_interposer();
        match entry {
            Entry::AddSink => {
                let sink = events_add_sink(name.as_ptr(), Some(idle_cb), ::core::ptr::null_mut());
                std::fs::write(PROCEEDED, b"1").expect("failed to record sink allocation progress");
                events_remove_sink(sink);
            }
            Entry::AddHookEvent => {
                // A hook event is the registry's own, so there is no handle to
                // give back and nothing else was allocated to account for.
                hooks_add_event(name.as_ptr());
                std::fs::write(PROCEEDED, b"1")
                    .expect("failed to record hook event allocation progress");
            }
        }
    }
}

#[test]
fn name_child() {
    run_site(Site::Name, Entry::AddSink);
}

#[test]
fn room_child() {
    run_site(Site::Room, Entry::AddSink);
}

#[test]
fn sink_child() {
    run_site(Site::Sink, Entry::AddSink);
}

#[test]
fn hook_name_child() {
    run_site(Site::Name, Entry::AddHookEvent);
}

#[test]
fn hook_room_child() {
    run_site(Site::Room, Entry::AddHookEvent);
}

#[test]
fn hook_sink_child() {
    run_site(Site::Sink, Entry::AddHookEvent);
}

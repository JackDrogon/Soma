const DRIVER: &str = include_str!("../src/app/driver.rs");
const PROC: &str = include_str!("../src/process/proc.rs");

const PROC_SEND_CALLERS: &[&str] = &[
    include_str!("../src/app/client.rs"),
    include_str!("../src/app/file.rs"),
    include_str!("../src/app/server_client.rs"),
    include_str!("../src/command/cmd_attach_session.rs"),
    include_str!("../src/command/cmd_new_session.rs"),
];
const PROC_ADD_PEER_CALLERS: &[&str] = &[
    include_str!("../src/app/client.rs"),
    include_str!("../src/app/server_client.rs"),
];
const JOB_RUN_CALLERS: &[&str] = &[
    include_str!("../src/command/cmd_if_shell.rs"),
    include_str!("../src/command/cmd_run_shell.rs"),
    include_str!("../src/format/mod.rs"),
    include_str!("../src/ui/popup.rs"),
    include_str!("../src/ui/window_copy.rs"),
];

fn function<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing function: {signature}"));
    let body_start = source[start..]
        .find('{')
        .map(|offset| start + offset)
        .unwrap_or_else(|| panic!("missing function body: {signature}"));
    let mut depth = 0usize;

    for (offset, character) in source[body_start..].char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..body_start + offset + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unterminated function: {signature}");
}

#[test]
fn io_context_is_a_narrow_borrow_from_driver_owned_state() {
    assert!(DRIVER.contains("pub(crate) struct IoState {"));
    assert!(DRIVER.contains("resources: IoResources,"));
    assert!(DRIVER.contains("deadlines: Deadlines,"));
    assert!(DRIVER.contains("pub(crate) struct IoContext<'a> {"));
    assert!(DRIVER.contains("resources: &'a mut IoResources,"));
    assert!(DRIVER.contains("deadlines: &'a mut Deadlines,"));

    let context = function(DRIVER, "pub(crate) fn context(");
    assert!(context.contains("resources: &mut self.resources"));
    assert!(context.contains("deadlines: &mut self.deadlines"));
    assert!(!DRIVER.contains("impl Default for IoContext"));
    assert!(!DRIVER.contains("static "));
    assert!(!DRIVER.contains("thread_local!"));
}

#[test]
fn core_step_and_continuation_id_are_canonical_and_drive_proc_dispatch() {
    assert_eq!(DRIVER.matches("pub(crate) enum CoreStep").count(), 1);
    assert_eq!(
        DRIVER
            .matches("pub(crate) struct PendingContinuationId")
            .count(),
        1
    );
    assert!(DRIVER.contains("Pending(PendingContinuationId)"));

    let dispatch = function(PROC, "pub(crate) unsafe fn proc_dispatch_peer_message(");
    assert!(dispatch.contains("dispatchcb"));
    assert!(dispatch.contains("CoreStep::Complete"));
    for forbidden in ["imsgbuf_read_event", "imsgbuf_write_event", "event_add("] {
        assert!(
            !dispatch.contains(forbidden),
            "business dispatch contains readiness operation `{forbidden}`"
        );
    }

    let callback = function(PROC, "unsafe fn proc_dispatch_owned_message(");
    assert!(callback.contains("proc_dispatch_peer_message("));
    assert!(!callback.contains("event_add("));
}

#[test]
fn proc_and_job_callers_use_direct_rust_imports() {
    for caller in PROC_SEND_CALLERS {
        assert!(caller.contains("crate::process::proc"));
        assert!(caller.contains("proc_send"));
        assert!(!caller.contains("unsafe fn proc_send("));
        assert!(!caller.contains("pub struct msgtype"));
    }
    for caller in PROC_ADD_PEER_CALLERS {
        assert!(caller.contains("proc_add_peer"));
        assert!(!caller.contains("unsafe fn proc_add_peer("));
    }
    for caller in JOB_RUN_CALLERS {
        // job_run may be imported alone or in a (possibly multi-line) grouped
        // `use crate::process::job::{..}` statement.
        let imported = caller
            .match_indices("use crate::process::job::")
            .any(|(start, _)| {
                let statement = &caller[start..];
                let end = statement.find(';').unwrap_or(statement.len());
                statement[..end]
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|word| word == "job_run")
            });
        assert!(
            imported,
            "job_run is not imported directly from crate::process::job"
        );
        assert!(!caller.contains("unsafe fn job_run("));
    }

    assert!(PROC.contains("pub unsafe fn proc_send("));
    assert!(PROC.contains("pub unsafe fn proc_add_peer("));
    let job = include_str!("../src/process/job.rs");
    assert!(job.contains("pub unsafe fn job_run("));
    for source in [DRIVER, PROC, job] {
        assert!(!source.contains("thread_local!"));
        assert!(!source.contains("std::sync::mpsc"));
    }
}

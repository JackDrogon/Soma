const JOB: &str = include_str!("../src/process/job.rs");
const FILE: &str = include_str!("../src/app/file.rs");
const DRIVER: &str = include_str!("../src/app/driver.rs");
const IO: &str = include_str!("../src/runtime/io.rs");
const FORMAT: &str = include_str!("../src/format/mod.rs");
const POPUP: &str = include_str!("../src/ui/popup.rs");
const RUN_SHELL: &str = include_str!("../src/command/cmd_run_shell.rs");
const IF_SHELL: &str = include_str!("../src/command/cmd_if_shell.rs");
const INPUT: &str = include_str!("../src/terminal/input.rs");
const INPUT_KEYS: &str = include_str!("../src/terminal/input_keys.rs");

#[test]
fn job_parent_and_io_are_native_owned() {
    assert!(JOB.contains("Box::new(job"));
    assert!(JOB.contains("UnregisteredResource::Stream"));
    assert!(JOB.contains("UnregisteredResource::Fd"));
    assert!(IO.contains("Rc::try_unwrap"));
    assert!(JOB.contains("JOB_KEEPWRITE"));
    assert!(JOB.contains("PendingContinuationId"));
    assert!(JOB.contains("JobControl::Handoff"));
    assert!(JOB.contains("output: Vec<u8>"));
    assert!(!JOB.contains("bufferevent_new("));
    assert!(!JOB.contains("bufferevent_free("));
    assert!(!JOB.contains("xcalloc(1 as size_t, ::core::mem::size_of::<job>()"));
    assert!(!JOB.contains("pub unsafe extern \"C\" fn job_transfer"));
}

#[test]
fn client_file_parent_and_io_are_native_owned() {
    assert!(FILE.contains("Box::into_raw(Box::new(client_file"));
    assert!(FILE.contains("OwnedFd"));
    assert!(FILE.contains("FdClass::Immediate"));
    assert!(FILE.contains("ImmediateRead"));
    assert!(FILE.contains("ImmediateWrite"));
    assert!(FILE.contains("file_immediate_read_turn"));
    assert!(FILE.contains("file_immediate_write_turn"));
    assert!(!FILE.contains("bufferevent_new("));
    assert!(!FILE.contains("event_once("));
    assert!(!FILE.contains("xcalloc(1 as size_t, ::core::mem::size_of::<client_file>()"));
}

#[test]
fn job_and_file_tasks_publish_owned_events_without_parent_pointers() {
    assert!(DRIVER.contains("JobDriverEvent"));
    assert!(DRIVER.contains("FileDriverEvent"));
    assert!(!JOB.contains("*mut IoContext"));
    assert!(!FILE.contains("*mut IoContext"));
    assert!(!JOB.contains("thread_local!"));
    assert!(!FILE.contains("thread_local!"));
}

#[test]
fn actual_job_callers_use_direct_byte_interfaces() {
    for caller in [FORMAT, POPUP, RUN_SHELL, IF_SHELL] {
        assert!(!caller.contains("unsafe fn job_"));
        assert!(!caller.contains("job_get_event("));
    }
    assert!(POPUP.contains("job_write("));
    assert!(RUN_SHELL.contains("job_take_output("));
    assert!(!POPUP.contains("soma_bufferevent_new"));
    assert!(!POPUP.contains("parser_event"));
    assert!(!INPUT_KEYS.contains("soma_bufferevent_new"));
    assert!(INPUT_KEYS.contains("InputKeyOutput::Bytes"));
    assert!(INPUT.contains("input_init_bytes"));
    assert!(INPUT.contains("input_take_replies"));
}

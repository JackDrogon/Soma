use std::process::Command;

use crate::app::core::CoreState;
use crate::app::log::{log_add_level, log_open};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

use super::{
    INPUT_CTX_ALIGNMENT, InputContextAllocation, input_deadline_state, input_free,
    input_free_request, input_init, input_make_request, input_request_type,
};

const INPUT_ALLOC_FAILURE_CHILD_ENV: &str = "SOMA_INPUT_ALLOC_FAILURE_CHILD";
const INPUT_ALLOC_FAILURE_CHILD_TEST: &str =
    "terminal::input::input_allocation_tests::input_ctx_allocation_failure_child";

#[test]
fn input_context_box_is_aligned_zeroed_and_unregisters_on_drop() {
    let core = Box::new(CoreState::new());
    let handle = core.handle();
    let allocation = unsafe { InputContextAllocation::new(handle) };
    let context = &raw const allocation.context;
    assert_eq!(context.addr() % INPUT_CTX_ALIGNMENT, 0);
    let bytes = unsafe {
        core::slice::from_raw_parts(
            context.cast::<u8>(),
            core::mem::size_of_val(&allocation.context),
        )
    };
    assert!(bytes.iter().all(|byte| *byte == 0));
    assert_eq!(unsafe { handle.input_context_count() }, 1);
    drop(allocation);
    assert_eq!(unsafe { handle.input_context_count() }, 0);
}

#[test]
fn input_context_is_the_aligned_allocation_prefix() {
    assert_eq!(INPUT_CTX_ALIGNMENT, 64);
    assert_eq!(core::mem::offset_of!(InputContextAllocation, context), 0);
}

#[test]
fn input_request_box_lifecycle_preserves_parser_queue_and_deadline_cleanup() {
    let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
    let _entered = runtime.enter();
    let core = Box::new(CoreState::new());
    let handle = core.handle();
    let input = unsafe {
        input_init(
            handle,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    let owner = DeadlineOwner::Input(unsafe { input_deadline_state(input) }.owner);

    let request = unsafe { input_make_request(input, input_request_type::INPUT_REQUEST_QUEUE) };
    assert_eq!(unsafe { (*input).request_count }, 1);
    assert_eq!(unsafe { (*input).requests.tqh_first }, request);
    assert_eq!(unsafe { handle.deadline_count() }, 1);
    assert!(unsafe { handle.is_armed(owner, DeadlineKind::InputRequest) });

    unsafe { input_free_request(request) };
    assert_eq!(unsafe { (*input).request_count }, 0);
    assert!(unsafe { (*input).requests.tqh_first }.is_null());
    assert_eq!(unsafe { (*input).requests.tqh_last }, unsafe {
        &raw mut (*input).requests.tqh_first
    });

    unsafe { input_free(input) };
    assert_eq!(unsafe { handle.input_context_count() }, 0);
    assert_eq!(unsafe { handle.deadline_count() }, 0);
}

#[test]
fn input_ctx_allocation_failure_preserves_xcalloc_fatal_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let run_root = root.join("_ref/tmp").join(format!(
        "input-posix-memalign-failure-{}",
        std::process::id()
    ));
    std::fs::create_dir(&run_root).expect("failed to create allocation-failure test directory");
    let preload = run_root.join("input-posix-memalign-failure.so");
    let compile = Command::new("/usr/bin/timeout")
        .args([
            "--kill-after=1s",
            "10s",
            "cc",
            "-shared",
            "-fPIC",
            "-Werror",
        ])
        .arg(format!(
            "-DINPUT_CTX_SIZE={}",
            core::mem::size_of::<InputContextAllocation>()
        ))
        .arg(root.join("tests/fixtures/input_posix_memalign_failure.c"))
        .arg("-o")
        .arg(&preload)
        .output()
        .expect("failed to launch cc for allocation-failure interposer");
    assert!(
        compile.status.success(),
        "failed to compile allocation-failure interposer:\n{}",
        String::from_utf8_lossy(&compile.stderr),
    );

    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let output = Command::new("/usr/bin/timeout")
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(executable)
        .args([
            "--exact",
            INPUT_ALLOC_FAILURE_CHILD_TEST,
            "--nocapture",
            "--test-threads=1",
        ])
        .env(INPUT_ALLOC_FAILURE_CHILD_ENV, "1")
        .env("LD_PRELOAD", &preload)
        .env("LC_ALL", "C")
        .current_dir(&run_root)
        .output()
        .expect("failed to launch allocation-failure child");
    let log_path = std::fs::read_dir(&run_root)
        .expect("failed to inspect allocation-failure test directory")
        .map(|entry| {
            entry
                .expect("failed to inspect allocation-failure artifact")
                .path()
        })
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tmux-input-allocation-"))
        })
        .expect("allocation failure did not produce a fatal log");
    let fatal_log = std::fs::read_to_string(log_path).expect("failed to read allocation fatal log");
    assert!(
        output.status.code() == Some(1),
        "allocation failure was not fatal: {}\n{fatal_log}",
        output.status,
    );
    let expected = format!(
        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
        core::mem::size_of::<InputContextAllocation>(),
    );
    assert!(
        fatal_log.contains(&expected),
        "allocation failure did not preserve errno and fatal text:\n{fatal_log}",
    );
    std::fs::remove_dir_all(&run_root).expect("failed to clean allocation-failure test directory");
}

#[test]
fn input_ctx_allocation_failure_child() {
    if std::env::var_os(INPUT_ALLOC_FAILURE_CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"input-allocation".as_ptr());
    }
    let core = Box::new(CoreState::new());
    // The injected first allocation must fail before any event backend is touched.
    let input = unsafe {
        input_init(
            core.handle(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    unsafe { input_free(input) };
    panic!("input_init returned after injected posix_memalign failure");
}

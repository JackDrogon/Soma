use std::cell::Cell;
use std::mem::MaybeUninit;

use crate::app::core::CoreState;
use crate::mux::model::{ClientFileKey, ClientKey, FileScope};
use crate::runtime::slots::GenerationalKey;

use super::*;

fn printable_client(core: CoreHandle, model_key: ClientKey) -> Box<MaybeUninit<client>> {
    let mut storage = Box::new(MaybeUninit::<client>::zeroed());
    unsafe {
        let c = storage.as_mut_ptr();
        (*c).flags = 0;
        (*c).core_handle = Some(core);
        (*c).model_key = Some(model_key);
        (*c).peer = core::ptr::null_mut();
        (*c).references = 1;
    }
    storage
}

unsafe fn insert_stream(
    core: CoreHandle,
    scope: FileScope,
    stream: core::ffi::c_int,
) -> ClientFileKey {
    let file = Box::new(client_file::new(
        core,
        scope,
        core::ptr::null_mut(),
        core::ptr::null_mut(),
        stream,
        None,
        core::ptr::null_mut(),
    ));
    core.with_registry(|registry| {
        registry
            .try_insert_client_file(scope, stream, file)
            .unwrap_or_else(|_| panic!("stream {stream} insertion failed"))
    })
}

unsafe fn queued_bytes(core: CoreHandle, key: ClientFileKey) -> Vec<u8> {
    file_state(file_pointer(core, key).expect("queued client file disappeared"))
        .buffer
        .as_bytes()
        .to_vec()
}

/// `file_can_print` is checked before the builder runs, so a client that cannot
/// take output never allocates a message.
#[test]
fn formatted_print_does_not_run_the_builder_when_the_client_cannot_print() {
    let ran = Cell::new(false);
    unsafe {
        file_print_fmt(core::ptr::null_mut(), |_| ran.set(true));
        file_error_fmt(core::ptr::null_mut(), |_| ran.set(true));
    }
    assert!(!ran.get());
}

#[test]
fn attached_dead_or_control_clients_skip_formatting() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let model_key = ClientKey::from_parts(1, 1).unwrap();
    let mut storage = printable_client(core, model_key);
    let c = storage.as_mut_ptr();
    let ran = Cell::new(false);

    unsafe {
        for flag in [CLIENT_ATTACHED, CLIENT_DEAD, CLIENT_CONTROL] {
            ran.set(false);
            (*c).flags = flag as uint64_t;
            file_print_fmt(c, |_| ran.set(true));
            file_error_fmt(c, |_| ran.set(true));
            assert!(
                !ran.get(),
                "flag {flag:#x} must skip formatting before any message is built"
            );
        }
    }
}

/// Formatted stdout lands on stream 1, formatted stderr on stream 2, and a
/// newline is the exact byte `\n`. A null peer leaves the bytes queued, which
/// is what lets the test observe them.
#[test]
fn formatted_print_and_error_use_stdout_and_stderr_streams() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let model_key = ClientKey::from_parts(1, 1).unwrap();
    let scope = FileScope::Client(model_key);
    let stdout = unsafe { insert_stream(core, scope, 1) };
    let stderr = unsafe { insert_stream(core, scope, 2) };
    let mut storage = printable_client(core, model_key);
    let c = storage.as_mut_ptr();
    let text = b"hello\xff\0";

    unsafe {
        file_print_fmt(c, |message| {
            message.c_str(text.as_ptr().cast());
            message.bytes(b"\n");
        });
        file_error_fmt(c, |message| {
            message.c_str(text.as_ptr().cast());
            message.bytes(b"\n");
        });
    }

    assert_eq!(unsafe { queued_bytes(core, stdout) }, b"hello\xff\n");
    assert_eq!(unsafe { queued_bytes(core, stderr) }, b"hello\xff\n");
}

/// Formatted messages end at the first NUL, the way `xvasprintf` produced a C
/// string. `file_print_buffer` keeps the raw length, including embedded NULs.
#[test]
fn formatted_messages_truncate_at_nul_while_print_buffer_keeps_it() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let model_key = ClientKey::from_parts(1, 1).unwrap();
    let scope = FileScope::Client(model_key);
    let formatted = unsafe { insert_stream(core, scope, 1) };
    let mut storage = printable_client(core, model_key);
    let c = storage.as_mut_ptr();

    unsafe {
        file_print_fmt(c, |message| {
            message.bytes(b"head");
            message.narrow_char(0);
            message.bytes(b"tail\n");
        });
    }
    assert_eq!(unsafe { queued_bytes(core, formatted) }, b"head");

    let raw = b"head\0tail";
    unsafe {
        file_state_mut(file_pointer(core, formatted).unwrap())
            .buffer
            .drain(4);
        file_print_buffer(
            c,
            raw.as_ptr().cast::<core::ffi::c_void>().cast_mut(),
            raw.len(),
        );
    }
    assert_eq!(unsafe { queued_bytes(core, formatted) }, raw);
}

/// Shutdown is checked after formatting, matching the C path: the builder still
/// runs, but nothing is enqueued.
#[test]
fn shutdown_formats_then_drops_the_message() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let model_key = ClientKey::from_parts(1, 1).unwrap();
    let scope = FileScope::Client(model_key);
    let stdout = unsafe { insert_stream(core, scope, 1) };
    let mut storage = printable_client(core, model_key);
    let c = storage.as_mut_ptr();
    let ran = Cell::new(false);

    unsafe {
        core.begin_shutdown();
        file_print_fmt(c, |message| {
            ran.set(true);
            message.bytes(b"hello\n");
        });
    }

    assert!(ran.get());
    assert!(unsafe { queued_bytes(core, stdout) }.is_empty());
}

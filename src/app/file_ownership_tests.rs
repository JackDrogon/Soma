use std::cell::Cell;

use crate::app::core::CoreState;
use crate::mux::model::{ClientKey, FileScope};
use crate::runtime::slots::GenerationalKey;

use super::*;

struct CallbackFixture {
    calls: Cell<usize>,
    error: Cell<i32>,
    current: Cell<Option<ClientFileKey>>,
    next: Cell<Option<ClientFileKey>>,
    cancel_reached_owner: Cell<bool>,
    same_reentry_accepted: Cell<bool>,
}

impl CallbackFixture {
    fn new() -> Self {
        Self {
            calls: Cell::new(0),
            error: Cell::new(0),
            current: Cell::new(None),
            next: Cell::new(None),
            cancel_reached_owner: Cell::new(false),
            same_reentry_accepted: Cell::new(false),
        }
    }
}

unsafe fn record_completion(
    core: CoreHandle,
    _client: *mut client,
    _path: *const core::ffi::c_char,
    error: core::ffi::c_int,
    closed: core::ffi::c_int,
    _buffer: &[u8],
    data: *mut core::ffi::c_void,
) -> usize {
    assert_eq!(closed, 1);
    let fixture = &*(data.cast::<CallbackFixture>());
    fixture.calls.set(fixture.calls.get() + 1);
    fixture.error.set(error);
    let current = fixture.current.get().unwrap();
    file_cancel(core, current);
    fixture
        .cancel_reached_owner
        .set(core.with_registry(|registry| {
            registry
                .client_file(current)
                .is_some_and(|file| file.state.closed)
        }));
    fixture
        .same_reentry_accepted
        .set(file_fire_done(core, current, EIO));
    if let Some(next) = fixture.next.get() {
        file_fire_done(core, next, EIO);
    }
    0
}

unsafe fn create_file(
    core: CoreHandle,
    stream: core::ffi::c_int,
    fixture: &CallbackFixture,
) -> ClientFileKey {
    file_create_with_peer(
        core,
        core::ptr::null_mut(),
        stream,
        Some(record_completion),
        (fixture as *const CallbackFixture).cast_mut().cast(),
    )
}

#[test]
fn repeated_terminal_request_preserves_first_error_and_releases_once() {
    let mut owner = Box::new(CoreState::new());
    let core = owner.handle();
    let fixture = CallbackFixture::new();
    let key = unsafe { create_file(core, 3, &fixture) };
    fixture.current.set(Some(key));

    unsafe {
        assert!(file_fire_done(core, key, ENOMEM));
        assert!(!file_fire_done(core, key, 0));
    }
    let mut remaining = owner.file_done_turn_cutoff(64);
    assert_eq!(remaining, 1);
    let queued = owner.pop_file_done(&mut remaining).unwrap();
    assert!(unsafe { file_deliver_completion(core, queued) });

    assert_eq!(fixture.calls.get(), 1);
    assert_eq!(fixture.error.get(), ENOMEM);
    assert!(fixture.cancel_reached_owner.get());
    assert!(!fixture.same_reentry_accepted.get());
    assert!(unsafe { core.with_registry(|registry| registry.client_file(key).is_none()) });
    assert!(!unsafe { file_deliver_completion(core, key) });
}

#[test]
fn callback_reentry_inherits_core_and_waits_for_the_next_cutoff() {
    let mut owner = Box::new(CoreState::new());
    let core = owner.handle();
    let first_fixture = CallbackFixture::new();
    let second_fixture = CallbackFixture::new();
    let first = unsafe { create_file(core, 3, &first_fixture) };
    let second = unsafe { create_file(core, 4, &second_fixture) };
    first_fixture.current.set(Some(first));
    first_fixture.next.set(Some(second));
    second_fixture.current.set(Some(second));
    unsafe { file_fire_done(core, first, 0) };

    let mut cutoff = owner.file_done_turn_cutoff(1);
    let queued = owner.pop_file_done(&mut cutoff).unwrap();
    assert!(unsafe { file_deliver_completion(core, queued) });
    assert_eq!(owner.pop_file_done(&mut cutoff), None);
    assert_eq!(first_fixture.calls.get(), 1);
    assert_eq!(second_fixture.calls.get(), 0);

    let mut next_cutoff = owner.file_done_turn_cutoff(64);
    let queued = owner.pop_file_done(&mut next_cutoff).unwrap();
    assert!(unsafe { file_deliver_completion(core, queued) });
    assert_eq!(second_fixture.calls.get(), 1);
    assert_eq!(second_fixture.error.get(), EIO);
}

#[test]
fn scoped_indexes_allow_equal_streams_without_cross_core_ownership() {
    let first_owner = Box::new(CoreState::new());
    let second_owner = Box::new(CoreState::new());
    let first_core = first_owner.handle();
    let second_core = second_owner.handle();
    let first_fixture = CallbackFixture::new();
    let second_fixture = CallbackFixture::new();
    let first = unsafe { create_file(first_core, 3, &first_fixture) };
    let second = unsafe { create_file(second_core, 3, &second_fixture) };

    assert_eq!(
        unsafe { file_key(first_core, FileScope::Role, 3) },
        Some(first)
    );
    assert_eq!(
        unsafe { file_key(second_core, FileScope::Role, 3) },
        Some(second)
    );
    assert_ne!(
        unsafe { file_pointer(first_core, first).unwrap() },
        unsafe { file_pointer(second_core, second).unwrap() }
    );

    let client_scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
    let client_file = Box::new(client_file::new(
        first_core,
        client_scope,
        core::ptr::null_mut(),
        core::ptr::null_mut(),
        3,
        None,
        core::ptr::null_mut(),
    ));
    let client_key = unsafe {
        first_core.with_registry(|registry| {
            registry
                .try_insert_client_file(client_scope, 3, client_file)
                .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
        })
    };
    assert_eq!(
        unsafe { file_key(first_core, client_scope, 3) },
        Some(client_key)
    );
    assert_eq!(
        unsafe { file_key(first_core, FileScope::Role, 3) },
        Some(first)
    );
}

#[test]
fn client_scoped_pending_push_is_retried_by_global_dispatch() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
    let file = Box::new(client_file::new(
        core,
        scope,
        core::ptr::null_mut(),
        core::ptr::null_mut(),
        1,
        None,
        core::ptr::null_mut(),
    ));
    let key = unsafe {
        core.with_registry(|registry| {
            registry
                .try_insert_client_file(scope, 1, file)
                .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
        })
    };
    unsafe {
        let cf = file_pointer(core, key).unwrap();
        file_append_or_fatal(cf, b"blocked");
        file_push(core, key);
        assert!(file_state(cf).push_pending);
        assert_eq!(file_state(cf).buffer.len(), 7);

        // Make the retry observable without manufacturing a production peer:
        // a dispatched retry clears the marker when no bytes remain.
        file_state_mut(cf).buffer.drain(7);
        file_retry_pending_pushes(core);
        assert!(!file_state(cf).push_pending);
    }
}

/// A pollable write hands its chunks to a task over a bounded channel, so what
/// stays in the file's own backlog is exactly what the channel could not take
/// yet -- and it is the file's to report. Nothing reported it before.
///
/// `unwritten` is deliberately larger than the backlog here, because that is
/// what it looks like in practice: it also spans the chunks the channel and
/// the task are holding, each of which already answers for itself. Adding it
/// on top would report those chunks a second time.
#[test]
fn a_pollable_write_backlog_is_reported_once_and_unwritten_adds_nothing() {
    let runtime =
        crate::runtime::build_current_thread().expect("failed to build the file census runtime");
    let local = tokio::task::LocalSet::new();
    runtime.block_on(local.run_until(async {
        let mut state = crate::app::driver::IoState::default();
        let core = state.context().core_handle();
        let scope = FileScope::Role;
        let file = Box::new(client_file::new(
            core,
            scope,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            9,
            None,
            core::ptr::null_mut(),
        ));
        let key = unsafe {
            core.with_registry(|registry| {
                registry
                    .try_insert_client_file(scope, 9, file)
                    .unwrap_or_else(|_| panic!("role-scoped insertion failed"))
            })
        };
        let cf = unsafe { file_pointer(core, key) }.expect("the inserted file disappeared");

        let start = crate::runtime::census::collect(&mut state.context()).payload_bytes;

        let (endpoint, _peer) =
            std::os::unix::net::UnixStream::pair().expect("failed to create a socket pair");
        endpoint
            .set_nonblocking(true)
            .expect("failed to make the file census endpoint nonblocking");
        let mut io = state.context();
        let resource = io
            .resources_mut()
            .try_register(
                UnregisteredResource::fd(OwnedFd::from(endpoint)),
                ModelLink::File(9),
            )
            .expect("failed to register the file census endpoint");
        let source = io
            .resources()
            .source(resource)
            .expect("the registered endpoint lost its epoch");
        let (output, _output_receiver) = file_output_channel();
        let (cancel, _cancel_receiver) = watch::channel(false);
        let mut backlog = VecDeque::new();
        backlog.push_back(vec![b'w'; 48]);
        backlog.push_back(vec![b'w'; 16]);
        unsafe {
            file_state_mut(cf).io = Some(ClientFileIo::PollableWrite {
                resource,
                source,
                output: Some(output),
                cancel,
                backlog,
                close_requested: false,
                // Two more chunks are already with the channel and the task.
                unwritten: 64 + 100,
            });
        }

        let reported = crate::runtime::census::collect(&mut state.context());
        assert_eq!(
            reported.payload_bytes - start,
            64,
            "only the chunks the file still holds are its own to report"
        );
    }));
}

#[test]
fn canceled_or_live_operations_keep_the_upstream_dead_client_predicate() {
    assert!(file_callback_allowed(false, None));
    assert!(file_callback_allowed(false, Some(0)));
    assert!(!file_callback_allowed(false, Some(CLIENT_DEAD as u64)));
    assert!(file_callback_allowed(true, Some(CLIENT_DEAD as u64)));
}

#[test]
fn shutdown_delivers_pending_completion_once_and_empties_owner_registry() {
    let mut owner = Box::new(CoreState::new());
    let core = owner.handle();
    let fixture = CallbackFixture::new();
    let key = unsafe { create_file(core, 3, &fixture) };
    fixture.current.set(Some(key));

    unsafe { file_shutdown_owner_without_io(core, key) };
    let mut remaining = owner.file_done_turn_cutoff(64);
    assert_eq!(owner.pop_file_done(&mut remaining), Some(key));
    assert!(unsafe { file_deliver_completion(core, key) });

    assert_eq!(fixture.calls.get(), 1);
    assert_eq!(fixture.error.get(), EINTR);
    assert_eq!(
        unsafe { core.with_registry(|registry| registry.client_file_keys_all().count()) },
        0
    );
    assert!(!unsafe { file_deliver_completion(core, key) });
}

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::rc::Rc;

use core::ffi::{c_char, c_int, c_short, c_void};

use super::*;

struct ActiveBackend {
    backend: Rc<Backend>,
}

impl ActiveBackend {
    fn new() -> io::Result<Self> {
        shutdown();
        let backend = Backend::new()?;
        ACTIVE.with(|active| *active.borrow_mut() = Some(Rc::clone(&backend)));
        Ok(Self { backend })
    }
}

impl Drop for ActiveBackend {
    fn drop(&mut self) {
        shutdown();
    }
}

fn socketpair() -> io::Result<(UnixStream, UnixStream)> {
    let (left, right) = UnixStream::pair()?;
    left.set_nonblocking(true)?;
    right.set_nonblocking(true)?;
    Ok((left, right))
}

#[test]
fn buffered_io_without_fd_keeps_buffer_only_mode_available() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let buffered_io = unsafe {
        soma_bufferevent_new(-1, None, None, None, std::ptr::null_mut())
    };

    assert!(!buffered_io.is_null());
    assert_eq!(active.backend.objects.borrow().len(), 3);
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ | EV_WRITE) }, 0);
    unsafe { soma_bufferevent_free(buffered_io) };
    assert_eq!(active.backend.objects.borrow().len(), 0);
    Ok(())
}

#[derive(Default)]
struct CallbackRecord {
    reads: usize,
    writes: usize,
    events: Vec<c_short>,
}

unsafe extern "C" fn record_read(_: *mut bufferevent, argument: *mut c_void) {
    unsafe { (*argument.cast::<CallbackRecord>()).reads += 1 };
}

unsafe extern "C" fn record_write(_: *mut bufferevent, argument: *mut c_void) {
    unsafe { (*argument.cast::<CallbackRecord>()).writes += 1 };
}

unsafe extern "C" fn record_event(
    _: *mut bufferevent,
    events: c_short,
    argument: *mut c_void,
) {
    unsafe { (*argument.cast::<CallbackRecord>()).events.push(events) };
}

#[derive(Default)]
struct OrderedReadRecord {
    trace: Vec<char>,
    events: Vec<c_short>,
    event_errno: c_int,
    free_on_data: bool,
}

unsafe extern "C" fn record_ordered_read(
    buffered_io: *mut bufferevent,
    argument: *mut c_void,
) {
    let record = unsafe { &mut *argument.cast::<OrderedReadRecord>() };
    record.trace.push('D');
    if record.free_on_data {
        unsafe { soma_bufferevent_free(buffered_io) };
    }
}

unsafe extern "C" fn record_ordered_event(
    _: *mut bufferevent,
    events: c_short,
    argument: *mut c_void,
) {
    let record = unsafe { &mut *argument.cast::<OrderedReadRecord>() };
    record.trace.push('E');
    record.events.push(events);
    record.event_errno = unsafe { *__errno_location() };
}

unsafe extern "C" fn add_printf(
    buffer: *mut evbuffer,
    format: *const c_char,
    mut arguments: ...,
) -> c_int {
    unsafe { soma_evbuffer_add_vprintf(buffer, format, arguments.clone()) }
}

fn buffer_bytes(buffer: *mut evbuffer) -> Vec<u8> {
    let length = unsafe { soma_evbuffer_get_length(buffer) };
    if length == 0 {
        return Vec::new();
    }
    let pointer = unsafe { soma_evbuffer_pullup(buffer, -1) };
    assert!(!pointer.is_null());
    unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec()
}

fn assert_later_terminal_turn(
    active: &ActiveBackend,
    buffered_io: *mut bufferevent,
    case: &str,
) -> io::Result<()> {
    let sidecar = active
        .backend
        .buffered_io(unsafe { (*buffered_io).token })
        .expect("buffered I/O disappeared before its terminal turn");
    let owner = sidecar.bridge.owner(BufferDirection::Input);
    active.backend.host.watch_idle_snapshot_for_test(&owner);

    let outcome = active.backend.host.event_loop(WaitMode::NonBlock)?;
    if outcome == LoopOutcome::Idle {
        let state = sidecar.state.borrow();
        let terminal = state.read_terminal.as_ref().map(|(condition, error)| {
            (
                *condition,
                error
                    .as_ref()
                    .map(|error| (error.kind(), error.raw_os_error())),
            )
        });
        eprintln!(
            "pending-terminal-idle case={case} snapshot={:?} read_terminal={terminal:?} state_armed={} host_pending={} read_attempt_trace={:?} trace_truncated={}",
            active.backend.host.last_idle_snapshot_for_test(),
            state.armed,
            active.backend.host.pending(&owner, EV_READ | super::super::reactor::EV_TIMEOUT),
            state.read_attempt_trace.entries(),
            state.read_attempt_trace.truncated,
        );
    }
    assert_eq!(outcome, LoopOutcome::Dispatched);
    Ok(())
}

#[test]
fn direct_output_mutation_schedules_write_and_empty_enable_completes_once() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (stream, mut peer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            Some(record_read),
            Some(record_write),
            Some(record_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    let output = unsafe { soma_bufferevent_get_output(buffered_io) };
    assert_eq!(unsafe { soma_evbuffer_add(output, c"payload".as_ptr().cast(), 7) }, 0);

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let mut received = [0_u8; 7];
    peer.read_exact(&mut received)?;
    assert_eq!(&received, b"payload");
    assert_eq!(record.writes, 1);

    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_WRITE) }, 0);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(record.writes, 2);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Idle
    );
    assert_eq!(record.writes, 2, "empty output completion spun");

    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

#[test]
fn read_high_watermark_stops_exactly_and_input_drain_resumes() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (stream, mut peer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            Some(record_read),
            Some(record_write),
            Some(record_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    unsafe { soma_bufferevent_setwatermark(buffered_io, EV_READ, 1, 4) };
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ) }, 0);
    peer.write_all(b"abcdefgh")?;

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let input = unsafe { soma_bufferevent_get_input(buffered_io) };
    assert_eq!(buffer_bytes(input), b"abcd");
    assert_eq!(record.reads, 1);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Idle
    );

    assert_eq!(unsafe { soma_evbuffer_drain(input, 4) }, 0);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(buffer_bytes(input), b"efgh");
    assert_eq!(record.reads, 2);

    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

#[test]
fn buffered_read_stops_the_turn_after_a_short_read() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (stream, mut peer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            Some(record_read),
            None,
            Some(record_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ) }, 0);
    peer.write_all(b"tail")?;

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let sidecar = active
        .backend
        .buffered_io(unsafe { (*buffered_io).token })
        .expect("buffered I/O disappeared after its data callback");
    assert_eq!(
        sidecar.state.borrow().read_attempt_trace.entries(),
        [ReadAttemptSnapshot::Ready(4)],
        "a short read triggered another syscall in the same readiness turn"
    );
    assert_eq!(buffer_bytes(unsafe { soma_bufferevent_get_input(buffered_io) }), b"tail");
    assert_eq!(record.reads, 1);

    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

#[test]
fn buffered_read_delivers_data_before_eof_on_a_later_turn() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (stream, mut peer) = socketpair()?;
    let mut record = OrderedReadRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            Some(record_ordered_read),
            None,
            Some(record_ordered_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ) }, 0);
    peer.write_all(b"tail")?;
    peer.shutdown(Shutdown::Write)?;
    drop(peer);

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let input = unsafe { soma_bufferevent_get_input(buffered_io) };
    assert_eq!(buffer_bytes(input), b"tail");
    assert_eq!(record.trace, ['D']);
    assert!(record.events.is_empty());

    assert_later_terminal_turn(&active, buffered_io, "eof-after-data")?;
    assert_eq!(record.trace, ['D', 'E']);
    assert_eq!(record.events, [BEV_EVENT_READING | BEV_EVENT_EOF]);

    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

#[test]
fn buffered_read_preserves_one_shot_reset_after_data() -> io::Result<()> {
    const CHILD_ENV: &str = "SOMA_WP8_BUFFERED_RESET_CHILD";
    const CHILD_TEST: &str =
        "runtime::backend::tests::buffered_read_preserves_one_shot_reset_after_data";
    if std::env::var_os(CHILD_ENV).is_none() {
        let executable = std::env::current_exe()?;
        let status = Command::new("/usr/bin/timeout")
            .args(["--signal=TERM", "--kill-after=1s", "5s"])
            .arg(executable)
            .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .status()?;
        assert!(status.success(), "isolated reset stimulus failed: {status}");
        return Ok(());
    }

    let active = ActiveBackend::new()?;
    let (mut stream, mut peer) = socketpair()?;
    let mut record = OrderedReadRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            Some(record_ordered_read),
            None,
            Some(record_ordered_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ) }, 0);
    // Closing with unread reverse-direction data produces a one-shot reset.
    stream.write_all(b"unread")?;
    peer.write_all(b"tail")?;
    drop(peer);
    assert_eq!(active.backend.host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Dispatched);
    assert_eq!(record.trace, ['D']);
    assert_eq!(buffer_bytes(unsafe { soma_bufferevent_get_input(buffered_io) }), b"tail");
    assert_later_terminal_turn(&active, buffered_io, "reset-after-data")?;
    assert_eq!(record.trace, ['D', 'E']);
    assert_eq!(record.events, [BEV_EVENT_READING | BEV_EVENT_ERROR]);
    assert_eq!(io::Error::from_raw_os_error(record.event_errno).kind(), io::ErrorKind::ConnectionReset);
    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

#[test]
fn read_data_callback_may_free_before_pending_eof_event() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (stream, mut peer) = socketpair()?;
    let mut record = OrderedReadRecord {
        free_on_data: true,
        ..OrderedReadRecord::default()
    };
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            Some(record_ordered_read),
            None,
            Some(record_ordered_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ) }, 0);
    peer.write_all(b"tail")?;
    drop(peer);

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(record.trace, ['D']);
    assert!(record.events.is_empty(), "freed buffered I/O received a terminal callback");
    assert_eq!(active.backend.objects.borrow().len(), 0);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Idle
    );
    assert_eq!(record.trace, ['D']);
    assert!(record.events.is_empty(), "freed buffered I/O received a later terminal callback");
    Ok(())
}

#[test]
fn buffered_read_reports_pty_tail_before_eio_in_private_process() -> io::Result<()> {
    const CHILD_ENV: &str = "SOMA_WP5_BUFFERED_PTY_EIO_CHILD";
    const CHILD_TEST: &str =
        "runtime::backend::tests::buffered_read_reports_pty_tail_before_eio_in_private_process";

    if std::env::var_os(CHILD_ENV).is_none() {
        let executable = std::env::current_exe()?;
        let status = Command::new("/usr/bin/prlimit")
            .args([
                "--core=0",
                "--",
                "/usr/bin/timeout",
                "--signal=TERM",
                "--kill-after=1s",
                "5s",
                "/bin/bash",
                "-c",
                r#"
source "$1/tests/lib/sandbox.sh"
sandbox_require_tools || exit $?
sandbox_new_run wp5-buffered-pty-eio || exit $?
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
exec "${SANDBOX_BWRAP[@]}" --setenv SOMA_WP5_BUFFERED_PTY_EIO_CHILD 1 \
    --chdir /tmp/work -- "$2" --exact "$3" --nocapture --test-threads=1
"#,
                "wp5-buffered-pty-eio",
            ])
            .arg(env!("CARGO_MANIFEST_DIR"))
            .arg(executable)
            .arg(CHILD_TEST)
            .status()?;
        assert!(status.success(), "buffered PTY EIO child failed: {status}");
        return Ok(());
    }

    use crate::libc_bindings::{
        _exit, EIO, F_GETFL, F_SETFL, O_NONBLOCK, STDOUT_FILENO, fcntl, forkpty, waitpid,
        write,
    };

    let mut master = -1;
    let pid = unsafe {
        forkpty(
            &raw mut master,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if pid == 0 {
        let tail = b"pty-tail";
        let result = unsafe { write(STDOUT_FILENO, tail.as_ptr().cast(), tail.len()) };
        unsafe { _exit(i32::from(result != tail.len() as isize)) };
    }
    if pid < 0 {
        return Err(io::Error::last_os_error());
    }

    let mut child_status = 0;
    if unsafe { waitpid(pid, &raw mut child_status, 0) } != pid {
        return Err(io::Error::last_os_error());
    }
    assert_eq!(child_status, 0, "PTY writer child failed");

    // SAFETY: this branch exclusively owns the master returned by forkpty.
    let master_file = unsafe { std::fs::File::from_raw_fd(master) };
    let flags = unsafe { fcntl(master, F_GETFL) };
    if flags < 0 || unsafe { fcntl(master, F_SETFL, flags | O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }

    let active = ActiveBackend::new()?;
    let mut record = OrderedReadRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            master_file.as_raw_fd(),
            Some(record_ordered_read),
            None,
            Some(record_ordered_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ) }, 0);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );

    let input = unsafe { soma_bufferevent_get_input(buffered_io) };
    assert_eq!(buffer_bytes(input), b"pty-tail");
    assert_eq!(record.trace, ['D']);
    assert!(record.events.is_empty());

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(record.trace, ['D', 'E']);
    assert_eq!(record.events, [BEV_EVENT_READING | BEV_EVENT_ERROR]);
    assert_eq!(record.event_errno, EIO);
    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

#[test]
fn bounded_write_drains_large_output_in_partial_turns_and_obeys_low_watermark() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (stream, mut peer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            None,
            Some(record_write),
            Some(record_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    unsafe { soma_bufferevent_setwatermark(buffered_io, EV_WRITE, 0, 0) };
    let payload = vec![b'x'; MAX_SINGLE_IO * 2];
    assert_eq!(
        unsafe { soma_bufferevent_write(buffered_io, payload.as_ptr().cast(), payload.len()) },
        0
    );

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let output = unsafe { soma_bufferevent_get_output(buffered_io) };
    assert_eq!(unsafe { soma_evbuffer_get_length(output) }, MAX_SINGLE_IO);
    assert_eq!(record.writes, 0, "callback ran above the zero low watermark");
    let mut first = vec![0_u8; MAX_SINGLE_IO];
    peer.read_exact(&mut first)?;

    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(unsafe { soma_evbuffer_get_length(output) }, 0);
    assert_eq!(record.writes, 1);
    let mut second = vec![0_u8; MAX_SINGLE_IO];
    peer.read_exact(&mut second)?;
    assert!(first.iter().chain(&second).all(|byte| *byte == b'x'));

    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

#[test]
fn eof_and_fatal_error_disable_direction_before_event_callback() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (stream, peer) = socketpair()?;
    let mut record = CallbackRecord::default();
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            Some(record_read),
            None,
            Some(record_event),
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    assert_eq!(unsafe { soma_bufferevent_enable(buffered_io, EV_READ) }, 0);
    drop(peer);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(record.events, [BEV_EVENT_READING | BEV_EVENT_EOF]);
    let token = unsafe { (*buffered_io).token };
    let sidecar = active.backend.buffered_io(token).expect("sidecar disappeared");
    assert_eq!(sidecar.state.borrow().enabled & EV_READ, 0);

    sidecar.state.borrow_mut().enabled |= EV_WRITE;
    let error = io::Error::from_raw_os_error(EINVAL);
    disable_after_io_failure(
        &active.backend,
        Rc::clone(&sidecar),
        BufferDirection::Output,
        BEV_EVENT_WRITING | BEV_EVENT_ERROR,
        Some(&error),
    );
    assert_eq!(record.events[1], BEV_EVENT_WRITING | BEV_EVENT_ERROR);
    assert_eq!(sidecar.state.borrow().enabled & EV_WRITE, 0);

    unsafe { soma_bufferevent_free(buffered_io) };
    Ok(())
}

struct SelfFreeRecord {
    calls: usize,
}

unsafe extern "C" fn free_self(buffered_io: *mut bufferevent, argument: *mut c_void) {
    unsafe { (*argument.cast::<SelfFreeRecord>()).calls += 1 };
    unsafe { soma_bufferevent_free(buffered_io) };
}

#[test]
fn callback_may_free_itself_and_free_never_closes_the_borrowed_fd() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (mut stream, mut peer) = socketpair()?;
    let mut record = SelfFreeRecord { calls: 0 };
    let buffered_io = unsafe {
        soma_bufferevent_new(
            stream.as_raw_fd(),
            None,
            Some(free_self),
            None,
            (&raw mut record).cast(),
        )
    };
    assert!(!buffered_io.is_null());
    let token = unsafe { (*buffered_io).token };
    assert_eq!(unsafe { soma_bufferevent_write(buffered_io, c"x".as_ptr().cast(), 1) }, 0);
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(record.calls, 1);
    assert!(active.backend.buffered_io(token).is_none());
    assert_eq!(active.backend.objects.borrow().len(), 0);

    let mut first = [0_u8; 1];
    peer.read_exact(&mut first)?;
    assert_eq!(first, [b'x']);
    stream.write_all(b"still-open")?;
    let mut received = [0_u8; 10];
    peer.read_exact(&mut received)?;
    assert_eq!(&received, b"still-open");
    Ok(())
}

#[test]
fn constructor_failpoints_release_every_reserved_object_and_allow_retry() -> io::Result<()> {
    let stages = [
        AllocationStage::BufferedIoInput,
        AllocationStage::BufferHandle,
        AllocationStage::BufferSidecar,
        AllocationStage::BufferedIoOutput,
        AllocationStage::BufferedIoHandle,
        AllocationStage::BufferedIoBridge,
        AllocationStage::BufferedIoSidecar,
    ];
    for stage in stages {
        let active = ActiveBackend::new()?;
        let (stream, _peer) = socketpair()?;
        active.backend.fail_next_allocation_for_test(stage);
        assert!(
            active
                .backend
                .new_buffered_io(stream.as_raw_fd(), None, None, None, std::ptr::null_mut())
                .is_err()
        );
        assert_eq!(active.backend.objects.borrow().len(), 0);

        let retried = active.backend.new_buffered_io(
            stream.as_raw_fd(),
            None,
            None,
            None,
            std::ptr::null_mut(),
        )?;
        let token = unsafe { (*retried.pointer()).token };
        active.backend.free_buffered_io(token);
        assert_eq!(active.backend.objects.borrow().len(), 0);
    }
    Ok(())
}

#[test]
fn formatting_and_move_are_atomic_and_same_token_move_is_a_noop() -> io::Result<()> {
    let _active = ActiveBackend::new()?;
    let source = unsafe { soma_evbuffer_new() };
    let destination = unsafe { soma_evbuffer_new() };
    assert!(!source.is_null() && !destination.is_null());
    assert_eq!(
        unsafe {
            add_printf(
                source,
                c"%s:%d".as_ptr(),
                c"value".as_ptr(),
                7 as c_int,
            )
        },
        7
    );
    assert_eq!(buffer_bytes(source), b"value:7");
    assert_eq!(unsafe { soma_evbuffer_add_buffer(source, source) }, 0);
    assert_eq!(buffer_bytes(source), b"value:7");

    assert_eq!(unsafe { soma_evbuffer_add(destination, c"prefix-".as_ptr().cast(), 7) }, 0);
    assert_eq!(unsafe { soma_evbuffer_add_buffer(destination, source) }, 0);
    assert_eq!(buffer_bytes(destination), b"prefix-value:7");
    assert_eq!(unsafe { soma_evbuffer_get_length(source) }, 0);

    unsafe {
        soma_evbuffer_free(source);
        soma_evbuffer_free(destination);
    }
    Ok(())
}

#[test]
fn pullup_views_are_not_retained_across_mutation_or_io() -> io::Result<()> {
    let _active = ActiveBackend::new()?;
    let buffer = unsafe { soma_evbuffer_new() };
    assert_eq!(unsafe { soma_evbuffer_add(buffer, c"abc".as_ptr().cast(), 3) }, 0);
    {
        let pointer = unsafe { soma_evbuffer_pullup(buffer, -1) };
        assert_eq!(unsafe { std::slice::from_raw_parts(pointer, 3) }, b"abc");
    }
    assert_eq!(unsafe { soma_evbuffer_drain(buffer, 1) }, 0);
    assert_eq!(buffer_bytes(buffer), b"bc");
    unsafe { soma_evbuffer_free(buffer) };
    Ok(())
}

#[test]
fn append_cache_does_not_retain_freed_buffers_or_cross_generations() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let first = unsafe { soma_evbuffer_new() };
    let first_token = unsafe { (*first).token };
    let first_buffer = active.backend.buffer(first_token).expect("buffer disappeared");
    let first_weak = Rc::downgrade(&first_buffer);
    drop(first_buffer);

    assert_eq!(unsafe { soma_evbuffer_add(first, c"a".as_ptr().cast(), 1) }, 0);
    unsafe { soma_evbuffer_free(first) };
    assert!(first_weak.upgrade().is_none());

    let second = unsafe { soma_evbuffer_new() };
    let second_token = unsafe { (*second).token };
    assert_ne!(first_token, second_token);
    assert_eq!(unsafe { soma_evbuffer_add(second, c"b".as_ptr().cast(), 1) }, 0);
    assert_eq!(buffer_bytes(second), b"b");
    unsafe { soma_evbuffer_free(second) };
    Ok(())
}

struct DirectReadRecord {
    buffer: *mut evbuffer,
    owner: *const event,
    results: [c_int; 2],
    second_errno: c_int,
}

unsafe extern "C" fn direct_read_callback(fd: c_int, _: c_short, argument: *mut c_void) {
    let record = unsafe { &mut *argument.cast::<DirectReadRecord>() };
    record.results[0] = unsafe { soma_evbuffer_read_event(record.buffer, record.owner, fd, 1) };
    record.results[1] = unsafe { soma_evbuffer_read_event(record.buffer, record.owner, fd, 1) };
    record.second_errno = unsafe { *__errno_location() };
}

struct DirectWriteRecord {
    buffer: *mut evbuffer,
    owner: *const event,
    result: c_int,
}

unsafe extern "C" fn direct_write_callback(fd: c_int, _: c_short, argument: *mut c_void) {
    let record = unsafe { &mut *argument.cast::<DirectWriteRecord>() };
    record.result = unsafe { soma_evbuffer_write_event(record.buffer, record.owner, fd) };
}

#[test]
fn direct_adapters_use_explicit_dispatch_owners_and_report_pending_as_eagain() -> io::Result<()> {
    let active = ActiveBackend::new()?;
    let (reader, mut writer) = socketpair()?;
    let input = unsafe { soma_evbuffer_new() };
    let mut read_owner = event::ZERO;
    let mut read_record = DirectReadRecord {
        buffer: input,
        owner: std::ptr::null(),
        results: [-2; 2],
        second_errno: 0,
    };
    unsafe {
        active.backend.host.initialize(
            &mut read_owner,
            reader.as_raw_fd(),
            EV_READ,
            Some(direct_read_callback),
            (&raw mut read_record).cast(),
        )
    }?;
    read_record.owner = &raw const read_owner;
    active.backend.host.arm(&read_owner, None)?;
    writer.write_all(b"r")?;
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(read_record.results, [1, -1]);
    assert_eq!(read_record.second_errno, EAGAIN);
    assert_eq!(buffer_bytes(input), b"r");
    active.backend.host.release(&mut read_owner);

    let (sender, mut receiver) = socketpair()?;
    let output = unsafe { soma_evbuffer_new() };
    assert_eq!(unsafe { soma_evbuffer_add(output, c"write".as_ptr().cast(), 5) }, 0);
    let mut write_owner = event::ZERO;
    let mut write_record = DirectWriteRecord {
        buffer: output,
        owner: std::ptr::null(),
        result: -2,
    };
    unsafe {
        active.backend.host.initialize(
            &mut write_owner,
            sender.as_raw_fd(),
            EV_WRITE,
            Some(direct_write_callback),
            (&raw mut write_record).cast(),
        )
    }?;
    write_record.owner = &raw const write_owner;
    active.backend.host.arm(&write_owner, None)?;
    assert_eq!(
        active.backend.host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(write_record.result, 5);
    assert_eq!(unsafe { soma_evbuffer_get_length(output) }, 0);
    let mut received = [0_u8; 5];
    receiver.read_exact(&mut received)?;
    assert_eq!(&received, b"write");
    active.backend.host.release(&mut write_owner);

    unsafe {
        soma_evbuffer_free(input);
        soma_evbuffer_free(output);
    }
    Ok(())
}

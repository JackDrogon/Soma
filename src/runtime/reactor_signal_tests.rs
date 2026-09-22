use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use core::ffi::{c_int, c_short, c_void};

use super::*;
use crate::platform::libc_bindings::{
    EOVERFLOW, SIG_SETMASK, SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH,
    getpid, kill, sigemptyset, sigprocmask, sigset_t,
};
use crate::runtime::event;

const CHILD_TEST: &str = "runtime::reactor::signal_tests::event_host_signal_child";
const CHILD_TIMEOUT: Duration = Duration::from_secs(2);

fn new_run_root(case: &str) -> PathBuf {
    let output_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
    assert!(output_root.is_dir(), "missing _ref/tmp test output root");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    let run_root = output_root.join(format!(
        "wp7-host-integration-{case}-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir(&run_root).expect("failed to create private host-signal run root");
    for directory in ["home", "tmp", "sockets", "evidence"] {
        std::fs::create_dir(run_root.join(directory))
            .unwrap_or_else(|error| panic!("failed to create private {directory}: {error}"));
    }
    run_root
}

fn private_child(case: &str) -> (ExitStatus, PathBuf) {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let run_root = new_run_root(case);
    let stdout = File::create(run_root.join("evidence/stdout.log"))
        .expect("failed to create child stdout log");
    let stderr = File::create(run_root.join("evidence/stderr.log"))
        .expect("failed to create child stderr log");
    let mut command = Command::new("/usr/bin/prlimit");
    command
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=2s",
            "5s",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
            "/",
            "/",
            "--tmpfs",
            "/tmp",
            "--dir",
            "/tmp/work",
            "--bind",
        ])
        .arg(&run_root)
        .args([
            "/tmp/work",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--clearenv",
            "--setenv",
            "PATH",
            "/bin:/usr/bin",
            "--setenv",
            "HOME",
            "/tmp/work/home",
            "--setenv",
            "TMPDIR",
            "/tmp/work/tmp",
            "--setenv",
            "TMUX_TMPDIR",
            "/tmp/work/sockets",
            "--setenv",
            "SOMA_WP7_HOST_SIGNAL_CASE",
            case,
            "--chdir",
            "/tmp/work",
        ]);
    let preblocked_signal = match case {
        "coalescing-residual-disarmed" => Some(SIGUSR2),
        "overflow" => Some(SIGTERM),
        _ => None,
    };
    if let Some(signum) = preblocked_signal {
        command
            .args(["--setenv", "SOMA_WP7_PREBLOCK"])
            .arg(signum.to_string());
    }
    let status = command
        .arg("/usr/bin/python3")
        .args([
            "-c",
            "import os, signal, sys; blocked = os.environ.get('SOMA_WP7_PREBLOCK'); blocked and signal.pthread_sigmask(signal.SIG_BLOCK, {int(blocked)}); os.execv(sys.argv[1], sys.argv[1:])",
        ])
        .arg(executable)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .status()
        .unwrap_or_else(|error| panic!("failed to launch private {case} test: {error}"));
    std::fs::write(
        run_root.join("evidence/status.txt"),
        format!("case={case}\nstatus={status}\n"),
    )
    .expect("failed to write private child status");
    (status, run_root)
}

#[test]
fn event_host_signals_run_in_fresh_sandboxes() {
    for case in [
        "signal-only-block",
        "hot-fd-signal-progress",
        "mixed-sources-order",
        "counted-cancellation",
        "coalescing-residual-disarmed",
        "sigchld",
        "overflow",
        "shutdown",
    ] {
        let (status, run_root) = private_child(case);
        assert!(
            status.success(),
            "private {case} test failed with {status}; run root: {}",
            run_root.display()
        );
        println!(
            "TRACE host-signal case={case} run_root={}",
            run_root.display()
        );
    }
}

#[test]
fn event_host_signal_child() -> io::Result<()> {
    let Some(case) = std::env::var_os("SOMA_WP7_HOST_SIGNAL_CASE") else {
        return Ok(());
    };
    match case.to_str().expect("host signal case name is not UTF-8") {
        "signal-only-block" => signal_only_block_wakes(),
        "hot-fd-signal-progress" => hot_fd_does_not_starve_counted_signal(),
        "mixed-sources-order" => mixed_sources_follow_role_order(),
        "counted-cancellation" => completed_deliveries_obey_generation_cancellation(),
        "coalescing-residual-disarmed" => coalescing_residual_and_disarmed_delivery_are_safe(),
        "sigchld" => sigchld_is_one_uncounted_wake(),
        "overflow" => overflow_returns_from_event_loop(),
        "shutdown" => shutdown_unregisters_and_cancels_old_callbacks(),
        unknown => panic!("unknown host signal case: {unknown}"),
    }
}

fn raise_self(signum: c_int) {
    assert_eq!(
        unsafe { kill(getpid(), signum) },
        0,
        "failed to deliver signal {signum} to private child"
    );
}

fn wait_for_deliveries(host: &EventHost, signum: c_int, count: usize) -> io::Result<()> {
    let deadline = Instant::now() + CHILD_TIMEOUT;
    while host.role_signal_count_for_test(signum) < count {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("signal {signum} did not reach delivery {count}"),
            ));
        }
        std::thread::yield_now();
    }
    Ok(())
}

#[derive(Default)]
struct Record {
    calls: usize,
    trace: Vec<char>,
}

struct Marker {
    record: *mut Record,
    marker: char,
}

unsafe extern "C" fn mark(_: c_int, _: c_short, argument: *mut c_void) {
    let marker = unsafe { &mut *argument.cast::<Marker>() };
    let record = unsafe { &mut *marker.record };
    record.calls += 1;
    record.trace.push(marker.marker);
}

unsafe fn initialize_marker(
    host: &EventHost,
    owner: &mut event,
    fd: c_int,
    events: c_short,
    marker: &mut Marker,
) -> io::Result<()> {
    // SAFETY: the caller retains the marker, record, descriptor, and owner through release.
    unsafe {
        host.initialize(
            owner,
            fd,
            events,
            Some(mark),
            (marker as *mut Marker).cast(),
        )
    }
}

fn signal_only_block_wakes() -> io::Result<()> {
    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let mut record = Record::default();
    let mut marker = Marker {
        record: &raw mut record,
        marker: '2',
    };
    let mut owner = event::ZERO;
    // SAFETY: callback storage remains valid through dispatch and release.
    unsafe {
        initialize_marker(
            &host,
            &mut owner,
            SIGUSR2,
            EV_SIGNAL | EV_PERSIST,
            &mut marker,
        )
    }?;
    host.arm(&owner, None)?;

    let sender = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(25));
        raise_self(SIGUSR2);
    });
    let started = Instant::now();
    let outcome = host.event_loop(WaitMode::Block)?;
    let elapsed = started.elapsed();
    sender.join().expect("signal sender panicked");
    assert_eq!(
        (outcome, record.calls, record.trace.as_slice()),
        (LoopOutcome::Dispatched, 1, ['2'].as_slice())
    );
    assert!(
        elapsed >= Duration::from_millis(10),
        "Block returned before the sender wake"
    );
    println!(
        "TRACE signal-only outcome={outcome:?} calls={} elapsed_ms={}",
        record.calls,
        elapsed.as_millis()
    );
    host.release(&mut owner);
    Ok(())
}

struct HotReadRecord {
    host: *const EventHost,
    owner: *const event,
    bytes: Vec<u8>,
}

unsafe extern "C" fn drain_one_hot_byte(_: c_int, _: c_short, argument: *mut c_void) {
    let record = unsafe { &mut *argument.cast::<HotReadRecord>() };
    let host = unsafe { &*record.host };
    let owner = unsafe { &*record.owner };
    let mut byte = [0];
    match host
        .try_io(owner, IoDirection::Read, |fd| {
            let mut reader = fd;
            reader.read(&mut byte)
        })
        .expect("hot FD callback lost its registration")
    {
        IoAttempt::Ready(1) => record.bytes.push(byte[0]),
        other => panic!("hot FD callback did not read exactly one byte: {other:?}"),
    }
}

fn hot_fd_does_not_starve_counted_signal() -> io::Result<()> {
    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let (hot_reader, mut hot_writer) = UnixStream::pair()?;
    hot_reader.set_nonblocking(true)?;
    hot_writer.set_nonblocking(true)?;

    let mut hot_owner = event::ZERO;
    let mut hot = HotReadRecord {
        host: &raw const host,
        owner: std::ptr::null(),
        bytes: Vec::new(),
    };
    // SAFETY: the socket, owner, and callback record outlive explicit release.
    unsafe {
        host.initialize(
            &mut hot_owner,
            hot_reader.as_raw_fd(),
            EV_READ | EV_PERSIST,
            Some(drain_one_hot_byte),
            (&raw mut hot).cast(),
        )
    }?;
    hot.owner = &raw const hot_owner;

    let mut signal_record = Record::default();
    let mut signal_marker = Marker {
        record: &raw mut signal_record,
        marker: '2',
    };
    let mut signal_owner = event::ZERO;
    // SAFETY: callback storage remains valid through dispatch and release.
    unsafe {
        initialize_marker(
            &host,
            &mut signal_owner,
            SIGUSR2,
            EV_SIGNAL | EV_PERSIST,
            &mut signal_marker,
        )
    }?;
    host.arm(&hot_owner, None)?;
    host.arm(&signal_owner, None)?;

    hot_writer.write_all(b"AAA")?;
    assert_eq!(
        host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(hot.bytes, b"A");

    raise_self(SIGUSR2);
    wait_for_deliveries(&host, SIGUSR2, 1)?;
    assert_eq!(host.role_signal_count_for_test(SIGUSR2), 1);
    assert_eq!(
        signal_record.calls, 0,
        "signal callback ran before the next loop"
    );
    assert_eq!(
        host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let remaining_deliveries = host.role_signal_count_for_test(SIGUSR2);
    println!(
        "TRACE hot-fd-signal before=1 after={remaining_deliveries} signal_calls={} hot_bytes={}",
        signal_record.calls,
        hot.bytes.len()
    );
    assert_eq!(signal_record.trace, ['2']);
    assert_eq!(remaining_deliveries, 0);
    assert_eq!(
        hot.bytes, b"AA",
        "hot FD backlog was not retained across the signal turn"
    );

    host.release(&mut hot_owner);
    host.release(&mut signal_owner);
    Ok(())
}

fn mixed_sources_follow_role_order() -> io::Result<()> {
    const ROLES: [(c_int, char); 8] = [
        (SIGHUP, 'H'),
        (SIGINT, 'I'),
        (SIGUSR1, '1'),
        (SIGUSR2, '2'),
        (SIGTERM, 'T'),
        (SIGCHLD, 'C'),
        (SIGCONT, 'O'),
        (SIGWINCH, 'W'),
    ];
    const RAISE_ORDER: [c_int; 8] = [
        SIGWINCH, SIGUSR2, SIGTERM, SIGHUP, SIGCONT, SIGUSR1, SIGCHLD, SIGINT,
    ];

    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let mut record = Record::default();
    let mut owners = [event::ZERO; 8];
    let mut markers: [Marker; 8] = std::array::from_fn(|index| Marker {
        record: &raw mut record,
        marker: ROLES[index].1,
    });
    for index in (0..ROLES.len()).rev() {
        // SAFETY: fixed arrays and callback record outlive dispatch and release.
        unsafe {
            initialize_marker(
                &host,
                &mut owners[index],
                ROLES[index].0,
                EV_SIGNAL | EV_PERSIST,
                &mut markers[index],
            )
        }?;
        host.arm(&owners[index], None)?;
    }

    let (reader, mut writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    writer.set_nonblocking(true)?;
    let mut fd_owner = event::ZERO;
    let mut fd_marker = Marker {
        record: &raw mut record,
        marker: 'F',
    };
    // SAFETY: the private socket and callback storage outlive dispatch and release.
    unsafe {
        initialize_marker(
            &host,
            &mut fd_owner,
            reader.as_raw_fd(),
            EV_READ,
            &mut fd_marker,
        )
    }?;
    host.arm(&fd_owner, None)?;
    let mut timer_owner = event::ZERO;
    let mut timer_marker = Marker {
        record: &raw mut record,
        marker: 'X',
    };
    // SAFETY: callback storage outlives dispatch and release.
    unsafe { initialize_marker(&host, &mut timer_owner, -1, EV_TIMEOUT, &mut timer_marker) }?;
    host.arm(&timer_owner, Some(Duration::ZERO))?;

    for signum in RAISE_ORDER {
        raise_self(signum);
    }
    for (signum, _) in ROLES {
        if signum != SIGCHLD {
            wait_for_deliveries(&host, signum, 1)?;
        }
    }
    writer.write_all(b"ready")?;
    assert_eq!(host.event_loop(WaitMode::Block)?, LoopOutcome::Dispatched);
    assert_eq!(
        record.trace,
        ['F', 'H', 'I', '1', '2', 'T', 'C', 'O', 'W', 'X']
    );
    println!(
        "TRACE mixed-sources order={}",
        record.trace.iter().collect::<String>()
    );

    for owner in &mut owners {
        host.release(owner);
    }
    host.release(&mut fd_owner);
    host.release(&mut timer_owner);
    Ok(())
}

#[derive(Clone, Copy)]
enum CancelAction {
    Delete,
    Rearm,
    Release,
}

struct CancelState {
    host: *const EventHost,
    owner: *mut event,
    action: CancelAction,
    calls: usize,
}

unsafe extern "C" fn cancel_old_generation(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<CancelState>() };
    state.calls += 1;
    if state.calls != 1 {
        return;
    }
    let host = unsafe { &*state.host };
    let owner = unsafe { &mut *state.owner };
    match state.action {
        CancelAction::Delete => host.disarm(owner).expect("callback disarm failed"),
        CancelAction::Rearm => {
            host.disarm(owner).expect("callback rearm disarm failed");
            host.arm(owner, None).expect("callback rearm add failed");
        }
        CancelAction::Release => host.release(owner),
    }
}

fn completed_deliveries_obey_generation_cancellation() -> io::Result<()> {
    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let mut observations = Vec::new();
    for action in [
        CancelAction::Delete,
        CancelAction::Rearm,
        CancelAction::Release,
    ] {
        let mut owner = event::ZERO;
        let mut state = CancelState {
            host: &raw const host,
            owner: &raw mut owner,
            action,
            calls: 0,
        };
        // SAFETY: state and owner outlive the counted callback batch.
        unsafe {
            host.initialize(
                &mut owner,
                SIGUSR2,
                EV_SIGNAL | EV_PERSIST,
                Some(cancel_old_generation),
                (&raw mut state).cast(),
            )
        }?;
        host.arm(&owner, None)?;
        for expected in 1..=3 {
            raise_self(SIGUSR2);
            wait_for_deliveries(&host, SIGUSR2, expected)?;
        }
        assert_eq!(host.event_loop(WaitMode::Block)?, LoopOutcome::Dispatched);
        assert_eq!(state.calls, 1, "old generation retained counted callbacks");
        observations.push(state.calls);

        if matches!(action, CancelAction::Rearm) {
            raise_self(SIGUSR2);
            wait_for_deliveries(&host, SIGUSR2, 1)?;
            assert_eq!(host.event_loop(WaitMode::Block)?, LoopOutcome::Dispatched);
            assert_eq!(state.calls, 2, "rearmed generation missed new delivery");
        }
        host.release(&mut owner);
    }
    assert_eq!(observations, [1, 1, 1]);
    println!("TRACE cancellation delete=1 rearm_old=1 release=1 rearm_total=2");
    Ok(())
}

fn coalescing_residual_and_disarmed_delivery_are_safe() -> io::Result<()> {
    assert_eq!(std::env::var("SOMA_WP7_PREBLOCK").as_deref(), Ok("12"));
    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let mut record = Record::default();
    let mut marker = Marker {
        record: &raw mut record,
        marker: '2',
    };
    let mut owner = event::ZERO;
    // SAFETY: callback storage remains valid through all generations and release.
    unsafe {
        initialize_marker(
            &host,
            &mut owner,
            SIGUSR2,
            EV_SIGNAL | EV_PERSIST,
            &mut marker,
        )
    }?;
    host.arm(&owner, None)?;
    for _ in 0..3 {
        raise_self(SIGUSR2);
    }
    let mut empty = sigset_t { __val: [0; 16] };
    assert_eq!(
        unsafe { sigemptyset(&raw mut empty) },
        0,
        "sigemptyset failed"
    );
    assert_eq!(
        unsafe { sigprocmask(SIG_SETMASK, &empty, std::ptr::null_mut()) },
        0,
        "failed to unblock coalesced signal"
    );
    wait_for_deliveries(&host, SIGUSR2, 1)?;
    assert_eq!(host.event_loop(WaitMode::Block)?, LoopOutcome::Dispatched);
    assert_eq!(record.calls, 1);
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);

    host.disarm(&owner)?;
    raise_self(SIGUSR2);
    wait_for_deliveries(&host, SIGUSR2, 1)?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    host.arm(&owner, None)?;
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    assert_eq!(
        record.calls, 1,
        "disarmed delivery escaped into the next generation"
    );
    println!("TRACE coalescing callbacks=1 residual=idle disarmed=discarded rearm=idle");
    host.release(&mut owner);
    Ok(())
}

fn sigchld_is_one_uncounted_wake() -> io::Result<()> {
    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let mut record = Record::default();
    let mut marker = Marker {
        record: &raw mut record,
        marker: 'C',
    };
    let mut owner = event::ZERO;
    // SAFETY: callback storage remains valid through dispatch and release.
    unsafe {
        initialize_marker(
            &host,
            &mut owner,
            SIGCHLD,
            EV_SIGNAL | EV_PERSIST,
            &mut marker,
        )
    }?;
    host.arm(&owner, None)?;
    raise_self(SIGCHLD);
    assert_eq!(host.event_loop(WaitMode::Block)?, LoopOutcome::Dispatched);
    assert_eq!(
        (record.calls, record.trace.as_slice()),
        (1, ['C'].as_slice())
    );
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    println!("TRACE sigchld callbacks=1 delivery_counter=none residual=idle");
    host.release(&mut owner);
    Ok(())
}

fn overflow_returns_from_event_loop() -> io::Result<()> {
    assert_eq!(
        std::env::var("SOMA_WP7_PREBLOCK").as_deref(),
        Ok(SIGTERM.to_string().as_str())
    );
    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let mut record = Record::default();
    let mut marker = Marker {
        record: &raw mut record,
        marker: 'T',
    };
    let mut owner = event::ZERO;
    // SAFETY: callback storage remains valid through the rejected batch and release.
    unsafe {
        initialize_marker(
            &host,
            &mut owner,
            SIGTERM,
            EV_SIGNAL | EV_PERSIST,
            &mut marker,
        )
    }?;
    host.arm(&owner, None)?;
    host.set_role_signal_count_for_test(SIGTERM, usize::MAX);
    let sender = std::thread::spawn(|| {
        let mut empty = sigset_t { __val: [0; 16] };
        assert_eq!(
            unsafe { sigemptyset(&raw mut empty) },
            0,
            "sigemptyset failed"
        );
        assert_eq!(
            unsafe { sigprocmask(SIG_SETMASK, &empty, std::ptr::null_mut()) },
            0,
            "sender failed to unblock signals"
        );
        // Every other thread inherited SIGTERM blocked. Linux delivers this
        // self-directed signal to this thread before kill returns, so joining
        // is the completion handshake for the real handler invocation.
        raise_self(SIGTERM);
    });
    sender.join().expect("overflow signal sender panicked");
    let error = host
        .event_loop(WaitMode::Block)
        .expect_err("saturated delivery count was dispatched");
    assert_eq!(error.raw_os_error(), Some(EOVERFLOW));
    assert_eq!(record.calls, 0);
    assert_eq!(host.pending(&owner, EV_SIGNAL), EV_SIGNAL);
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    println!("TRACE overflow errno={EOVERFLOW} callbacks=0 pending_signal={EV_SIGNAL}");
    host.release(&mut owner);
    Ok(())
}

fn shutdown_unregisters_and_cancels_old_callbacks() -> io::Result<()> {
    let host = EventHost::new()?;
    host.install_role_signals_for_test()?;
    let repeat = host
        .install_role_signals_for_test()
        .expect_err("role signal installation repeated in one process");
    assert_eq!(repeat.kind(), io::ErrorKind::AlreadyExists);
    let mut record = Record::default();
    let mut marker = Marker {
        record: &raw mut record,
        marker: '1',
    };
    let mut owner = event::ZERO;
    // SAFETY: callback storage remains valid through shutdown and the final idle loop.
    unsafe {
        initialize_marker(
            &host,
            &mut owner,
            SIGUSR1,
            EV_SIGNAL | EV_PERSIST,
            &mut marker,
        )
    }?;
    host.arm(&owner, None)?;
    raise_self(SIGUSR1);
    wait_for_deliveries(&host, SIGUSR1, 1)?;
    host.shutdown_for_test();
    raise_self(SIGUSR1);
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    assert_eq!(record.calls, 0);
    assert!(!host.initialized(&owner));
    println!("TRACE shutdown repeated_install=already-exists callbacks=0 host_event=invalid");
    Ok(())
}

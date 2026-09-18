use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

use super::*;
use crate::platform::libc_bindings::{F_GETFL, F_SETFL, O_NONBLOCK, close, dup2, fcntl};
use crate::runtime::event;

fn socketpair() -> io::Result<(UnixStream, UnixStream)> {
    let (reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    writer.set_nonblocking(true)?;
    Ok((reader, writer))
}

unsafe fn initialize_io(
    host: &EventHost,
    owner: &mut event,
    fd: RawFd,
    interests: c_short,
) -> io::Result<()> {
    // SAFETY: the caller keeps fd open and unchanged through release or the FD gateway.
    unsafe { host.initialize(owner, fd, interests, None, std::ptr::null_mut()) }
}

unsafe fn initialize_pair(
    host: &EventHost,
    fd: RawFd,
    read_owner: &mut event,
    write_owner: &mut event,
) -> io::Result<()> {
    // SAFETY: forwarded descriptor lifetime is the caller's contract.
    unsafe { initialize_io(host, read_owner, fd, EV_READ) }?;
    // SAFETY: forwarded descriptor lifetime is the caller's contract.
    unsafe { initialize_io(host, write_owner, fd, EV_WRITE) }
}

#[test]
fn retained_registration_reserves_owner_slots_across_disarm_and_release() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, _writer) = socketpair()?;
    let fd = reader.as_raw_fd();
    let mut read_owner = event::ZERO;
    let mut write_owner = event::ZERO;
    // SAFETY: reader remains open and unchanged through the gateway-free lease lifetime.
    unsafe { initialize_pair(&host, fd, &mut read_owner, &mut write_owner) }?;

    let lease = host.retain_registration(fd, [read_owner.token, write_owner.token])?;
    assert_eq!(host.live_counts(), (2, 1, 0));
    assert_eq!(host.registration_binding_count_for_test(fd), 2);
    assert!(
        !host.has_pending_sources(),
        "an idle lease became a poll source"
    );
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);

    let mut syscall_calls = 0;
    let error = host
        .try_io(&read_owner, IoDirection::Read, |_| {
            syscall_calls += 1;
            Ok(())
        })
        .expect_err("retained but unarmed owner authorized I/O");
    assert_eq!(error.kind(), io::ErrorKind::NotConnected);
    assert_eq!(syscall_calls, 0);

    let mut subscriber = event::ZERO;
    // SAFETY: reader remains open through the failed arm and explicit release.
    unsafe { initialize_io(&host, &mut subscriber, fd, EV_READ) }?;
    host.fail_next_capacity_for_test();
    host.arm(&read_owner, None)?;
    host.disarm(&read_owner)?;
    host.arm(&read_owner, None)?;
    host.disarm(&read_owner)?;
    assert_eq!(host.registration_binding_count_for_test(fd), 2);

    let injected = host
        .arm(&subscriber, None)
        .expect_err("another subscriber consumed retained binding capacity");
    assert_eq!(
        injected.raw_os_error(),
        Some(crate::platform::libc_bindings::ENOMEM)
    );
    host.release(&mut subscriber);

    host.release(&mut read_owner);
    host.release(&mut write_owner);
    assert_eq!(host.live_counts(), (0, 1, 0));
    assert_eq!(host.registration_binding_count_for_test(fd), 2);
    assert_ne!(
        unsafe { fcntl(fd, F_GETFL) },
        -1,
        "owner release closed borrowed FD"
    );

    drop(lease);
    assert_eq!(host.live_counts(), (0, 0, 0));
    assert_ne!(
        unsafe { fcntl(fd, F_GETFL) },
        -1,
        "lease drop closed borrowed FD"
    );
    Ok(())
}

#[test]
fn independent_leases_share_one_registration_without_stealing_slots() -> io::Result<()> {
    let host = EventHost::new()?;
    let (reader, _writer) = socketpair()?;
    let fd = reader.as_raw_fd();
    let mut owners = [event::ZERO; 4];
    let [first_read, first_write, second_read, second_write] = &mut owners;
    // SAFETY: reader remains open and unchanged through both lease lifetimes.
    unsafe { initialize_pair(&host, fd, first_read, first_write) }?;
    // SAFETY: reader remains open and unchanged through both lease lifetimes.
    unsafe { initialize_pair(&host, fd, second_read, second_write) }?;

    let first = host.retain_registration(fd, [owners[0].token, owners[1].token])?;
    let second = host.retain_registration(fd, [owners[2].token, owners[3].token])?;
    assert_eq!(host.live_counts().1, 1);
    assert_eq!(host.registration_binding_count_for_test(fd), 4);
    let duplicate = host
        .retain_registration(fd, [owners[0].token, owners[1].token])
        .expect_err("duplicate lease was accepted");
    assert_eq!(duplicate.kind(), io::ErrorKind::AlreadyExists);

    host.release(&mut owners[0]);
    host.release(&mut owners[1]);
    drop(first);
    assert_eq!(host.registration_binding_count_for_test(fd), 2);
    host.arm(&owners[2], None)?;
    host.disarm(&owners[2])?;

    host.release(&mut owners[2]);
    host.release(&mut owners[3]);
    drop(second);
    assert_eq!(host.live_counts(), (0, 0, 0));
    Ok(())
}

fn immediate_read(path: &str, expected: impl FnOnce(IoAttempt<usize>)) -> io::Result<()> {
    let host = EventHost::new()?;
    let file = File::open(path)?;
    let mut owner = event::ZERO;
    // SAFETY: file remains open through the real read and explicit release.
    unsafe { initialize_io(&host, &mut owner, file.as_raw_fd(), EV_READ | EV_PERSIST) }?;
    host.arm(&owner, None)?;
    assert_eq!(
        host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let mut bytes = [0_u8; 16];
    let attempt = host.try_io(&owner, IoDirection::Read, |fd| {
        let mut source = fd;
        source.read(&mut bytes)
    })?;
    expected(attempt);
    host.release(&mut owner);
    Ok(())
}

#[test]
fn explicit_immediate_classes_run_real_io_and_disarm_to_idle() -> io::Result<()> {
    immediate_read("Cargo.toml", |attempt| {
        assert!(matches!(attempt, IoAttempt::Ready(count) if count > 0));
    })?;
    immediate_read("/dev/null", |attempt| {
        assert!(matches!(attempt, IoAttempt::Ready(0)));
    })?;
    immediate_read("/dev/zero", |attempt| {
        assert!(matches!(attempt, IoAttempt::Ready(16)));
    })?;

    let host = EventHost::new()?;
    let full = File::options().write(true).open("/dev/full")?;
    let mut owner = event::ZERO;
    // SAFETY: full remains open through the real write and explicit release.
    unsafe { initialize_io(&host, &mut owner, full.as_raw_fd(), EV_WRITE | EV_PERSIST) }?;
    host.arm(&owner, None)?;
    assert_eq!(
        host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    match host.try_io(&owner, IoDirection::Write, |fd| {
        let mut sink = fd;
        sink.write(b"x")
    })? {
        IoAttempt::Error(error) => assert_eq!(error.raw_os_error(), Some(28)),
        _ => panic!("/dev/full write did not preserve ENOSPC"),
    }
    host.disarm(&owner)?;
    assert!(!host.has_pending_sources());
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    host.release(&mut owner);
    Ok(())
}

#[test]
fn unsupported_directory_rolls_back_arm_and_retain_exactly() -> io::Result<()> {
    let host = EventHost::new()?;
    let directory = File::open(".")?;
    let fd = directory.as_raw_fd();
    let mut read_owner = event::ZERO;
    let mut write_owner = event::ZERO;
    // SAFETY: directory remains open through both rejected registration attempts.
    unsafe { initialize_pair(&host, fd, &mut read_owner, &mut write_owner) }?;

    let arm_error = host
        .arm(&read_owner, None)
        .expect_err("directory entered epoll");
    assert_eq!(arm_error.raw_os_error(), Some(1));
    let retain_error = host
        .retain_registration(fd, [read_owner.token, write_owner.token])
        .expect_err("directory retained an unsupported registration");
    assert_eq!(retain_error.raw_os_error(), Some(1));
    assert_eq!(host.pending(&read_owner, EV_READ), 0);
    assert_eq!(host.pending(&write_owner, EV_WRITE), 0);
    assert_eq!(host.live_counts(), (2, 0, 0));

    host.release(&mut read_owner);
    host.release(&mut write_owner);
    Ok(())
}

#[test]
fn fd_generation_and_misclassification_regressions_run_in_bwrap() {
    let executable = std::env::current_exe().expect("missing unit-test executable");
    let status = Command::new("/usr/bin/prlimit")
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=1s",
            "10s",
            "/bin/bash",
            "-c",
            r#"
source "$1/tests/lib/sandbox.sh"
sandbox_require_tools || exit $?
sandbox_new_run wp6-routing-fd || exit $?
printf 'TRACE WP6 FD routing run_root=%s\n' "$SANDBOX_RUN_ROOT"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
exec "${SANDBOX_BWRAP[@]}" --setenv SOMA_WP6_ROUTING_CHILD 1 \
    --chdir /tmp/work -- "$2" --exact \
    runtime::reactor::fd_tests::fd_generation_and_misclassification_child \
    --nocapture --test-threads=1
"#,
            "wp6-routing-fd",
        ])
        .arg(env!("CARGO_MANIFEST_DIR"))
        .arg(executable)
        .status()
        .expect("failed to launch isolated FD routing child");
    assert!(
        status.success(),
        "isolated FD routing child failed: {status}"
    );
}

#[test]
fn fd_generation_and_misclassification_child() -> io::Result<()> {
    if std::env::var_os("SOMA_WP6_ROUTING_CHILD").is_none() {
        return Ok(());
    }

    let host = EventHost::new()?;
    let (old_reader, old_writer) = socketpair()?;
    let reused_fd = old_reader.as_raw_fd();
    let mut old_read = event::ZERO;
    let mut old_write = event::ZERO;
    // SAFETY: old descriptor remains valid until the explicit FD gateway.
    unsafe { initialize_pair(&host, reused_fd, &mut old_read, &mut old_write) }?;
    let stale_lease = host.retain_registration(reused_fd, [old_read.token, old_write.token])?;
    host.before_fd_change(reused_fd)?;
    host.release(&mut old_read);
    host.release(&mut old_write);
    drop(old_reader);
    drop(old_writer);

    let (new_reader, mut new_writer) = socketpair()?;
    let duplicated = new_reader.as_raw_fd() != reused_fd;
    if duplicated {
        assert_eq!(
            unsafe { dup2(new_reader.as_raw_fd(), reused_fd) },
            reused_fd
        );
    }
    let mut new_read = event::ZERO;
    let mut new_write = event::ZERO;
    // SAFETY: reused descriptor remains valid through dispatch and the final gateway.
    unsafe { initialize_pair(&host, reused_fd, &mut new_read, &mut new_write) }?;
    let current_lease = host.retain_registration(reused_fd, [new_read.token, new_write.token])?;
    host.arm(&new_read, None)?;
    drop(stale_lease);
    assert_eq!(host.registration_binding_count_for_test(reused_fd), 2);
    new_writer.write_all(b"fresh")?;
    assert_eq!(
        host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    assert_eq!(host.pending(&new_read, EV_READ), 0);

    host.before_fd_change(reused_fd)?;
    host.release(&mut new_read);
    host.release(&mut new_write);
    drop(current_lease);
    if duplicated {
        assert_eq!(unsafe { close(reused_fd) }, 0);
    }

    let mut child = Command::new("/bin/sleep")
        .arg("5")
        .stdout(Stdio::piped())
        .spawn()?;
    let pipe = child.stdout.take().expect("sleep stdout pipe missing");
    let pipe_fd = pipe.as_raw_fd();
    let flags = unsafe { fcntl(pipe_fd, F_GETFL) };
    assert_ne!(flags, -1);
    assert_ne!(unsafe { fcntl(pipe_fd, F_SETFL, flags | O_NONBLOCK) }, -1);

    let mut pipe_owner = event::ZERO;
    // SAFETY: pipe remains open and unchanged through the fault probe and release.
    unsafe { initialize_io(&host, &mut pipe_owner, pipe_fd, EV_READ | EV_PERSIST) }?;
    host.arm(&pipe_owner, None)?;
    host.set_fd_source_immediate_for_test(pipe_fd, ImmediateKind::RegularFile);
    assert_eq!(
        host.event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched
    );
    let mut byte = [0_u8; 1];
    match host.try_io(&pipe_owner, IoDirection::Read, |fd| {
        let mut source = fd;
        source.read(&mut byte)
    })? {
        IoAttempt::Error(error) => assert_eq!(error.kind(), io::ErrorKind::WouldBlock),
        _ => panic!("misclassified pipe WouldBlock was not a classified failure"),
    }
    assert_eq!(host.pending(&pipe_owner, EV_READ), 0);
    assert!(!host.has_pending_sources());
    assert_eq!(host.event_loop(WaitMode::NonBlock)?, LoopOutcome::Idle);
    host.release(&mut pipe_owner);
    child.kill()?;
    child.wait()?;
    Ok(())
}

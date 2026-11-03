use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use rustix::fs::{FileType, fstat, major, minor};
use soma_resource::io::{DescriptorClass, DescriptorOpener};
use soma_resource::listener::Accept;
use soma_resource::stream::Stream;

use crate::listener::ListenerSocket;
use crate::stream::blocking_fd_stream::BlockingFdStream;
use crate::stream::fd_stream::FdStream;
use crate::stream::peer_socket::PeerSocket;
use crate::stream::pty_stream::PtyStream;
use crate::stream::tty_stream::TtyStream;

const LINUX_MEMORY_DEVICE_MAJOR: u32 = 1;
const LINUX_NULL_MINOR: u32 = 3;
const LINUX_ZERO_MINOR: u32 = 5;
const LINUX_FULL_MINOR: u32 = 7;

/// Whether the reactor can wait on a descriptor, which decides its stream: `FdStream` or `BlockingFdStream`.
///
/// epoll refuses regular files and the memory devices (`EPERM`): they are always ready, and their I/O completes
/// or fails in the system call, blocking the calling thread for as long as the kernel takes. Classification neither
/// owns the descriptor nor changes its status flags.
///
/// # Examples
///
/// ```
/// use std::os::fd::AsFd;
///
/// use soma_runtime::fd::FdClass;
///
/// let (reader, writer) = rustix::pipe::pipe().unwrap();
/// assert_eq!(FdClass::of(reader.as_fd()).unwrap(), FdClass::Pollable);
/// assert_eq!(FdClass::of(writer.as_fd()).unwrap(), FdClass::Pollable);
/// let null = std::fs::File::open("/dev/null").unwrap();
/// assert_eq!(FdClass::of(null.as_fd()).unwrap(), FdClass::Blocking);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FdClass {
    /// The reactor reports readiness; whether registration succeeds is only known when it is tried.
    Pollable,
    /// A regular file or Linux null/full/zero device: always ready, so its I/O blocks the calling thread.
    Blocking,
}

impl FdClass {
    /// Classifies `descriptor` by `fstat`; an `fstat` failure is returned.
    ///
    /// Regular files and the Linux null/full/zero devices are blocking; every other descriptor is pollable.
    pub fn of(descriptor: BorrowedFd<'_>) -> io::Result<Self> {
        let metadata = fstat(descriptor)?;
        let blocking = match FileType::from_raw_mode(metadata.st_mode) {
            FileType::RegularFile => true,
            FileType::CharacterDevice => {
                major(metadata.st_rdev) == LINUX_MEMORY_DEVICE_MAJOR
                    && [LINUX_NULL_MINOR, LINUX_ZERO_MINOR, LINUX_FULL_MINOR].contains(&minor(metadata.st_rdev))
            }
            _ => false,
        };
        Ok(if blocking { Self::Blocking } else { Self::Pollable })
    }
}

/// Opens the stream that serves `fd` in a resource table: `BlockingFdStream` for a blocking descriptor, otherwise
/// `FdStream`.
///
/// Upstream runs libevent on `poll(2)` (Linux epoll refuses `/dev/null`), so every descriptor gets a bufferevent; the
/// two streams give every descriptor the same I/O loop.
///
/// # Errors
///
/// Classification (`fstat`) or reactor registration fails; the descriptor is closed.
///
/// # Examples
///
/// ```
/// let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// let _entered = runtime.enter();
/// let null = std::fs::File::open("/dev/null")?;
/// let (socket, _peer) = std::os::unix::net::UnixStream::pair()?;
/// assert!(soma_runtime::fd::open_stream(null.into()).is_ok());
/// assert!(soma_runtime::fd::open_stream(socket.into()).is_ok());
/// # Ok::<(), std::io::Error>(())
/// ```
pub fn open_stream(fd: OwnedFd) -> io::Result<Box<dyn Stream>> {
    Ok(match FdClass::of(fd.as_fd())? {
        FdClass::Blocking => Box::new(BlockingFdStream::new(fd)),
        FdClass::Pollable => Box::new(FdStream::new(fd)?),
    })
}

/// The role's descriptor opener: selects stream semantics and registers listening sockets with Tokio.
///
/// # Panics
/// Pollable descriptors require an entered Tokio runtime with its I/O driver enabled.
pub struct ReactorOpener;

impl DescriptorOpener for ReactorOpener {
    fn open_stream(&self, class: DescriptorClass, fd: OwnedFd) -> io::Result<Box<dyn Stream>> {
        match class {
            DescriptorClass::Pty => Ok(Box::new(PtyStream::new(fd)?)),
            DescriptorClass::Pipe => Ok(Box::new(FdStream::new(fd)?)),
            DescriptorClass::Terminal => Ok(Box::new(TtyStream::new(fd)?)),
            DescriptorClass::Socket => Ok(Box::new(PeerSocket::new(fd)?)),
            DescriptorClass::File => open_stream(fd),
        }
    }

    fn open_listener(&self, fd: OwnedFd) -> io::Result<Box<dyn Accept>> {
        Ok(Box::new(ListenerSocket::new(fd)?))
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::fs::OpenOptions;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};
    use std::{env, fs, process};

    use rustix::fs::fcntl_getfl;

    use super::*;
    use crate::test_fixtures;

    #[tokio::test(flavor = "current_thread")]
    async fn listener_opener_accepts_an_unregistered_connection() -> io::Result<()> {
        use std::os::unix::net::UnixListener;
        use std::time::Duration;

        use rustix::io as rustix_io;
        use soma_resource::io::Io;
        use soma_test_harness::child_test;
        use tokio::time;

        let path = child_test::repo_root()
            .join("_ref/tmp")
            .join(format!("reactor-opener-{}.sock", process::id()));
        let socket = UnixListener::bind(&path)?;
        socket.set_nonblocking(/* nonblocking */ true)?;
        let io = Io::new(&ReactorOpener);
        let listener = io.open_listener(socket.into())?;
        let mut peer = UnixStream::connect(&path)?;

        let accepted = time::timeout(Duration::from_secs(2), listener.accept()).await??;

        peer.write_all(b"accepted")?;
        let mut bytes = [0; 8];
        assert_eq!(rustix_io::read(&accepted, &mut bytes)?, bytes.len());
        assert_eq!(&bytes, b"accepted");
        assert_eq!(io.stream_count(), 0);

        drop((accepted, listener, peer));
        fs::remove_file(path)
    }

    #[test]
    fn pty_opener_reads_slave_close_as_eof() -> io::Result<()> {
        use soma_test_harness::{child_test, local_runtime};
        use tokio::io::AsyncReadExt;

        const CHILD_ENV: &str = "SOMA_PTY_OPENER_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(CHILD_ENV, "fd::tests::pty_opener_reads_slave_close_as_eof");
            return Ok(());
        }

        local_runtime::run_local(|| async {
            let (master, slave) = test_fixtures::open_pty()?;
            let mut stream = ReactorOpener.open_stream(DescriptorClass::Pty, master)?;

            drop(slave);

            assert_eq!(
                stream
                    .read(&mut [0])
                    .await?,
                0
            );
            Ok(())
        })?
    }

    #[test]
    fn terminal_opener_preserves_inherited_status_flags() -> io::Result<()> {
        use soma_test_harness::{child_test, local_runtime};

        const CHILD_ENV: &str = "SOMA_TERMINAL_OPENER_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "fd::tests::terminal_opener_preserves_inherited_status_flags",
            );
            return Ok(());
        }

        local_runtime::run_local(|| async {
            let (_master, slave) = test_fixtures::open_pty()?;
            let before = fcntl_getfl(&slave)?;
            let stream = ReactorOpener.open_stream(DescriptorClass::Terminal, slave)?;

            assert_eq!(
                fcntl_getfl(
                    stream
                        .fd()
                        .unwrap()
                )?,
                before
            );
            assert!(
                stream
                    .termios()
                    .is_ok()
            );
            let stream: Box<dyn Any> = stream;
            assert!(stream.is::<TtyStream>());
            Ok(())
        })?
    }

    #[tokio::test(flavor = "current_thread")]
    async fn pipe_opener_registers_a_nonblocking_byte_stream() -> io::Result<()> {
        use rustix::fs::OFlags;
        use rustix::{io as rustix_io, pipe};
        use tokio::io::AsyncReadExt;

        let (reader, writer) = pipe::pipe()?;
        let mut stream = ReactorOpener.open_stream(DescriptorClass::Pipe, reader)?;
        assert!(
            fcntl_getfl(
                stream
                    .fd()
                    .unwrap()
            )?
            .contains(OFlags::NONBLOCK)
        );

        rustix_io::write(writer, b"p")?;
        let mut byte = [0];

        stream
            .read_exact(&mut byte)
            .await?;

        assert_eq!(&byte, b"p");
        let stream: Box<dyn Any> = stream;
        assert!(stream.is::<FdStream>());
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn socket_opener_selects_the_descriptor_carrying_stream() -> io::Result<()> {
        use tokio::io::AsyncWriteExt;

        let (socket, mut peer) = UnixStream::pair()?;
        socket.set_nonblocking(/* nonblocking */ true)?;
        let mut stream = ReactorOpener.open_stream(DescriptorClass::Socket, socket.into())?;

        stream
            .write_all(b"s")
            .await?;

        let mut byte = [0];
        peer.read_exact(&mut byte)?;

        assert_eq!(&byte, b"s");
        let stream: Box<dyn Any> = stream;
        assert!(stream.is::<PeerSocket>());
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn file_opener_classifies_blocking_and_pollable_descriptors() -> io::Result<()> {
        use std::fs::File;

        let null = File::open("/dev/null")?;
        let stream: Box<dyn Any> = ReactorOpener.open_stream(DescriptorClass::File, null.into())?;
        assert!(stream.is::<BlockingFdStream>());

        let regular = File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))?;
        let stream: Box<dyn Any> = ReactorOpener.open_stream(DescriptorClass::File, regular.into())?;
        assert!(stream.is::<BlockingFdStream>());

        let (socket, _peer) = UnixStream::pair()?;
        let stream: Box<dyn Any> = ReactorOpener.open_stream(DescriptorClass::File, socket.into())?;
        assert!(stream.is::<FdStream>());
        Ok(())
    }

    fn assert_class_preserves_status_flags(descriptor: BorrowedFd<'_>, expected: FdClass) {
        let before = fcntl_getfl(descriptor).expect("F_GETFL before classify failed");

        assert_eq!(FdClass::of(descriptor).expect("descriptor classification failed"), expected);

        let after = fcntl_getfl(descriptor).expect("F_GETFL after classify failed");
        assert_eq!(after, before, "classification changed descriptor status flags");
        eprintln!("TRACE class={expected:?} fd={} flags={:#x}", descriptor.as_raw_fd(), after.bits());
    }

    fn regular_file_is_blocking_and_remains_owned_by_the_caller() -> io::Result<()> {
        let path = env::temp_dir().join(format!("soma-fd-regular-{}", process::id()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;

        assert_class_preserves_status_flags(file.as_fd(), FdClass::Blocking);
        file.write_all(b"owned")?;
        assert_eq!(
            file.metadata()?
                .len(),
            5
        );
        drop(file);
        fs::remove_file(path)
    }

    fn pipe_and_socketpair_remain_pollable_and_usable() -> io::Result<()> {
        let mut child = Command::new("/bin/printf")
            .arg("pipe")
            .stdout(Stdio::piped())
            .spawn()?;
        let mut pipe = child
            .stdout
            .take()
            .expect("child stdout was not piped");
        assert_class_preserves_status_flags(pipe.as_fd(), FdClass::Pollable);
        let mut pipe_bytes = [0; 4];
        pipe.read_exact(&mut pipe_bytes)?;
        assert_eq!(&pipe_bytes, b"pipe");
        assert!(
            child
                .wait()?
                .success()
        );

        let (mut left, mut right) = UnixStream::pair()?;
        assert_class_preserves_status_flags(left.as_fd(), FdClass::Pollable);
        assert_class_preserves_status_flags(right.as_fd(), FdClass::Pollable);
        left.write_all(b"socket")?;
        let mut socket_bytes = [0; 6];
        right.read_exact(&mut socket_bytes)?;
        assert_eq!(&socket_bytes, b"socket");
        Ok(())
    }

    fn owned_pty_remains_pollable() -> io::Result<()> {
        let (master, _slave) = test_fixtures::open_pty()?;
        assert_class_preserves_status_flags(master.as_fd(), FdClass::Pollable);
        assert_class_preserves_status_flags(master.as_fd(), FdClass::Pollable);
        Ok(())
    }

    fn linux_memory_devices_are_blocking_with_real_io() -> io::Result<()> {
        let mut null = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/null")?;
        assert_class_preserves_status_flags(null.as_fd(), FdClass::Blocking);
        null.write_all(b"null0000")?;
        let mut null_bytes = [0; 4];
        let null_read = null.read(&mut null_bytes)?;
        eprintln!("TRACE device=null write=8 read={null_read}");
        assert_eq!(null_read, 0);

        let mut full = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/full")?;
        assert_class_preserves_status_flags(full.as_fd(), FdClass::Blocking);
        let mut full_bytes = [1; 4];
        full.read_exact(&mut full_bytes)?;
        assert_eq!(full_bytes, [0; 4]);
        let full_error = full
            .write_all(b"full")
            .expect_err("/dev/full unexpectedly accepted a bounded write");
        eprintln!(
            "TRACE device=full read=4 write_error_kind={:?} write_errno={:?}",
            full_error.kind(),
            full_error.raw_os_error()
        );
        assert_eq!(full_error.raw_os_error(), Some(28));

        let mut zero = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/zero")?;
        assert_class_preserves_status_flags(zero.as_fd(), FdClass::Blocking);
        zero.write_all(b"zeroprob")?;
        let mut zero_bytes = [1; 8];
        zero.read_exact(&mut zero_bytes)?;
        eprintln!("TRACE device=zero write=8 read=8 bytes={zero_bytes:?}");
        assert_eq!(zero_bytes, [0; 8]);
        Ok(())
    }

    #[test]
    fn descriptor_contracts_run_in_private_sandboxes() {
        use std::env;

        use soma_test_harness::child_test;
        let executable = env::current_exe().expect("missing test executable");
        let child_name = concat!(module_path!(), "::descriptor_contract_child")
            .split_once("::")
            .expect("test module has no crate prefix")
            .1;
        for case in ["regular", "pipe-socket", "pty", "memory-devices"] {
            let output = Command::new("/usr/bin/prlimit")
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
sandbox_new_run wp6-fd-contract || exit $?
printf 'TRACE descriptor-case=%s run_root=%s\n' "$3" "$SANDBOX_RUN_ROOT"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
exec "${SANDBOX_BWRAP[@]}" --setenv SOMA_FD_CLASS_CASE "$3" \
    --chdir /tmp/work -- "$2" --exact "$4" --nocapture --test-threads=1
"#,
                    "fd-contract",
                ])
                .arg(child_test::repo_root())
                .arg(&executable)
                .arg(case)
                .arg(child_name)
                .output()
                .expect("failed to start private descriptor test");
            eprintln!("{}", String::from_utf8_lossy(&output.stdout));
            eprintln!("{}", String::from_utf8_lossy(&output.stderr));
            child_test::assert_one_test_ran(child_name, &output.stdout, &output.stderr);
            assert!(
                output
                    .status
                    .success(),
                "descriptor case {case} failed: {}",
                output.status
            );
        }
    }

    #[test]
    fn descriptor_contract_child() -> io::Result<()> {
        use std::env;
        let Some(case) = env::var_os("SOMA_FD_CLASS_CASE") else {
            return Ok(());
        };
        match case
            .to_str()
            .expect("non-UTF-8 descriptor case")
        {
            "regular" => regular_file_is_blocking_and_remains_owned_by_the_caller(),
            "pipe-socket" => pipe_and_socketpair_remain_pollable_and_usable(),
            "pty" => owned_pty_remains_pollable(),
            "memory-devices" => linux_memory_devices_are_blocking_with_real_io(),
            other => panic!("unknown descriptor case: {other}"),
        }
    }
}

use std::io;
use std::os::fd::BorrowedFd;

use rustix::fs::{FileType, fstat, major, minor};

const LINUX_MEMORY_DEVICE_MAJOR: u32 = 1;
const LINUX_NULL_MINOR: u32 = 3;
const LINUX_ZERO_MINOR: u32 = 5;
const LINUX_FULL_MINOR: u32 = 7;

/// Whether a borrowed descriptor uses reactor readiness or direct synchronous I/O.
/// Classification neither owns the descriptor nor proves that an I/O call cannot block.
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
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FdClass {
    /// Use reactor readiness for this descriptor; classification does not guarantee registration succeeds.
    Pollable,
    /// Use direct I/O without a reactor registration, according to the attached file/device class.
    Immediate(ImmediateKind),
}

/// File and Linux memory-device classes served without an `AsyncFd` registration.
/// These describe I/O behavior, not ownership; the caller still owns and closes the fd.
///
/// # Examples
///
/// ```
/// use std::io::Read;
/// use std::os::fd::AsFd;
///
/// use soma_runtime::fd::{FdClass, ImmediateKind};
///
/// let mut null = std::fs::File::open("/dev/null").unwrap();
/// assert_eq!(FdClass::of(null.as_fd()).unwrap(), FdClass::Immediate(ImmediateKind::Null));
/// assert_eq!(
///     null.read(&mut [0; 8])
///         .unwrap(),
///     0
/// );
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImmediateKind {
    /// A regular file identified by `fstat`, served synchronously rather than through reactor readiness.
    RegularFile,
    /// Linux `/dev/null`: reads return EOF and writes discard the supplied bytes.
    Null,
    /// Linux `/dev/full`: reads yield zero-valued bytes and writes fail with `ENOSPC`.
    Full,
    /// Linux `/dev/zero`: reads yield zero-valued bytes and writes discard the supplied bytes.
    Zero,
}

impl FdClass {
    /// Inspect descriptor metadata without changing its ownership or status flags.
    ///
    /// Regular files and Linux null/full/zero devices are immediate; every other class is
    /// treated as pollable. An `fstat` failure is propagated, and pollability is not tested
    /// by attempting a reactor registration here.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsFd;
    ///
    /// use soma_runtime::fd::{FdClass, ImmediateKind};
    ///
    /// let null = std::fs::File::open("/dev/null").unwrap();
    /// assert_eq!(FdClass::of(null.as_fd()).unwrap(), FdClass::Immediate(ImmediateKind::Null));
    /// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// assert_eq!(FdClass::of(socket.as_fd()).unwrap(), FdClass::Pollable);
    /// ```
    pub fn of(descriptor: BorrowedFd<'_>) -> io::Result<Self> {
        let metadata = fstat(descriptor)?;
        let file_type = FileType::from_raw_mode(metadata.st_mode);

        if file_type == FileType::RegularFile {
            return Ok(Self::Immediate(ImmediateKind::RegularFile));
        }
        if file_type != FileType::CharacterDevice {
            return Ok(Self::Pollable);
        }

        let device_major = major(metadata.st_rdev);
        let device_minor = minor(metadata.st_rdev);
        if device_major != LINUX_MEMORY_DEVICE_MAJOR {
            return Ok(Self::Pollable);
        }

        Ok(match device_minor {
            LINUX_NULL_MINOR => Self::Immediate(ImmediateKind::Null),
            LINUX_FULL_MINOR => Self::Immediate(ImmediateKind::Full),
            LINUX_ZERO_MINOR => Self::Immediate(ImmediateKind::Zero),
            _ => Self::Pollable,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};
    use std::{env, fs, process};

    use rustix::fs::fcntl_getfl;

    use super::*;
    use crate::test_fixtures;

    fn assert_class_preserves_status_flags(descriptor: BorrowedFd<'_>, expected: FdClass) {
        let before = fcntl_getfl(descriptor).expect("F_GETFL before classify failed");

        assert_eq!(FdClass::of(descriptor).expect("descriptor classification failed"), expected);

        let after = fcntl_getfl(descriptor).expect("F_GETFL after classify failed");
        assert_eq!(after, before, "classification changed descriptor status flags");
        eprintln!("TRACE class={expected:?} fd={} flags={:#x}", descriptor.as_raw_fd(), after.bits());
    }

    fn regular_file_is_immediate_and_remains_owned_by_the_caller() -> io::Result<()> {
        let path = env::temp_dir().join(format!("soma-fd-regular-{}", process::id()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;

        assert_class_preserves_status_flags(file.as_fd(), FdClass::Immediate(ImmediateKind::RegularFile));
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

    fn linux_memory_devices_are_explicit_immediate_classes_with_real_io() -> io::Result<()> {
        let mut null = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/null")?;
        assert_class_preserves_status_flags(null.as_fd(), FdClass::Immediate(ImmediateKind::Null));
        null.write_all(b"null0000")?;
        let mut null_bytes = [0; 4];
        let null_read = null.read(&mut null_bytes)?;
        eprintln!("TRACE device=null write=8 read={null_read}");
        assert_eq!(null_read, 0);

        let mut full = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/full")?;
        assert_class_preserves_status_flags(full.as_fd(), FdClass::Immediate(ImmediateKind::Full));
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
        assert_class_preserves_status_flags(zero.as_fd(), FdClass::Immediate(ImmediateKind::Zero));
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
            "regular" => regular_file_is_immediate_and_remains_owned_by_the_caller(),
            "pipe-socket" => pipe_and_socketpair_remain_pollable_and_usable(),
            "pty" => owned_pty_remains_pollable(),
            "memory-devices" => linux_memory_devices_are_explicit_immediate_classes_with_real_io(),
            other => panic!("unknown descriptor case: {other}"),
        }
    }
}

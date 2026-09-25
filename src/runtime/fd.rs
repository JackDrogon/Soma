use std::io;
use std::mem::MaybeUninit;
use std::os::fd::RawFd;

use core::ffi::c_uint;

use crate::platform::libc_bindings::{
    __S_IFMT, S_IFCHR, S_IFREG, fstat, gnu_dev_major, gnu_dev_minor, stat,
};

const LINUX_MEMORY_DEVICE_MAJOR: c_uint = 1;
const LINUX_NULL_MINOR: c_uint = 3;
const LINUX_ZERO_MINOR: c_uint = 5;
const LINUX_FULL_MINOR: c_uint = 7;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FdClass {
    Pollable,
    Immediate(ImmediateKind),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ImmediateKind {
    RegularFile,
    Null,
    Full,
    Zero,
}

pub(crate) fn classify(fd: RawFd) -> io::Result<FdClass> {
    let mut metadata = MaybeUninit::<stat>::uninit();
    // SAFETY: fstat borrows fd and initializes metadata on success. It neither
    // takes descriptor ownership nor changes descriptor status flags or offset.
    if unsafe { fstat(fd, metadata.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fstat returned success, so the complete stat object is initialized.
    let metadata = unsafe { metadata.assume_init() };
    let file_type = (metadata.st_mode as core::ffi::c_int) & __S_IFMT;

    if file_type == S_IFREG {
        return Ok(FdClass::Immediate(ImmediateKind::RegularFile));
    }
    if file_type != S_IFCHR {
        return Ok(FdClass::Pollable);
    }

    // SAFETY: st_rdev is a valid dev_t returned by fstat for this descriptor.
    let (major, minor) = unsafe {
        (
            gnu_dev_major(metadata.st_rdev),
            gnu_dev_minor(metadata.st_rdev),
        )
    };
    if major != LINUX_MEMORY_DEVICE_MAJOR {
        return Ok(FdClass::Pollable);
    }

    Ok(match minor {
        LINUX_NULL_MINOR => FdClass::Immediate(ImmediateKind::Null),
        LINUX_FULL_MINOR => FdClass::Immediate(ImmediateKind::Full),
        LINUX_ZERO_MINOR => FdClass::Immediate(ImmediateKind::Zero),
        _ => FdClass::Pollable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, RawFd};
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};

    use crate::platform::libc_bindings::{_exit, EBADF, F_GETFL, fcntl, forkpty, waitpid};

    fn assert_class_preserves_status_flags(fd: RawFd, expected: FdClass) {
        // SAFETY: the caller keeps fd owned and open for this complete observation.
        let before = unsafe { fcntl(fd, F_GETFL) };
        assert!(
            before >= 0,
            "F_GETFL before classify failed: {}",
            io::Error::last_os_error()
        );

        assert_eq!(
            classify(fd).expect("descriptor classification failed"),
            expected
        );

        // SAFETY: classify only borrowed fd, so the caller still owns an open descriptor.
        let after = unsafe { fcntl(fd, F_GETFL) };
        assert!(
            after >= 0,
            "F_GETFL after classify failed: {}",
            io::Error::last_os_error()
        );
        assert_eq!(
            after, before,
            "classification changed descriptor status flags"
        );
        eprintln!("TRACE class={expected:?} fd={fd} flags={after:#x}");
    }

    fn regular_file_is_immediate_and_remains_owned_by_the_caller() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("soma-fd-regular-{}", std::process::id()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;

        assert_class_preserves_status_flags(
            file.as_raw_fd(),
            FdClass::Immediate(ImmediateKind::RegularFile),
        );
        file.write_all(b"owned")?;
        assert_eq!(file.metadata()?.len(), 5);
        drop(file);
        std::fs::remove_file(path)
    }

    fn pipe_and_socketpair_remain_pollable_and_usable() -> io::Result<()> {
        let mut child = Command::new("/bin/printf")
            .arg("pipe")
            .stdout(Stdio::piped())
            .spawn()?;
        let mut pipe = child.stdout.take().expect("child stdout was not piped");
        assert_class_preserves_status_flags(pipe.as_raw_fd(), FdClass::Pollable);
        let mut pipe_bytes = [0; 4];
        pipe.read_exact(&mut pipe_bytes)?;
        assert_eq!(&pipe_bytes, b"pipe");
        assert!(child.wait()?.success());

        let (mut left, mut right) = UnixStream::pair()?;
        assert_class_preserves_status_flags(left.as_raw_fd(), FdClass::Pollable);
        assert_class_preserves_status_flags(right.as_raw_fd(), FdClass::Pollable);
        left.write_all(b"socket")?;
        let mut socket_bytes = [0; 6];
        right.read_exact(&mut socket_bytes)?;
        assert_eq!(&socket_bytes, b"socket");
        Ok(())
    }

    fn owned_pty_remains_pollable() -> io::Result<()> {
        let mut master = -1;
        // SAFETY: the parent receives exclusive ownership of master. The child
        // performs only the async-signal-safe _exit call after forkpty returns.
        let pid = unsafe {
            forkpty(
                &raw mut master,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if pid == 0 {
            unsafe { _exit(0) };
        }
        if pid < 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: only the parent reaches this point and it exclusively owns master.
        let master = unsafe { File::from_raw_fd(master) };
        assert_class_preserves_status_flags(master.as_raw_fd(), FdClass::Pollable);

        let mut status = 0;
        // SAFETY: pid is the unreaped child returned by forkpty.
        if unsafe { waitpid(pid, &raw mut status, 0) } != pid {
            return Err(io::Error::last_os_error());
        }
        assert_eq!(status, 0, "raw PTY child did not exit cleanly");
        Ok(())
    }

    fn linux_memory_devices_are_explicit_immediate_classes_with_real_io() -> io::Result<()> {
        let mut null = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/null")?;
        assert_class_preserves_status_flags(
            null.as_raw_fd(),
            FdClass::Immediate(ImmediateKind::Null),
        );
        null.write_all(b"null0000")?;
        let mut null_bytes = [0; 4];
        let null_read = null.read(&mut null_bytes)?;
        eprintln!("TRACE device=null write=8 read={null_read}");
        assert_eq!(null_read, 0);

        let mut full = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/full")?;
        assert_class_preserves_status_flags(
            full.as_raw_fd(),
            FdClass::Immediate(ImmediateKind::Full),
        );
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
        assert_class_preserves_status_flags(
            zero.as_raw_fd(),
            FdClass::Immediate(ImmediateKind::Zero),
        );
        zero.write_all(b"zeroprob")?;
        let mut zero_bytes = [1; 8];
        zero.read_exact(&mut zero_bytes)?;
        eprintln!("TRACE device=zero write=8 read=8 bytes={zero_bytes:?}");
        assert_eq!(zero_bytes, [0; 8]);
        Ok(())
    }

    fn invalid_descriptor_reports_ebadf() {
        let error = classify(-1).expect_err("invalid descriptor was classified");
        eprintln!(
            "TRACE invalid_fd=-1 error_kind={:?} errno={:?}",
            error.kind(),
            error.raw_os_error()
        );
        assert_eq!(error.raw_os_error(), Some(EBADF));
    }

    #[test]
    fn descriptor_contracts_run_in_private_sandboxes() {
        let executable = std::env::current_exe().expect("missing test executable");
        let child_name = concat!(module_path!(), "::descriptor_contract_child")
            .split_once("::")
            .expect("test module has no crate prefix")
            .1;
        for case in ["regular", "pipe-socket", "pty", "memory-devices", "invalid"] {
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
sandbox_new_run wp6-fd-contract || exit $?
printf 'TRACE descriptor-case=%s run_root=%s\n' "$3" "$SANDBOX_RUN_ROOT"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
exec "${SANDBOX_BWRAP[@]}" --setenv SOMA_FD_CLASS_CASE "$3" \
    --chdir /tmp/work -- "$2" --exact "$4" --nocapture --test-threads=1
"#,
                    "fd-contract",
                ])
                .arg(env!("CARGO_MANIFEST_DIR"))
                .arg(&executable)
                .arg(case)
                .arg(child_name)
                .status()
                .expect("failed to start private descriptor test");
            assert!(status.success(), "descriptor case {case} failed: {status}");
        }
    }

    #[test]
    fn descriptor_contract_child() -> io::Result<()> {
        let Some(case) = std::env::var_os("SOMA_FD_CLASS_CASE") else {
            return Ok(());
        };
        match case.to_str().expect("non-UTF-8 descriptor case") {
            "regular" => regular_file_is_immediate_and_remains_owned_by_the_caller(),
            "pipe-socket" => pipe_and_socketpair_remain_pollable_and_usable(),
            "pty" => owned_pty_remains_pollable(),
            "memory-devices" => linux_memory_devices_are_explicit_immediate_classes_with_real_io(),
            "invalid" => {
                invalid_descriptor_reports_ebadf();
                Ok(())
            }
            other => panic!("unknown descriptor case: {other}"),
        }
    }
}

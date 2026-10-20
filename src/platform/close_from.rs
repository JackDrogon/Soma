#![allow(unsafe_code)]

use nix::errno::Errno;
use nix::libc;
use rustix::fs::{Mode, OFlags, RawDir, SeekFrom, open, seek};
use rustix::io::Errno as IoErrno;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, RawFd};

/// Closes every descriptor numbered at least `lowest`, treating a negative bound as zero.
///
/// Ports glibc `closefrom`: try Linux `close_range`, then enumerate `/proc/self/fd`,
/// freeing a descriptor first if opening procfs fails from resource exhaustion.
/// Uses only stack storage and allocation-free OS calls, including after a multithreaded fork.
/// If the fallback cannot complete, writes the glibc diagnostic directly to fd 2 and aborts
/// the process without unwinding; a failed diagnostic write does not prevent the abort.
///
/// # Safety
/// The caller must exclusively control the descriptor table, normally in a just-forked child
/// or a single-threaded process immediately before exec. No closed descriptor may subsequently
/// be used through an existing owner or borrow, or closed again by its owner's destructor.
/// In a forked child, proceed only to exec or `_exit` without running inherited owners' Drop.
pub unsafe fn close_from(lowest: RawFd) {
    let lowest = lowest.max(0);
    // SAFETY: the caller relinquishes every descriptor in this range, including inherited owners.
    // The diagnostic is a live static byte slice; raw write also permits fd 2 to be closed.
    unsafe {
        // Step 1: use the kernel range operation whenever available.
        if libc::close_range(lowest as u32, u32::MAX, 0) == 0 {
            return;
        }

        // Step 2: retain glibc's procfs fallback for unsupported or denied close_range calls.
        if close_from_procfs(lowest) {
            return;
        }

        // Step 3: never execute a command with incompletely closed inherited descriptors.
        let message = b"*** closefrom failed to close a file descriptor ***: terminated\n";
        let _ = libc::write(
            libc::STDERR_FILENO,
            message
                .as_ptr()
                .cast(),
            message.len(),
        );
        std::process::abort();
    }
}

/// Enumerates procfs with glibc's resource-exhaustion retry and per-batch rewind rules.
///
/// # Safety
/// Requires a nonnegative bound and the same exclusive descriptor ownership as `close_from`.
unsafe fn close_from_procfs(lowest: RawFd) -> bool {
    // SAFETY: the caller relinquishes descriptors at or above lowest. Only procfs fd names
    // are closed; the directory itself is excluded and its sole OwnedFd closes it on every return.
    // libc close accepts stale/invalid numbers, unlike a fabricated BorrowedFd.
    unsafe {
        let mut directory = open(c"/proc/self/fd", OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty());
        if matches!(directory, Err(IoErrno::MFILE | IoErrno::NFILE | IoErrno::NOMEM)) {
            // One released descriptor may let procfs open even at the descriptor limit.
            for descriptor in lowest..RawFd::MAX {
                if libc::close(descriptor) == 0 || Errno::last() != Errno::EBADF {
                    break;
                }
            }
            directory = open(c"/proc/self/fd", OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty());
        }
        let Ok(directory) = directory else {
            return false;
        };

        let mut buffer = [MaybeUninit::uninit(); 1024];
        let mut entries = RawDir::new(&directory, &mut buffer);
        let mut closed = false;
        loop {
            let Some(entry) = entries.next() else {
                return true;
            };
            let Ok(entry) = entry else {
                return false;
            };
            let name = entry
                .file_name()
                .to_bytes();
            if !name.starts_with(b".") {
                // procfs supplies decimal fd numbers in the kernel's signed-int range.
                let mut descriptor = 0;
                for &digit in name
                    .iter()
                    .take_while(|digit| digit.is_ascii_digit())
                {
                    descriptor = 10 * descriptor + RawFd::from(digit - b'0');
                }
                if descriptor >= lowest && descriptor != directory.as_raw_fd() {
                    // Linux releases the descriptor even on EINTR/EIO; never retry its close.
                    let _ = libc::close(descriptor);
                    closed = true;
                }
            }

            // Rewind only after consuming the current getdents64 batch, not after each entry.
            if entries.is_buffer_empty() {
                if closed && seek(&directory, SeekFrom::Start(0)).is_err() {
                    return false;
                }
                closed = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::_exit;
    use crate::process::test_support::{ForkAllocatorTrapGuard, OwnedChild, SignalMaskGuard};
    use nix::unistd::{ForkResult, fork};
    use rustix::io::fcntl_dupfd_cloexec;
    use rustix::process::{Resource, getrlimit, setrlimit};
    use std::os::fd::IntoRawFd;

    #[derive(Clone, Copy, Debug)]
    enum CloseMethod {
        Range,
        Procfs,
        ProcfsAtLimit,
    }

    #[test]
    fn closes_from_bound_and_keeps_lower_descriptors() {
        run_probe(CloseMethod::Range, 80);
    }

    #[test]
    fn negative_bound_closes_from_zero() {
        run_probe(CloseMethod::Range, -7);
    }

    #[test]
    fn procfs_fallback_closes_multiple_batches_and_keeps_lower_descriptors() {
        run_probe(CloseMethod::Procfs, 80);
    }

    #[test]
    fn procfs_fallback_closes_its_directory_above_the_bound() {
        run_probe(CloseMethod::Procfs, 3);
    }

    #[test]
    fn procfs_fallback_retries_open_after_emfile() {
        run_probe(CloseMethod::ProcfsAtLimit, 80);
    }

    fn run_probe(method: CloseMethod, lowest: RawFd) {
        let source = open(c"/dev/null", OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty()).unwrap();
        let keep = fcntl_dupfd_cloexec(&source, 16).unwrap();
        assert!(keep.as_raw_fd() < 80, "fixture needs a preserved descriptor below the high range");
        // More entries than fit in one 1024-byte getdents64 batch.
        let descriptors: Vec<_> = (0..96)
            .map(|_| fcntl_dupfd_cloexec(&source, 80).unwrap())
            .collect();
        let last = descriptors
            .last()
            .unwrap()
            .as_raw_fd();
        let limit = u64::try_from(last + 1).unwrap();
        let mut signal_mask = SignalMaskGuard::block_all();
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        eprintln!("[close_from] phase=fork method={method:?} lowest={lowest} last={last}");

        // SAFETY: only the fork child closes its inherited descriptor table. It uses no allocation,
        // locks or assertions, probes raw fd numbers (not invalid BorrowedFds), and always _exits.
        // Parent-owned descriptor preparations stay live until the child has been reaped.
        let pid = unsafe {
            match fork().expect("close_from probe fork failed") {
                ForkResult::Parent {
                    child,
                } => child.as_raw(),
                ForkResult::Child => {
                    if matches!(method, CloseMethod::ProcfsAtLimit) {
                        let mut limits = getrlimit(Resource::Nofile);
                        limits.current = Some(limit);
                        if setrlimit(Resource::Nofile, limits).is_err() {
                            _exit(10);
                        }
                        loop {
                            match open(c"/dev/null", OFlags::RDONLY, Mode::empty()) {
                                Ok(descriptor) => {
                                    let _ = descriptor.into_raw_fd();
                                }
                                Err(IoErrno::MFILE) => break,
                                Err(_) => _exit(11),
                            }
                        }
                    }
                    match method {
                        CloseMethod::Range => close_from(lowest),
                        CloseMethod::Procfs | CloseMethod::ProcfsAtLimit => {
                            if !close_from_procfs(lowest) {
                                _exit(12);
                            }
                        }
                    }
                    for descriptor in lowest.max(0)..=last + 1 {
                        if libc::fcntl(descriptor, libc::F_GETFD) != -1 || Errno::last() != Errno::EBADF {
                            _exit(13);
                        }
                    }
                    if keep.as_raw_fd() < lowest && libc::fcntl(keep.as_raw_fd(), libc::F_GETFD) == -1 {
                        _exit(14);
                    }
                    _exit(0);
                }
            }
        };
        let mut child = OwnedChild::new(pid);
        signal_mask.restore();
        let status = child.wait_exited();
        assert_eq!(status, 0, "close_from probe method={method:?} lowest={lowest} status={status:#x}");
        eprintln!("[close_from] phase=reaped method={method:?} status={status}");
    }
}

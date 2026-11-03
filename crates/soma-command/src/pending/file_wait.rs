use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use bstr::BString;
use soma_error::error::{ClientError, Result};

/// A file's terminal payload, owned independently of the transfer's registry record.
#[derive(Debug)]
pub struct FileDone {
    /// The original raw path for command diagnostics and parsing.
    pub path: BString,
    /// All read bytes, or the terminal I/O failure.
    pub result: io::Result<Vec<u8>>,
}

impl FileDone {
    /// The bytes, or the failure as tmux reports it: `<strerror>: <path>`.
    /// # Errors
    /// Returns `ClientError::FileIo` carrying this file's path when the transfer failed.
    pub fn into_bytes(self) -> Result<Vec<u8>> {
        let Self {
            path,
            result,
        } = self;

        result.map_err(|source| {
            ClientError::FileIo {
                path,
                source,
            }
            .into()
        })
    }
}

/// Waits for terminal delivery without retaining the file registry or role state.
#[must_use = "await the file completion or drop it to abandon the wait"]
pub struct FileWait {
    // Only the operation's sender and its waiter share this single completion slot.
    slot: Rc<RefCell<FileSlot>>,
}

impl FileWait {
    /// Creates one operation's sender and sole waiter; dropping either does not cancel the other.
    pub(super) fn new() -> (Self, FileSender) {
        let slot = Rc::default();
        let sender = FileSender {
            slot: Rc::clone(&slot),
        };
        (
            Self {
                slot,
            },
            sender,
        )
    }
}

impl Future for FileWait {
    type Output = FileDone;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<FileDone> {
        let mut slot = self
            .slot
            .borrow_mut();
        if let Some(done) = slot
            .done
            .take()
        {
            return Poll::Ready(done);
        }
        let previous = slot
            .waker
            .replace(
                context
                    .waker()
                    .clone(),
            );
        drop(slot);
        drop(previous);
        Poll::Pending
    }
}

/// The operation's publication endpoint; an unfired sender leaves its waiter pending when dropped.
pub struct FileSender {
    slot: Rc<RefCell<FileSlot>>,
}

impl FileSender {
    /// Publishes at terminal file delivery, ending the slot borrow before waking the command.
    pub(super) fn complete(&self, done: FileDone) {
        let waker = {
            let mut slot = self
                .slot
                .borrow_mut();
            slot.done = Some(done);
            slot.waker
                .take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// The single publication and latest polling context, with no resource ownership.
#[derive(Default)]
struct FileSlot {
    done: Option<FileDone>,
    waker: Option<Waker>,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    use super::*;

    /// Shared only with standard wakers to observe which poll is notified.
    #[derive(Default)]
    struct WakeCount(AtomicUsize);

    impl Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn completion_wakes_latest_waiter_and_transfers_owned_path_and_bytes() {
        let (mut wait, sender) = FileWait::new();
        let previous = Arc::new(WakeCount::default());
        let current = Arc::new(WakeCount::default());
        for wakes in [&previous, &current] {
            let waker = Waker::from(Arc::clone(wakes));
            assert!(
                Pin::new(&mut wait)
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            );
        }
        let path = BString::from(b"file-\xff".as_slice());
        let bytes = b"contents\0\xff".to_vec();
        let path_address = path.as_ptr();
        let bytes_address = bytes.as_ptr();
        sender.complete(FileDone {
            path,
            result: Ok(bytes),
        });
        drop(sender);

        assert_eq!(
            previous
                .0
                .load(Ordering::Relaxed),
            0
        );
        assert_eq!(
            current
                .0
                .load(Ordering::Relaxed),
            1
        );
        let Poll::Ready(done) = Pin::new(&mut wait).poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("terminal delivery must be ready");
        };
        assert_eq!(done.path, b"file-\xff".as_slice());
        assert_eq!(
            done.path
                .as_ptr(),
            path_address
        );
        let bytes = done
            .result
            .unwrap();
        assert_eq!(bytes, b"contents\0\xff");
        assert_eq!(bytes.as_ptr(), bytes_address);
    }

    #[test]
    fn early_failure_is_ready_on_first_poll() {
        let (mut wait, sender) = FileWait::new();
        sender.complete(FileDone {
            path: "missing".into(),
            result: Err(io::Error::from(io::ErrorKind::NotFound)),
        });
        let Poll::Ready(done) = Pin::new(&mut wait).poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("inline refusal must be ready");
        };
        assert_eq!(done.path, "missing");
        assert_eq!(
            done.result
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn into_bytes_keeps_successful_bytes_and_names_the_path_in_failures() {
        use soma_error::error::Message;

        let read = FileDone {
            path: "present".into(),
            result: Ok(b"bytes".to_vec()),
        };
        assert_eq!(
            read.into_bytes()
                .unwrap(),
            b"bytes"
        );

        let failed = FileDone {
            path: BString::from(&b"missing-\xff"[..]),
            result: Err(io::Error::from_raw_os_error(2)),
        };
        let message = failed
            .into_bytes()
            .unwrap_err()
            .message();
        assert!(message.ends_with(b": missing-\xff"), "{message:?}");
    }

    #[test]
    fn abandoned_waiter_does_not_prevent_delivery_or_retain_the_slot() {
        let (wait, sender) = FileWait::new();
        let slot = Rc::downgrade(&wait.slot);
        drop(wait);
        sender.complete(FileDone {
            path: "unused".into(),
            result: Ok(Vec::new()),
        });
        drop(sender);
        assert!(
            slot.upgrade()
                .is_none()
        );
    }

    #[test]
    fn dropped_sender_leaves_the_waiter_pending() {
        let (mut wait, sender) = FileWait::new();
        drop(sender);
        assert!(
            Pin::new(&mut wait)
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
    }
}

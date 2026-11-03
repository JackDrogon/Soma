use std::cell::RefCell;
use std::collections::VecDeque;
use std::future;
use std::rc::Rc;

use rustix::net::{self, Shutdown};
use soma_id::identity::JobId;
use soma_resource::child_wait::ChildWait;
use soma_resource::kind::Fd;
use soma_resource::port::{Port, Read};

/// What a job's session reports to the role, which dispatches it synchronously in its job pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobReport {
    /// A read appended child output to the job's stream (upstream `job_read_callback()`).
    Output(JobId),
    /// The stream reached EOF or failed (upstream `job_error_callback()`); no further output follows.
    Ended(JobId),
    /// The child was reaped, with its raw wait status (upstream `job_check_died()`).
    Reaped(JobId, i32),
    /// Both the stream's end and the child's reap have been reported.
    Finished(JobId),
    /// The job was closed without completion; its release waits for the job pass.
    Cancelled(JobId),
}

/// Session reports waiting for the role's job pass, oldest first.
#[derive(Debug, Default)]
pub(crate) struct JobReports(RefCell<VecDeque<JobReport>>);

impl JobReports {
    pub(crate) fn push(&self, report: JobReport) {
        self.0
            .borrow_mut()
            .push_back(report);
    }

    pub(crate) fn pop(&self) -> Option<JobReport> {
        self.0
            .borrow_mut()
            .pop_front()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0
            .borrow()
            .is_empty()
    }
}

/// One job as its tasks see it: the reader and child wait report completion together, while the writer half-closes
/// once the child has all its input. Neither touches the job record; the role's job pass applies the reports.
pub(crate) struct JobSession {
    id: JobId,
    port: Port<Fd>,
    reports: Rc<JobReports>,
}

impl JobSession {
    pub(crate) fn new(id: JobId, port: Port<Fd>, reports: Rc<JobReports>) -> Self {
        Self {
            id,
            port,
            reports,
        }
    }

    /// EOF and reaping can arrive in either order: `join` represents the "both arrived" state that two flags used to
    /// encode (resource-layer-design §8.8). Owning the child wait here also forgets it when this task is cancelled.
    pub(crate) async fn run_until_finished(self, child: ChildWait) {
        let reader = self.run_reader();
        let reaper = async {
            let status = child
                .wait()
                .await;
            self.reports
                .push(JobReport::Reaped(self.id, status));
        };
        future::join!(reader, reaper).await;
        self.reports
            .push(JobReport::Finished(self.id));
    }

    /// Reads for as long as the child writes (upstream keeps `EV_READ` enabled until the error callback). Every read
    /// leaves its bytes in the stream's input for the job's owner and reports `Output`; EOF or a read or write
    /// failure reports `Ended` once and stops.
    async fn run_reader(&self) {
        loop {
            let read = self
                .port
                .read()
                .await;
            match read {
                Ok(Read::Data(_)) => self
                    .reports
                    .push(JobReport::Output(self.id)),
                Ok(Read::Eof) | Err(_) => {
                    self.reports
                        .push(JobReport::Ended(self.id));
                    return;
                }
            }
        }
    }

    /// Upstream `job_write_callback()` without `JOB_KEEPWRITE`: once a write leaves nothing queued, shut down the
    /// write direction so the child sees EOF, and write no more. Like upstream, a failed `shutdown` (a PTY master
    /// is not a socket) is ignored; a failed write ends the stream, which the reader reports.
    pub(crate) async fn run_writer(self) {
        loop {
            let written = self
                .port
                .written()
                .await;
            if written.is_err() {
                return;
            }
            if self
                .port
                .pending_write()
                == 0
            {
                let _ = self
                    .port
                    .with_fd(|fd| net::shutdown(fd, Shutdown::Write));
                self.port
                    .set_writable(false);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write};
    use std::iter;
    use std::net::Shutdown as SocketShutdown;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use soma_resource::handle::Handle;
    use soma_resource::io::Io;
    use soma_runtime::stream::fd_stream::FdStream;
    use soma_test_harness::local_runtime;
    use tokio::task::{self, JoinHandle};
    use tokio::time;

    use super::*;

    /// A job stream over one end of a socket pair, with its I/O loop running; the other end plays the child.
    struct Child {
        id: JobId,
        io: Rc<Io>,
        handle: Handle<Fd>,
        port: Port<Fd>,
        reports: Rc<JobReports>,
        io_loop: JoinHandle<()>,
        end: UnixStream,
    }

    impl Child {
        fn spawn() -> Self {
            let (parent, end) = UnixStream::pair().unwrap();
            let io = Rc::new(Io::default());
            let handle = io.open::<Fd>(Box::new(FdStream::new(parent.into()).unwrap()));
            let port = io.port(handle.reference());
            let io_loop = task::spawn_local(
                port.clone()
                    .io_loop(),
            );
            Self {
                id: JobId::new(1).expect("nonzero job id"),
                io,
                handle,
                port,
                reports: Rc::default(),
                io_loop,
                end,
            }
        }

        fn session(&self) -> JobSession {
            JobSession::new(
                self.id,
                self.port
                    .clone(),
                Rc::clone(&self.reports),
            )
        }

        fn reports(&self) -> Vec<JobReport> {
            iter::from_fn(|| {
                self.reports
                    .pop()
            })
            .collect()
        }

        async fn close(self) {
            drop(self.handle);
            self.io_loop
                .await
                .unwrap();
        }
    }

    /// Output stays in the stream for the owner, and finishing reports both facts before `Finished`.
    #[test]
    fn the_session_reports_each_read_and_finishes_after_reaping_and_eof() {
        local_runtime::run_local(|| async {
            // Given
            let mut child = Child::spawn();
            let wait = child
                .io
                .expect_child(42);
            let finish = task::spawn_local(
                child
                    .session()
                    .run_until_finished(wait),
            );
            assert!(
                child
                    .io
                    .complete_wait(42, 7 << 8)
            );
            task::yield_now().await;
            assert_eq!(child.reports(), [JobReport::Reaped(child.id, 7 << 8)]);
            assert!(!finish.is_finished(), "reaping alone must not finish the session");

            // When
            child
                .end
                .write_all(b"out")
                .unwrap();
            while child
                .reports
                .is_empty()
            {
                task::yield_now().await;
            }
            child
                .end
                .shutdown(SocketShutdown::Write)
                .unwrap();
            time::timeout(Duration::from_secs(2), finish)
                .await
                .expect("the session did not finish after EOF and reaping")
                .unwrap();

            // Then
            assert_eq!(
                child.reports(),
                [JobReport::Output(child.id), JobReport::Ended(child.id), JobReport::Finished(child.id)]
            );
            assert!(
                !child
                    .io
                    .complete_wait(42, 0),
                "finishing drops the child wait"
            );
            let output = child
                .port
                .with_unread(
                    child
                        .port
                        .start(),
                    <[u8]>::to_vec,
                );
            assert_eq!(output, b"out");
            child
                .close()
                .await;
        })
        .unwrap();
    }

    /// Once its input is written the child sees EOF, and nothing queued later is written.
    #[test]
    fn the_writer_half_closes_once_the_queue_drains() {
        local_runtime::run_local(|| async {
            // Given
            let mut child = Child::spawn();
            let writer = task::spawn_local(
                child
                    .session()
                    .run_writer(),
            );

            // When
            child
                .port
                .write(b"input");
            time::timeout(Duration::from_secs(2), writer)
                .await
                .expect("the writer did not finish after the queue drained")
                .unwrap();
            child
                .port
                .write(b"late");

            // Then
            let mut received = Vec::new();
            child
                .end
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            child
                .end
                .read_to_end(&mut received)
                .unwrap();
            assert_eq!(received, b"input", "the child reads its input, then EOF");
            assert!(
                child
                    .reports()
                    .is_empty(),
                "the writer reports nothing"
            );
            child
                .close()
                .await;
        })
        .unwrap();
    }
}

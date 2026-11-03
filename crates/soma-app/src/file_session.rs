//! The client process's local file streams: one I/O loop and one session per stream, in the file phase.
//!
//! Upstream services each `client_file` through its bufferevent callbacks (`file_read_callback()`,
//! `file_write_callback()` and their error callbacks); here a session loop waits on the stream and hands each step to
//! `LocalFiles`, which owns the rules. The file pass inside the client role's loop is tested with the role in
//! `role/client/client_role.rs`, which installs the role that holds the server peer.

use std::sync::{Arc, Weak};

use soma_client::file::client_file_io::FileDirection;
use soma_client::file::local_files::LocalFiles;
use soma_id::model_key::ClientFileKey;
use soma_resource::kind::Fd;
use soma_resource::port::Port;

use crate::core::CoreState;
use crate::phases::FILE;

/// One local stream as its session sees it; the session holds the role root weakly so the stream's task scope never
/// keeps the root alive.
pub(crate) struct FileSession {
    root: Weak<CoreState>,
    key: ClientFileKey,
}

impl FileSession {
    /// Starts the I/O loop and session of every stream opened since the last pass.
    pub(crate) fn start_all(root: &Arc<CoreState>) {
        let spawner = root.spawner();
        LocalFiles::new(root.client_borrow()).start_streams(|key, direction, port, tasks| {
            spawner.spawn_io_loop(
                tasks,
                "file-io",
                FILE,
                port.clone()
                    .io_loop(),
            );
            let session = Self {
                root: Arc::downgrade(root),
                key,
            };
            match direction {
                FileDirection::Read => spawner.spawn(tasks, "file-read", FILE, session.run_read(port)),
                FileDirection::Write => spawner.spawn(tasks, "file-write", FILE, session.run_write(port)),
            }
        });
    }

    /// Reads until the stream ends; each read's bytes go to the peer before the next read is asked for.
    async fn run_read(self, port: Port<Fd>) {
        loop {
            let read = port
                .read()
                .await;
            if self.with(|files| files.stream_read(self.key, read)) != Some(true) {
                return;
            }
        }
    }

    /// Follows write progress until the stream finishes or fails.
    async fn run_write(self, port: Port<Fd>) {
        loop {
            let progress = port
                .written()
                .await;
            if self.with(|files| files.stream_written(self.key, progress)) != Some(true) {
                return;
            }
        }
    }

    /// Runs `f` on the role's local files; `None` once the role root is gone. The strong root lives only for the
    /// call, never across a wait.
    fn with<R>(&self, f: impl FnOnce(LocalFiles<'_>) -> R) -> Option<R> {
        let core = self
            .root
            .upgrade()?;
        Some(f(LocalFiles::new(core.client_borrow())))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;
    use std::time::Duration;

    use soma_resource::io::Io;
    use soma_runtime::stream::fd_stream::FdStream;
    use soma_slots::slot_map::SlotMap;
    use soma_test_harness::local_runtime;
    use tokio::{task, time};

    use super::*;

    /// A session whose role is gone; its key comes from a throwaway map, since no step may reach the files.
    fn orphaned_session() -> FileSession {
        FileSession {
            root: Weak::new(),
            key: SlotMap::<ClientFileKey, ()>::new().insert(()),
        }
    }

    /// Without its role root, a session ends at its next step instead of keeping the stream's task scope waiting.
    #[test]
    fn sessions_end_at_their_next_step_once_the_role_root_is_gone() {
        local_runtime::run_local(|| async {
            // Given: a socket served by its I/O loop.
            let (local, mut remote) = UnixStream::pair().unwrap();
            let io = Rc::new(Io::default());
            let handle = io.open::<Fd>(Box::new(FdStream::new(local.into()).unwrap()));
            let port = io.port(handle.reference());
            let io_loop = task::spawn_local(
                port.clone()
                    .io_loop(),
            );

            // When: a read completes for a read session, and a write makes progress for a write session.
            remote
                .write_all(b"x")
                .unwrap();
            let read = time::timeout(Duration::from_secs(2), orphaned_session().run_read(port.clone())).await;
            port.write(b"y");
            let written = time::timeout(Duration::from_secs(2), orphaned_session().run_write(port)).await;

            // Then
            assert!(read.is_ok(), "the read session kept waiting without its root");
            assert!(written.is_ok(), "the write session kept waiting without its root");
            drop(handle);
            io_loop
                .await
                .unwrap();
        })
        .unwrap();
    }
}

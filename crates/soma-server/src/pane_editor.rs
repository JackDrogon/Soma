use rustix::process::Signal;
use soma_kernel::model_key::PaneKey;
use soma_mux::window::flags::PaneFlags;
use soma_mux::window::panes::Panes;
use soma_process::pane::editor_file::EditorFile;
use soma_ui::pane::editor_completion::EditorContinuation;

use super::server_borrow::ServerBorrow;

/// Owned output and continuation whose file must remain linked through command-side delivery.
pub struct EditorDelivery {
    /// Command-side work selected when the editor was opened, with its mode latch already closed.
    pub continuation: EditorContinuation,
    /// Raw edited file contents read after a successful editor exit.
    pub bytes: Vec<u8>,
    /// Temporary-file owner kept alive until command-side delivery finishes, then unlinked on drop.
    pub file: Box<EditorFile>,
}

/// Port of `spawn_editor_finish()`: detaches owners and closes the mode latch before returning business output.
/// Empty or discarded output releases its owners here; successful business output retains the file until delivery.
pub fn finish_editor(server: ServerBorrow<'_>, pane: PaneKey) -> Option<EditorDelivery> {
    // Step 1: take both owners before file I/O or a reentrant completion callback.
    let (file, flags, exit_status) = Panes::new(server.mux()).finish_editor(pane)?;
    let ui = server.ui();
    let completion = ui
        .with_pane_ui_mut(pane, |ui| ui.take_editor_completion())
        .flatten()
        .expect("editor completion is installed");

    // Step 2: preserve the original wait-status decoding and fixed-length file read.
    let mut status = 128 + Signal::HUP.as_raw();
    if flags.contains(PaneFlags::STATUSREADY) {
        if exit_status & 0x7f == 0 {
            status = (exit_status & 0xff00) >> 8;
        } else if ((exit_status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            status = (exit_status & 0x7f) + 128;
        }
    }
    let continuation = completion
        .borrow_mut()
        .take();
    let Some(continuation) = continuation else {
        drop(file);
        return None;
    };
    let bytes = if status == 0 {
        file.read_buffer()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    // Step 3: cleanup precedes business delivery, and every completion precedes unlink.
    server
        .ui()
        .with_mode(|input| continuation.close(input));
    if bytes.is_empty() || matches!(continuation, EditorContinuation::Discard) {
        drop(continuation);
        drop(bytes);
        drop(file);
        return None;
    }
    Some(EditorDelivery {
        continuation,
        bytes,
        file,
    })
}

/// Abandons an editor at teardown without dispatching command business work.
/// STATUSREADY is only set by record_exit_status, immediately followed by the app's finish_editor;
/// therefore production teardown cannot have an undelivered nonempty business result.
pub(crate) fn abandon_editor(server: ServerBorrow<'_>, pane: PaneKey) {
    drop(finish_editor(server, pane));
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use soma_ui::pane::editor_completion::spawn_cancel_editor;

    use super::*;
    use crate::test_fixtures::ServerFixture;

    /// Installs an editor over `contents` with a business continuation and records a successful exit; returns the
    /// file's path.
    fn exited_editor(server: ServerBorrow<'_>, pane: PaneKey, name: &str, contents: &[u8]) -> PathBuf {
        use std::cell::RefCell;
        use std::fs;
        use std::os::unix::ffi::OsStrExt;
        use std::rc::{Rc, Weak};

        use bstr::BString;
        use soma_test_harness::child_run;
        use soma_ui::pane::editor_completion::BufferEditState;

        let path = child_run::new_run_root(name).join("replacement");
        fs::write(&path, contents).unwrap();
        let file = Box::new(EditorFile::new(
            Some(BString::from(
                path.as_os_str()
                    .as_bytes(),
            )),
            Some(42),
        ));
        server
            .mux()
            .with_pane_process_mut(pane, |record| {
                assert!(
                    record
                        .process_mut()
                        .install_editor(file)
                        .is_none()
                )
            });
        let continuation = EditorContinuation::BufferEdit(BufferEditState {
            mode: Weak::new(),
            name: BString::from("buffer0"),
            order: 0,
        });
        let replaced = server
            .ui()
            .with_pane_ui_mut(pane, |ui| ui.install_editor_completion(Rc::new(RefCell::new(Some(continuation)))))
            .unwrap();
        drop(replaced);
        server
            .mux()
            .with_registry_and_pane_process_mut(|registry, processes| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .record_exit_status(
                        processes
                            .get_mut(pane)
                            .unwrap()
                            .process_mut(),
                        0,
                    );
            });
        path
    }

    /// Both owners are detached by the first finish, so a second finish is a no-op.
    fn assert_detached(server: ServerBorrow<'_>, pane: PaneKey) {
        let ui = server.ui();
        assert!(
            ui.with_pane_ui_mut(pane, |ui| ui.take_editor_completion())
                .flatten()
                .is_none()
        );
        assert!(
            !server
                .mux()
                .with_pane_process_mut(pane, |record| record
                    .process()
                    .editor_pending())
                .unwrap()
        );
        assert!(finish_editor(server, pane).is_none());
    }

    /// C spawn.c:675-696: an empty successful file has nothing to deliver, so finishing releases the continuation
    /// and unlinks the file at once.
    #[test]
    fn successful_empty_file_is_released_and_unlinked() {
        use crate::test_fixtures;

        let fixture = ServerFixture::new();
        let server = fixture.borrow();
        let (_, pane) = test_fixtures::window_with_pane(server);
        let path = exited_editor(server, pane, "editor-empty", b"");

        assert!(finish_editor(server, pane).is_none());

        assert!(!path.exists(), "empty output must unlink its file");
        assert_detached(server, pane);
    }

    /// Nonempty business output is handed to the caller with its file still linked; dropping the delivery unlinks it.
    #[test]
    fn nonempty_output_keeps_the_file_until_delivery_drops() {
        use crate::test_fixtures;

        let fixture = ServerFixture::new();
        let server = fixture.borrow();
        let (_, pane) = test_fixtures::window_with_pane(server);
        let path = exited_editor(server, pane, "editor-nonempty", b"edited\xff");

        let delivery = finish_editor(server, pane).expect("nonempty output is delivered");

        assert_eq!(delivery.bytes, b"edited\xff");
        assert!(matches!(delivery.continuation, EditorContinuation::BufferEdit(_)));
        assert!(path.exists(), "the file must stay linked until delivery finishes");
        assert_detached(server, pane);
        drop(delivery);
        assert!(!path.exists());
    }

    /// C spawn.c:631-632,654-655 makes absent cancellation and completion owners no-ops.
    #[test]
    fn absent_editor_cancel_and_finish_are_noops() {
        use crate::test_fixtures;

        let fixture = ServerFixture::new();
        let server = fixture.borrow();
        let (_, pane) = test_fixtures::window_with_pane(server);

        spawn_cancel_editor(None);
        assert!(finish_editor(server, pane).is_none());
        assert!(finish_editor(server, pane).is_none());

        let ui = server.ui();
        assert!(
            ui.with_pane_ui_mut(pane, |ui| ui.take_editor_completion())
                .flatten()
                .is_none()
        );
        assert!(
            !server
                .mux()
                .with_pane_process_mut(pane, |record| record
                    .process()
                    .editor_pending())
                .unwrap()
        );
    }
}

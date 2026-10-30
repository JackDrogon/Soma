use super::ServerBorrow;
use crate::kernel::model_key::PaneKey;
use crate::mux::window::{PaneFlags, Panes};
use crate::process::EditorFile;
use crate::ui::pane::EditorContinuation;
use nix::sys::signal::Signal;

/// Owned output and continuation whose file must remain linked through command-side delivery.
pub struct EditorDelivery {
    pub continuation: EditorContinuation,
    pub bytes: Vec<u8>,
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
    let mut status = 128 + Signal::SIGHUP as i32;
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
    if bytes.is_empty() {
        match continuation {
            EditorContinuation::Probe(observer) => editor_probe::run(server, bytes, observer),
            continuation => drop(continuation),
        }
        drop(file);
        return None;
    }
    if matches!(continuation, EditorContinuation::Discard) {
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

/// Test builds (and other crates' tests, through server's `test-support`) run an editor probe's observer, which only
/// `test_support::editor_probe::completion` builds.
#[cfg(any(test, feature = "test-support"))]
pub mod editor_probe {
    pub use crate::server::test_support::editor_probe::run;
}

/// Without server's test support nothing can build an editor observer. The probe itself may still be inhabited (ui's
/// test support can be on in the same build), so it is not destructured.
#[cfg(not(any(test, feature = "test-support")))]
pub mod editor_probe {
    use crate::server::ServerBorrow;
    use crate::ui::pane::editor_completion::probe::EditorProbe;

    /// Never reached: there is no editor observer to run.
    pub fn run(_: ServerBorrow<'_>, _: Vec<u8>, _: EditorProbe) {}
}

/// Abandons an editor at teardown without dispatching command business work.
/// STATUSREADY is only set by record_exit_status, immediately followed by the app's finish_editor;
/// therefore production teardown cannot have an undelivered nonempty business result.
pub(crate) fn abandon_editor(server: ServerBorrow<'_>, pane: PaneKey) {
    drop(finish_editor(server, pane));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::test_support::ServerFixture;
    use crate::server::test_support::editor_probe as probe;
    use crate::ui::pane::editor_completion::spawn_cancel_editor;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// C spawn.c:675-696 delivers an empty successful file once, with unlink after reentrant completion.
    #[test]
    fn successful_empty_file_delivers_once_before_unlink() {
        use crate::kernel::geometry::Size;
        use bstr::BString;
        use std::os::unix::ffi::OsStrExt;

        let fixture = ServerFixture::new();
        let server = fixture.borrow();
        let pane = crate::ui::test_support::pane(server.ui(), Size::default());
        let root = soma_test_harness::new_run_root("editor-empty");
        let path = root.join("replacement");
        std::fs::write(&path, b"").unwrap();
        let file = Box::new(EditorFile::new(
            Some(BString::from(
                path.as_os_str()
                    .as_bytes(),
            )),
            42,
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
        let received = Rc::new(RefCell::new(Vec::new()));
        let output = Rc::clone(&received);
        let callback_path = path.clone();
        let replaced = server
            .ui()
            .with_pane_ui_mut(pane, |ui| {
                ui.install_editor_completion(Rc::new(RefCell::new(Some(probe::completion(
                    move |server, bytes| {
                        assert!(callback_path.exists(), "file was unlinked before completion");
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
                        assert!(crate::server::pane_editor::finish_editor(server, pane).is_none());
                        output
                            .borrow_mut()
                            .push(bytes);
                    },
                )))))
            })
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

        assert!(crate::server::pane_editor::finish_editor(server, pane).is_none());
        assert!(crate::server::pane_editor::finish_editor(server, pane).is_none());

        assert_eq!(*received.borrow(), [Vec::<u8>::new()]);
        assert!(!path.exists());
    }

    /// C spawn.c:631-632,654-655 makes absent cancellation and completion owners no-ops.
    #[test]
    fn absent_editor_cancel_and_finish_are_noops() {
        use crate::kernel::geometry::Size;

        let fixture = ServerFixture::new();
        let server = fixture.borrow();
        let pane = crate::ui::test_support::pane(server.ui(), Size::default());

        spawn_cancel_editor(None);
        assert!(crate::server::pane_editor::finish_editor(server, pane).is_none());
        assert!(crate::server::pane_editor::finish_editor(server, pane).is_none());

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

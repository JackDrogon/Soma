use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::ui::mode::ModeBorrow;
use crate::ui::mode::buffer::buffer_mode_state::BufferModeState;
use crate::ui::mode::customize::customize_item::CustomizeItem;
use bstr::BString;

/// One-shot editor completion data shared by the pane owner and its cancellation handle.
pub enum EditorContinuation {
    BufferEdit(BufferEditState),
    CustomizeEdit(CustomizeEditState),
    Discard,
    #[allow(dead_code, reason = "the probe payload is deliberately uninhabited outside tests")]
    Probe(probe::EditorProbe),
}

/// Original buffer identity and a non-owning link to the mode that opened its editor.
pub struct BufferEditState {
    pub mode: Weak<RefCell<BufferModeState>>,
    pub name: BString,
    pub order: u32,
}

impl BufferEditState {
    /// Retained mode storage is not sufficient: its exact tree instance must still be live.
    pub fn live_mode(&self, input: ModeBorrow<'_>) -> Option<Rc<RefCell<BufferModeState>>> {
        self.mode
            .upgrade()
            .filter(|state| {
                state
                    .borrow()
                    .tree()
                    .is_live(input)
            })
    }
}

/// Retained customize row whose weak mode identity cannot keep an exited mode alive.
pub struct CustomizeEditState {
    pub edit_type: CustomizeEditKind,
    pub item: Rc<CustomizeItem>,
}

/// Destination selecting the command-side parsing and commit rules for an editor result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeEditKind {
    Option,
    KeyCommand,
    KeyNote,
    Environment,
}

impl EditorContinuation {
    /// Clears the still-live mode's editor latch before inspecting or delivering replacement bytes.
    pub fn close(&self, input: ModeBorrow<'_>) {
        match self {
            Self::BufferEdit(edit) => {
                if let Some(state) = edit.live_mode(input) {
                    state
                        .borrow_mut()
                        .set_editor(None);
                }
            }
            Self::CustomizeEdit(edit) => {
                if let Some(state) = edit
                    .item
                    .mode()
                    .upgrade()
                {
                    state
                        .borrow_mut()
                        .set_editor(None);
                }
            }
            Self::Discard | Self::Probe(_) => {}
        }
    }
}

/// Pathless cancellation handle sharing the pane presentation's one-shot editor completion slot.
/// Mirrors the non-owning part of `struct spawn_editor_state`; dropping the handle alone neither
/// cancels delivery nor removes the file. File ownership belongs to the process companion.
pub struct SpawnEditorState {
    pid: i32,
    callback: Rc<RefCell<Option<EditorContinuation>>>,
}

impl SpawnEditorState {
    /// Shares the spawned editor's completion slot without transferring temporary-file ownership.
    /// The pane state remains responsible for completion and cleanup; dropping this
    /// pathless handle alone neither cancels delivery nor removes the file.
    pub fn new(pid: i32, callback: Rc<RefCell<Option<EditorContinuation>>>) -> Self {
        Self {
            pid,
            callback,
        }
    }

    /// The editor pane's process; handles are only given out once it has spawned.
    pub fn pid(&self) -> i32 {
        self.pid
    }

    /// Detaches the shared continuation before delivery or destruction can re-enter.
    /// Returns `None` after either completion or cancellation has already consumed it.
    fn take_callback(&self) -> Option<EditorContinuation> {
        self.callback
            .borrow_mut()
            .take()
    }
}

/// Cancels editor result delivery without killing the process or removing its temporary file.
/// Port of `spawn_cancel_editor()`; `None` is a no-op. Consumes the shared continuation,
/// so either a pane owner or cancellation handle can prevent later completion.
pub fn spawn_cancel_editor(editor: Option<&SpawnEditorState>) {
    if let Some(editor) = editor {
        drop(editor.take_callback());
    }
}

/// Production cannot construct an arbitrary editor completion observer.
#[cfg(not(test))]
pub mod probe {
    /// No production editor can carry an arbitrary completion callback.
    pub enum EditorProbe {}

    /// Generic only so the uninhabited production observer does not depend on the root type.
    pub fn run<R>(_: R, _: Vec<u8>, probe: EditorProbe) {
        match probe {}
    }
}

/// Completion-stack witnesses retain the production continuation and storage representation.
#[cfg(test)]
pub(crate) mod probe {
    use crate::server::ServerBorrow;

    type CompletionObserver = dyn FnOnce(ServerBorrow<'_>, Vec<u8>);

    pub(crate) struct EditorProbe(Box<CompletionObserver>);

    pub(crate) fn completion(
        callback: impl FnOnce(ServerBorrow<'_>, Vec<u8>) + 'static,
    ) -> super::EditorContinuation {
        super::EditorContinuation::Probe(EditorProbe(Box::new(callback)))
    }

    pub(crate) fn run(server: ServerBorrow<'_>, bytes: Vec<u8>, probe: EditorProbe) {
        (probe.0)(server, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::{EditorContinuation, Rc, RefCell, SpawnEditorState, probe, spawn_cancel_editor};

    #[test]
    fn cancelling_an_editor_clears_its_shared_callback() {
        let editor = SpawnEditorState {
            pid: 42,
            callback: Rc::new(RefCell::new(Some(EditorContinuation::Discard))),
        };
        let cancellation_handle = SpawnEditorState::new(editor.pid, Rc::clone(&editor.callback));

        spawn_cancel_editor(Some(&cancellation_handle));

        assert!(
            editor
                .take_callback()
                .is_none()
        );
        assert_eq!(cancellation_handle.pid(), 42);
    }

    /// C spawn.c:675-696 delivers an empty successful file once, with unlink after reentrant completion.
    #[test]
    fn successful_empty_file_delivers_once_before_unlink() {
        use crate::kernel::geometry::Size;
        use crate::mux::window::test_support;
        use crate::process::EditorFile;
        use bstr::BString;
        use std::os::unix::ffi::OsStrExt;

        let core = crate::app::core::test_support::test_core();
        let pane = test_support::pane(&core, Size::default());
        let root = crate::app::test_support::new_run_root("editor-empty");
        let path = root.join("replacement");
        std::fs::write(&path, b"").unwrap();
        let file = Box::new(EditorFile::new(
            Some(BString::from(
                path.as_os_str()
                    .as_bytes(),
            )),
            42,
        ));
        core.mux_borrow()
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
        let replaced = core
            .ui_borrow()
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
        core.mux_borrow()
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

        assert!(crate::server::pane_editor::finish_editor(core.server_borrow(), pane).is_none());
        assert!(crate::server::pane_editor::finish_editor(core.server_borrow(), pane).is_none());

        assert_eq!(*received.borrow(), [Vec::<u8>::new()]);
        assert!(!path.exists());
    }

    /// C spawn.c:631-632,654-655 makes absent cancellation and completion owners no-ops.
    #[test]
    fn absent_editor_cancel_and_finish_are_noops() {
        use crate::kernel::geometry::Size;
        use crate::mux::window::test_support;

        let core = crate::app::core::test_support::test_core();
        let pane = test_support::pane(&core, Size::default());

        spawn_cancel_editor(None);
        assert!(crate::server::pane_editor::finish_editor(core.server_borrow(), pane).is_none());
        assert!(crate::server::pane_editor::finish_editor(core.server_borrow(), pane).is_none());

        let ui = core.ui_borrow();
        assert!(
            ui.with_pane_ui_mut(pane, |ui| ui.take_editor_completion())
                .flatten()
                .is_none()
        );
        assert!(
            !core
                .mux_borrow()
                .with_pane_process_mut(pane, |record| record
                    .process()
                    .editor_pending())
                .unwrap()
        );
    }
}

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
#[cfg(not(any(test, feature = "test-support")))]
pub mod probe {
    /// No production editor can carry an arbitrary completion callback.
    pub enum EditorProbe {}
}

/// Completion-stack witnesses retain the production continuation and storage representation. The observer is
/// type-erased: its inputs are the server's (`server::test_support::editor_probe`), so ui does not name the context
/// above it.
#[cfg(any(test, feature = "test-support"))]
pub mod probe {
    use std::any::Any;

    /// A one-shot editor completion observer.
    pub struct EditorProbe(Box<dyn Any>);

    impl EditorProbe {
        /// Owns an observer that only its builder's layer can run.
        pub fn new(observer: Box<dyn Any>) -> Self {
            Self(observer)
        }

        /// Transfers the one-shot observer to the completion step that knows its type.
        pub fn into_inner(self) -> Box<dyn Any> {
            self.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EditorContinuation, Rc, RefCell, SpawnEditorState, spawn_cancel_editor};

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
}

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use bstr::BString;

use crate::mode::buffer::buffer_mode_state::BufferModeState;
use crate::mode::customize::customize_item::CustomizeItem;
use crate::mode::mode_borrow::ModeBorrow;

/// One-shot editor completion data shared by the pane owner and its cancellation handle.
pub enum EditorContinuation {
    /// Applies editor output to the original paste-buffer instance and refreshes its live chooser.
    BufferEdit(BufferEditState),
    /// Applies editor output to an option, binding or environment row in customize mode.
    CustomizeEdit(CustomizeEditState),
    /// Discards editor output, as for viewing copy-mode text without a commit destination.
    Discard,
}

/// Original buffer identity and a non-owning link to the mode that opened its editor.
pub struct BufferEditState {
    /// Weak identity of the chooser to refresh, without keeping an exited mode alive.
    pub mode: Weak<RefCell<BufferModeState>>,
    /// Original buffer name used to find the replacement destination after editing.
    pub name: BString,
    /// Original buffer order token, rejecting a different buffer later created with the same name.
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
    /// Commit destination determining how the command layer interprets the edited bytes.
    pub edit_type: CustomizeEditKind,
    /// Retained row snapshot carrying its owner and a weak link to the originating mode.
    pub item: Rc<CustomizeItem>,
}

/// Destination selecting the command-side parsing and commit rules for an editor result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeEditKind {
    /// Parses the output as a value for the selected option or array entry.
    Option,
    /// Parses the output as the selected key binding's command list.
    KeyCommand,
    /// Replaces the descriptive note attached to the selected key binding.
    KeyNote,
    /// Replaces the selected environment variable while retaining its hidden flag.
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
            Self::Discard => {}
        }
    }
}

/// Pathless cancellation handle sharing the pane presentation's one-shot editor completion slot.
/// Mirrors the non-owning part of `struct spawn_editor_state`; dropping the handle alone neither
/// cancels delivery nor removes the file. File ownership belongs to the process companion.
pub struct SpawnEditorState {
    pid: u32,
    callback: Rc<RefCell<Option<EditorContinuation>>>,
}

impl SpawnEditorState {
    /// Shares the spawned editor's completion slot without transferring temporary-file ownership.
    /// The pane state remains responsible for completion and cleanup; dropping this
    /// pathless handle alone neither cancels delivery nor removes the file.
    pub fn new(pid: u32, callback: Rc<RefCell<Option<EditorContinuation>>>) -> Self {
        Self {
            pid,
            callback,
        }
    }

    /// The editor pane's process; handles are only given out once it has spawned.
    pub fn pid(&self) -> u32 {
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

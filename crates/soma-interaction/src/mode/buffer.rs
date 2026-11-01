use std::cell::RefCell;
use std::rc::{Rc, Weak};

use bstr::{BStr, BString, ByteSlice};
use soma_buffer::paste_buffer::PasteBuffer;
use soma_buffer::paste_store::BufferNotice;
use soma_command::command_borrow::CommandBorrow;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_format::pane_presentation_access::WINDOW_BUFFER_DEFAULT_FORMAT;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::ClientKey;
use soma_server::event_dispatch;
use soma_server::pane_mode::reset_pane;
use soma_ui::mode::buffer::buffer_mode_item::BufferModeItem;
use soma_ui::mode::buffer::buffer_mode_state::{
    BufferModeState, WINDOW_BUFFER_DEFAULT_COMMAND, WINDOW_BUFFER_DEFAULT_KEY_FORMAT, WINDOW_BUFFER_MENU_ITEMS,
};
use soma_ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use soma_ui::mode::list::mode_tree::ModeTree;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::pane::editor_completion::{BufferEditState, EditorContinuation, SpawnEditorState};

use super::list::input::{TreeInput, run_command};
use super::list::zoom::zoom_tree;
use crate::spawn::editor::spawn_editor;

/// Owned editor bytes paired with the same original buffer-instance identity.
struct BufferEditorInput {
    value: Vec<u8>,
    completion: BufferEditState,
}

impl BufferEditorInput {
    /// Detaches bytes and completion identity from one store snapshot, without retaining the buffer borrow.
    fn new(buffer: &PasteBuffer, mode: Weak<RefCell<BufferModeState>>) -> Self {
        Self {
            value: buffer
                .data()
                .to_vec(),
            completion: BufferEditState {
                mode,
                name: BString::from(buffer.name()),
                order: buffer.order(),
            },
        }
    }
}

/// Installs choose-buffer state, applies optional zoom, builds rows and draws the initial screen.
/// Port of `window_buffer_init()`; requires the command target and returns true after installation.
pub(crate) fn window_buffer_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    init: ModeInitArgs<'_>,
) -> bool {
    // Step 1: interpret the command arguments into the initial state.
    let target = init
        .target
        .expect("choose-buffer mode requires a command target");
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::for_mode::<BufferModeState>(context, arguments, &WINDOW_BUFFER_MENU_ITEMS);
    let mut state = BufferModeState::new(
        Weak::new(),
        *target,
        tree.clone(),
        None,
        BString::default(),
        BString::default(),
        BString::default(),
    );
    state.set_format(match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::new(
            arguments
                .get(b'F')
                .expect("-F has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_FORMAT),
    });
    state.set_key_format(match arguments {
        Some(arguments) if arguments.flag_count(b'K') != 0 => BString::new(
            arguments
                .get(b'K')
                .expect("-K has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_KEY_FORMAT),
    });
    state.set_command(match arguments {
        Some(arguments) if arguments.count() != 0 => BString::new(
            arguments
                .string(0)
                .expect("first argument exists")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_COMMAND),
    });
    // Step 2: install and link the weak self-reference before zoom and the first build reenter the state.
    let state = context.install_state(state, false);
    state
        .borrow_mut()
        .set_weak(Rc::downgrade(&state));
    zoom_tree(command, &tree, arguments);
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    true
}

/// Routes shared input and buffer actions, retaining the editor latch until all input policy has finished.
pub(crate) fn window_buffer_mode_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeKeyArgs<'_>,
) {
    // Step 1: snapshot callback inputs before tree handling can reenter the mode.
    let buffers = command
        .formats()
        .buffers();
    let mut key = arguments.key;
    let state = context.state::<BufferModeState>();
    let (tree, editor_active, template) = {
        let state = state.borrow();
        (
            state
                .tree()
                .clone(),
            state
                .editor()
                .is_some(),
            state
                .command()
                .clone(),
        )
    };
    let mut finished = false;
    if buffers.is_empty() {
        finished = true;
    } else if editor_active {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = true;
        }
    } else {
        // Step 2: shared tree handling rewrites shortcuts before buffer-specific actions run.
        finished =
            TreeInput::new(&tree).handle_key(command, arguments.client, &mut key, arguments.mouse, None, None);
        finished |= window_buffer_action(command, context, &tree, template.as_bstr(), arguments.client, key);
    }
    // Step 3: close after mutations empty the store; otherwise restore rows before the editor waiting overlay.
    if finished || buffers.is_empty() {
        reset_pane(command.server(), context.pane_key());
    } else {
        tree.draw(command.ui());
        let editor_pid = {
            let state = state.borrow();
            state
                .editor()
                .as_deref()
                .map(SpawnEditorState::pid)
        };
        tree.draw_waiting(command.ui(), editor_pid);
        tree.mark_redraw(command.ui());
    }
}

/// Applies family actions after shared navigation without borrowing state across tagged callbacks.
fn window_buffer_action(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    template: &BStr,
    client: Option<ClientKey>,
    key: Key,
) -> bool {
    match u64::from(key) {
        101 => {
            let item = tree
                .current_item()
                .buffer();
            window_buffer_start_edit(command, context, &item, client);
        }
        100 => {
            let item = tree
                .current_item()
                .buffer();
            window_buffer_do_delete(command, tree, &item);
            tree.rebuild(command.ui());
        }
        68 => {
            tree.each_tagged(|item| window_buffer_do_delete(command, tree, &item.buffer()), false);
            tree.rebuild(command.ui());
        }
        80 => {
            tree.each_tagged(|item| window_buffer_do_paste(command, &item.buffer(), template, client), false);
            return true;
        }
        112 | 13 => {
            let item = tree
                .current_item()
                .buffer();
            window_buffer_do_paste(command, &item, template, client);
            return true;
        }
        _ => {}
    }
    false
}

/// Moves selection before deletion, firing the prepared notice before committing the original buffer removal.
fn window_buffer_do_delete(command: CommandBorrow<'_>, tree: &ModeTree, item: &Rc<BufferModeItem>) {
    if Rc::ptr_eq(
        item,
        &tree
            .current_item()
            .buffer(),
    ) && !tree.down(false)
    {
        tree.up(false);
    }
    let buffers = command
        .formats()
        .buffers();
    if let Some(buffer) = buffers.get(item.name())
        && let Some((deletion, notice)) = buffers.prepare_free(buffer.name(), buffer.order())
    {
        fire_buffer_notice(command, notice);
        buffers.commit_free(deletion);
    }
}

/// Queues the selected name only while that buffer name still exists.
fn window_buffer_do_paste(
    command: CommandBorrow<'_>,
    item: &BufferModeItem,
    template: &[u8],
    client: Option<ClientKey>,
) {
    let buffers = command
        .formats()
        .buffers();
    if buffers
        .get(item.name())
        .is_some()
    {
        run_command(command, client, None, template, item.name());
    }
}

/// Starts at most one client-backed editor, retaining bytes and completion identity before editor admission.
fn window_buffer_start_edit(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    item: &BufferModeItem,
    client: Option<ClientKey>,
) {
    let state = context.state::<BufferModeState>();
    // Step 1: preserve the existing editor and live buffer admission order.
    if state
        .borrow()
        .editor()
        .is_some()
    {
        return;
    }
    let Some(buffer) = command
        .formats()
        .buffers()
        .get(item.name())
    else {
        return;
    };
    let mode = state
        .borrow()
        .weak()
        .clone();
    let BufferEditorInput {
        value,
        completion,
    } = BufferEditorInput::new(&buffer, mode);
    // Step 2: transfer the owned completion only after a client is available, then publish cancellation ownership.
    let Some(client) = client else { return };
    let editor = spawn_editor(command, client, &value, EditorContinuation::BufferEdit(completion));
    state
        .borrow_mut()
        .set_editor(editor);
}

/// Applies editor output after latch cleanup, only to the original buffer instance; dead modes are never redrawn.
pub(crate) fn window_buffer_edit_close_cb(
    command: CommandBorrow<'_>,
    mut replacement: Vec<u8>,
    edit: BufferEditState,
) {
    // Step 1: retain the original mode identity before buffer mutations can reenter it.
    let mode = command
        .ui()
        .with_mode(|input| edit.live_mode(input));
    if replacement.is_empty() {
        return;
    }
    let buffers = command
        .formats()
        .buffers();
    let Some(buffer) = buffers.get(&edit.name) else {
        return;
    };
    if buffer.order() != edit.order {
        return;
    }
    let old_data = buffer.data();
    if !old_data.is_empty() && old_data[old_data.len() - 1] != b'\n' && replacement.last() == Some(&b'\n') {
        replacement.pop();
    }
    // Step 2: trimming to empty preserves the original buffer; replacement notices fire after store commit.
    if !replacement.is_empty() {
        let mutation = buffers.prepare_replace(&edit.name, edit.order, replacement);
        for notice in buffers
            .commit(mutation)
            .expect("data replacement cannot fail")
        {
            fire_buffer_notice(command, notice);
        }
    }
    // Step 3: only the original still-live mode may rebuild and draw, followed by its waiting overlay.
    if let Some(state) = mode {
        let (tree, editor_pid) = {
            let state = state.borrow();
            (
                state
                    .tree()
                    .clone(),
                state
                    .editor()
                    .as_deref()
                    .map(SpawnEditorState::pid),
            )
        };
        tree.rebuild(command.ui());
        tree.draw(command.ui());
        tree.draw_waiting(command.ui(), editor_pid);
        tree.mark_redraw(command.ui());
    }
}

/// Publishes a buffer mutation fact outside the buffer-store borrow at its original call site.
fn fire_buffer_notice(command: CommandBorrow<'_>, notice: BufferNotice) {
    let (name, changed) = match notice {
        BufferNotice::Changed(name) => (name, true),
        BufferNotice::Deleted(name) => (name, false),
    };
    let mut payload = NotificationData::new();
    payload.set(b"paste_buffer", &name);
    let notification = if changed {
        Notification::PasteBufferChanged(payload)
    } else {
        Notification::PasteBufferDeleted(payload)
    };
    event_dispatch::fire(command.server(), notification);
}

#[cfg(test)]
mod tests {
    use soma_kernel::model_key::PaneKey;
    use soma_mux::target_navigator::SessionChoice;
    use soma_process::pane::editor_file;
    use soma_server::pane_editor;
    use soma_ui::mode::buffer::buffer_mode_state::WINDOW_BUFFER_MODE;
    use soma_ui::mode::id::ModeId;
    use soma_ui::mode::modes::Modes;

    use super::*;
    use crate::mode::entry::ModeEntry;
    use crate::spawn;
    use crate::test_fixtures::{CommandFixture, test_core};

    /// Exercises the real continuation's latch cleanup and command dispatch without spawning a child.
    fn complete_edit(core: &CommandFixture, replacement: Vec<u8>, edit: BufferEditState) {
        let continuation = EditorContinuation::BufferEdit(edit);
        core.ui_borrow()
            .with_mode(|input| continuation.close(input));
        spawn::editor::deliver_editor(
            core.command_borrow(),
            pane_editor::EditorDelivery {
                continuation,
                bytes: replacement,
                file: Box::new(editor_file::EditorFile::new(None, Some(42))),
            },
        );
    }

    fn set_buffer(core: &CommandFixture, data: Vec<u8>, name: &[u8]) {
        let buffers = core
            .format_borrow()
            .buffers();
        let mutation = buffers
            .prepare_set(
                0,
                core.mux_borrow()
                    .widths(),
                data,
                Some(name),
            )
            .unwrap();
        for (name, order) in mutation.deletions() {
            let (deletion, _) = buffers
                .prepare_free(name, *order)
                .unwrap();
            buffers.commit_free(deletion);
        }
        let _ = buffers
            .commit(mutation)
            .unwrap();
    }

    fn open_buffer(core: &CommandFixture, pane: PaneKey) -> ModeId {
        let target = core
            .mux_borrow()
            .with_registry_mut(|registry| {
                let window = registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
                registry
                    .targets()
                    .pane_target(pane, SessionChoice::MostRecent)
                    .unwrap()
            });
        assert!(ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_BUFFER_MODE,
            None,
            Some(&target),
            None
        ));
        core.ui_borrow()
            .with_pane_ui(pane, |ui| {
                ui.current_mode_id()
                    .unwrap()
            })
            .unwrap()
    }

    #[test]
    fn editor_input_pairs_binary_bytes_with_the_original_buffer_instance() {
        let core = test_core();
        let buffers = core
            .format_borrow()
            .buffers();
        set_buffer(&core, b"old\0\xff".to_vec(), b"edit");
        let buffer = buffers
            .get(b"edit")
            .unwrap();
        let order = buffer.order();
        let input = BufferEditorInput::new(&buffer, Weak::new());
        drop(buffer);
        let (deletion, _) = buffers
            .prepare_free(b"edit", order)
            .unwrap();
        buffers.commit_free(deletion);
        set_buffer(&core, b"replacement".to_vec(), b"edit");
        assert_eq!(input.value, b"old\0\xff");
        assert_eq!(
            input
                .completion
                .name,
            b"edit".as_slice()
        );
        assert_eq!(
            input
                .completion
                .order,
            order
        );
        assert!(
            input
                .completion
                .mode
                .upgrade()
                .is_none()
        );
        complete_edit(&core, b"late\n".to_vec(), input.completion);
        assert_eq!(
            buffers
                .get(b"edit")
                .unwrap()
                .data(),
            b"replacement"
        );
    }

    #[test]
    fn preserves_binary_bytes_and_original_newline_policy() {
        let core = test_core();
        let buffers = core
            .format_borrow()
            .buffers();
        for (old, expected) in [(b"old".as_slice(), b"new\0\xff".as_slice()), (b"old\n", b"new\0\xff\n")] {
            set_buffer(&core, old.to_vec(), b"edit");
            let order = buffers
                .get(b"edit")
                .unwrap()
                .order();
            let edit = BufferEditState {
                mode: Weak::new(),
                name: BString::from("edit"),
                order,
            };
            complete_edit(&core, b"new\0\xff\n".to_vec(), edit);
            assert_eq!(
                buffers
                    .get(b"edit")
                    .unwrap()
                    .data(),
                expected,
                "old {old:?}"
            );
        }
    }

    #[test]
    fn stale_order_cannot_overwrite_a_recreated_buffer() {
        let core = test_core();
        let buffers = core
            .format_borrow()
            .buffers();
        set_buffer(&core, b"old".to_vec(), b"edit");
        let order = buffers
            .get(b"edit")
            .unwrap()
            .order();
        let (deletion, _) = buffers
            .prepare_free(b"edit", order)
            .unwrap();
        buffers.commit_free(deletion);
        set_buffer(&core, b"replacement".to_vec(), b"edit");
        let edit = BufferEditState {
            mode: Weak::new(),
            name: BString::from("edit"),
            order,
        };
        complete_edit(&core, b"late".to_vec(), edit);
        assert_eq!(
            buffers
                .get(b"edit")
                .unwrap()
                .data(),
            b"replacement",
            "late editor output"
        );
    }

    #[test]
    fn empty_completion_does_not_replace_the_buffer() {
        let core = test_core();
        let buffers = core
            .format_borrow()
            .buffers();
        set_buffer(&core, b"old".to_vec(), b"edit");
        let order = buffers
            .get(b"edit")
            .unwrap()
            .order();
        let edit = BufferEditState {
            mode: Weak::new(),
            name: BString::from("edit"),
            order,
        };
        complete_edit(&core, Vec::new(), edit);
        assert_eq!(
            buffers
                .get(b"edit")
                .unwrap()
                .data(),
            b"old",
            "cancelled editor"
        );
    }

    #[test]
    fn newline_only_completion_does_not_erase_a_buffer_without_a_final_newline() {
        let core = test_core();
        let buffers = core
            .format_borrow()
            .buffers();
        set_buffer(&core, b"old".to_vec(), b"edit");
        let order = buffers
            .get(b"edit")
            .unwrap()
            .order();
        let edit = BufferEditState {
            mode: Weak::new(),
            name: BString::from("edit"),
            order,
        };
        complete_edit(&core, b"\n".to_vec(), edit);
        let buffer = buffers
            .get(b"edit")
            .unwrap();
        assert_eq!(buffer.data(), b"old");
        assert_eq!(buffer.order(), order);
    }

    #[test]
    fn in_flight_completion_after_reset_does_not_draw_the_replacement_mode() {
        use soma_emulator::pane_screens;

        use crate::test_fixtures::root::PaneFixture;
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let ui = core.ui_borrow();
        let buffers = core
            .format_borrow()
            .buffers();
        let screens = core
            .mux_borrow()
            .screens();
        let pane = fixture.pane();
        set_buffer(core, b"old".to_vec(), b"edit");
        let order = buffers
            .get(b"edit")
            .unwrap()
            .order();
        let original = open_buffer(core, pane);
        let replacement = Modes::new(ui)
            .with_mode(original, |context| {
                let state = context.state::<BufferModeState>();
                let tree = state
                    .borrow()
                    .tree()
                    .clone();
                let edit = BufferEditState {
                    mode: Rc::downgrade(&state),
                    name: BString::from("edit"),
                    order,
                };
                reset_pane(core.server_borrow(), pane);
                assert!(!ui.with_mode(|input| tree.is_live(input)));
                assert!(
                    Modes::new(ui)
                        .with_mode(original, |_| ())
                        .is_some()
                );
                let replacement = open_buffer(core, pane);
                assert_ne!(original, replacement);
                let new_state = Modes::new(ui)
                    .with_mode(replacement, |mode| mode.state::<BufferModeState>())
                    .unwrap();
                screens.remove_flags(pane, pane_screens::ScreenFlags::REDRAW);
                let new_state = new_state.borrow_mut();
                complete_edit(core, b"late\n".to_vec(), edit);
                tree.draw(core.ui_borrow());
                tree.mark_redraw(core.ui_borrow());
                assert!(ui.with_mode(|input| {
                    new_state
                        .tree()
                        .is_live(input)
                }));
                let buffer = buffers
                    .get(b"edit")
                    .unwrap();
                assert_eq!(buffer.data(), b"late");
                assert_eq!(buffer.order(), order);
                assert!(!screens.pane_redraw_pending(pane));
                replacement
            })
            .unwrap();
        assert!(
            Modes::new(ui)
                .with_mode(original, |_| ())
                .is_none()
        );
        assert_eq!(ui.with_pane_ui(pane, |ui| ui.current_mode_id()), Some(Some(replacement)));
    }
}

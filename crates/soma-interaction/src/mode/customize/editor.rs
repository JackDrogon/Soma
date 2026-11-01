use std::rc::Rc;

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_kernel::model_key::ClientKey;
use soma_language::cmd_list::CmdListPrint;
use soma_text::c_string;
use soma_ui::mode::customize::customize_item::{CustomizeItem, CustomizeItemKind};
use soma_ui::mode::customize::customize_mode_state::CustomizeModeState;
use soma_ui::mode::customize::customize_options::window_customize_option_value;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::pane::editor_completion::{CustomizeEditKind, CustomizeEditState, EditorContinuation};

use super::environment::window_customize_set_environment_value;
use super::keys::{window_customize_set_command_value, window_customize_set_note_value};
use super::options::{window_customize_option_editable, window_customize_set_option_value};
use crate::spawn::editor::spawn_editor;

/// Owned editor input paired with the exact row and edit kind that will receive its output.
/// The row's existing weak link is the sole mode identity; preparing input does not retain the mode.
struct CustomizeEditorInput {
    value: BString,
    completion: CustomizeEditState,
}

/// Business half of `window_customize_edit_close_cb()`, after the UI has cleared the editor latch.
/// An expired weak mode or empty output is ignored; one trailing newline and any NUL suffix are removed.
/// Failed parsing or owner/binding validation stops the commit; successful completion rebuilds and redraws.
pub(crate) fn window_customize_edit_close_cb(
    command: CommandBorrow<'_>,
    mut value: Vec<u8>,
    edit: CustomizeEditState,
) {
    let item = edit.item;
    let Some(state) = item
        .mode()
        .upgrade()
    else {
        return;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if value.is_empty() {
        return;
    }
    if value.last() == Some(&b'\n') {
        value.pop();
    }
    let value = c_string::c_string_bytes(&value);
    match edit.edit_type {
        CustomizeEditKind::Option => {
            if window_customize_option_editable(command, &snapshot, &item) != 0
                && !window_customize_set_option_value(command, &item, value)
            {
                return;
            }
        }
        CustomizeEditKind::KeyCommand => {
            if !window_customize_set_command_value(command, &item, value) {
                return;
            }
        }
        CustomizeEditKind::KeyNote => {
            let clients = command.clients();
            if !window_customize_set_note_value(clients.bindings(), clients.characters(), &item, value) {
                return;
            }
        }
        CustomizeEditKind::Environment => {
            if command
                .ui()
                .with_mode(|input| snapshot.check_item(input, &item, None))
                == 0
            {
                return;
            }
            let name = item
                .name()
                .as_slice();
            let hidden = item.environ_hidden();
            item.owner()
                .with_environment_mut(
                    command
                        .mux()
                        .globals(),
                    command
                        .mux()
                        .mux(),
                    |environment| {
                        window_customize_set_environment_value(environment, name, hidden, value);
                    },
                );
        }
    }
    snapshot
        .tree()
        .rebuild(command.ui());
    snapshot
        .tree()
        .draw(command.ui());
    snapshot
        .tree()
        .mark_redraw(command.ui());
}

/// Port of `window_customize_start_edit()`: snapshots the selected editable value and starts a client editor.
/// Does nothing without a client, with an active editor, or for a missing, invalid or non-editable row.
/// The continuation owns its row snapshot; the installed mode retains the optional cancellation handle.
pub(super) fn window_customize_start_edit(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    client: Option<ClientKey>,
    item: Option<&CustomizeItem>,
) {
    let Some(item) = item else { return };
    // Step 1: editor admission precedes any value lookup or callback-owner allocation.
    let state = context.state::<CustomizeModeState>();
    let data = state
        .borrow()
        .callback_snapshot();
    if state
        .borrow()
        .editor()
        .is_some()
    {
        return;
    }
    // Step 2: prepare bytes and their completion identity from the same validated row.
    let Some(CustomizeEditorInput {
        value,
        completion,
    }) = customize_editor_input(command, context, &data, item)
    else {
        return;
    };
    // Step 3: transfer completion ownership, then publish the cancellation handle.
    let Some(client) = client else { return };
    let editor = spawn_editor(command, client, &value, EditorContinuation::CustomizeEdit(completion));
    state
        .borrow_mut()
        .set_editor(editor);
}

/// Resolves the option, binding or environment value together with its retained completion row.
/// Missing/invalid/non-editable rows return `None`; an empty value becomes the editor's initial newline.
fn customize_editor_input(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) -> Option<CustomizeEditorInput> {
    let mux = command.mux();
    let mut value: BString;
    let edit_type;
    if item.r#type() == CustomizeItemKind::Option {
        if window_customize_option_editable(command, data, item) == 0 {
            return None;
        }
        let array_key = item.array_key();
        let formats = command.formats();
        let option_value = window_customize_option_value(
            mux.globals(),
            mux.mux(),
            formats.characters(),
            item.owner(),
            item.name(),
            array_key,
        )?;
        value = option_value;
        edit_type = CustomizeEditKind::Option;
    } else if item.r#type() == CustomizeItemKind::Key {
        let name = data
            .tree()
            .current_name();
        let clients = command.clients();
        let binding = item.binding(clients.bindings())?;
        if name == b"Command" {
            let commands = binding
                .command_list()
                .print(CmdListPrint::empty());
            value = BString::from(commands);
            edit_type = CustomizeEditKind::KeyCommand;
        } else if name == b"Note" {
            value = match binding.note() {
                Some(note) => BString::from(note),
                None => BString::default(),
            };
            edit_type = CustomizeEditKind::KeyNote;
        } else {
            return None;
        }
    } else if item.r#type() == CustomizeItemKind::Environment {
        if data.check_item(context.input(), item, None) == 0 {
            return None;
        }
        let name = item
            .name()
            .as_slice();
        let environment_value = item
            .owner()
            .with_environment(mux.globals(), mux.mux(), |environment| {
                environment
                    .find(name)
                    .and_then(|entry| entry.value())
            });
        let environment_value = environment_value?;
        value = environment_value;
        edit_type = CustomizeEditKind::Environment;
    } else {
        return None;
    }
    if value.is_empty() {
        value = BString::from(b"\n".as_slice());
    }
    Some(CustomizeEditorInput {
        value,
        completion: CustomizeEditState {
            edit_type,
            item: Rc::new(item.clone()),
        },
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use soma_config::options::option_owner::OptionOwner;
    use soma_kernel::model_key::PaneKey;
    use soma_language::args::Args;
    use soma_mux::target_navigator::SessionChoice;
    use soma_process::pane::editor_file;
    use soma_server::pane_editor;
    use soma_ui::mode::customize::customize_item::CustomizeScope;
    use soma_ui::mode::customize::customize_owner::{CustomizeOwner, CustomizeOwnerName};
    use soma_ui::mode::customize::lifecycle::WINDOW_CUSTOMIZE_MODE;
    use soma_ui::mode::modes::Modes;

    use super::*;
    use crate::spawn;
    use crate::test_fixtures::CommandFixture;
    use crate::test_fixtures::root::PaneFixture;

    /// Exercises the real continuation's latch cleanup and command dispatch without spawning a child.
    fn complete_edit(core: &CommandFixture, value: Vec<u8>, edit: CustomizeEditState) {
        let continuation = EditorContinuation::CustomizeEdit(edit);
        core.ui_borrow()
            .with_mode(|input| continuation.close(input));
        spawn::editor::deliver_editor(
            core.command_borrow(),
            pane_editor::EditorDelivery {
                continuation,
                bytes: value,
                file: Box::new(editor_file::EditorFile::new(None, Some(42))),
            },
        );
    }

    /// Opens the real customize tree with a complete target, without starting an editor process.
    fn open_customize(core: &CommandFixture, pane: PaneKey) -> Rc<RefCell<CustomizeModeState>> {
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
        let mut args = Args::default();
        assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_CUSTOMIZE_MODE,
            None,
            Some(&target),
            Some(&mut args)
        ));
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| context.state::<CustomizeModeState>())
            .unwrap()
    }

    /// Retains the same weak mode and server-option identity as a row copied for the editor.
    fn server_edit(state: &Rc<RefCell<CustomizeModeState>>, name: &[u8]) -> CustomizeEditState {
        let mut item = Box::new(CustomizeItem::new(Rc::downgrade(state)));
        item.set_scope(CustomizeScope::Server);
        item.set_owner(CustomizeOwner::new(CustomizeOwnerName::Server));
        item.set_name(BString::from(name));
        CustomizeEditState {
            edit_type: CustomizeEditKind::Option,
            item: Rc::from(item),
        }
    }

    /// Prepared input owns the selected value and row without adding a strong mode reference.
    #[test]
    fn editor_input_pairs_owned_bytes_with_the_original_row_and_weak_mode() {
        for value in [b"".as_slice(), b"value-\xff"] {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let global_options = core
                .mux_borrow()
                .globals()
                .global_options();
            global_options
                .borrow_mut()
                .set_string(b"@editor-input", value, false);
            let state = open_customize(core, pane);
            let mut row = server_edit(&state, b"@editor-input");
            let owners = Rc::strong_count(&state);
            let input = Modes::new(core.ui_borrow())
                .with_current(pane, |context| {
                    let snapshot = state
                        .borrow()
                        .callback_snapshot();
                    customize_editor_input(core.command_borrow(), context, &snapshot, &row.item).unwrap()
                })
                .unwrap();
            Rc::get_mut(&mut row.item)
                .unwrap()
                .set_name(BString::from("@different-row"));
            global_options
                .borrow_mut()
                .set_string(b"@editor-input", b"changed", false);

            assert_eq!(
                input
                    .value
                    .as_slice(),
                if value.is_empty() { b"\n" } else { value }
            );
            assert_eq!(
                input
                    .completion
                    .edit_type,
                CustomizeEditKind::Option
            );
            assert_eq!(
                input
                    .completion
                    .item
                    .name(),
                b"@editor-input".as_slice()
            );
            assert!(
                input
                    .completion
                    .item
                    .mode()
                    .ptr_eq(&Rc::downgrade(&state))
            );
            assert_eq!(Rc::strong_count(&state), owners);

            complete_edit(core, b"edited\n".to_vec(), input.completion);

            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@editor-input"),
                b"edited"
            );
        }
    }

    /// C window-customize.c:1999-2040 distinguishes no bytes from a newline-only edit and trims NUL text.
    #[test]
    fn editor_text_commit_distinguishes_empty_output_from_an_empty_value() {
        use soma_emulator::pane_screens;
        for (output, expected, redraw) in [
            (b"edited-\xff\0ignored\n".as_slice(), b"edited-\xff".as_slice(), true),
            (b"\n", b"", true),
            (b"", b"old", false),
        ] {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mux = core.mux_borrow();
            let global_options = mux
                .globals()
                .global_options();
            global_options
                .borrow_mut()
                .set_string(b"@editor-witness", b"old", false);
            let state = open_customize(core, pane);
            let edit = server_edit(&state, b"@editor-witness");
            mux.screens()
                .remove_flags(pane, pane_screens::ScreenFlags::REDRAW);

            complete_edit(core, output.to_vec(), edit);

            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@editor-witness"),
                expected
            );
            assert_eq!(
                mux.screens()
                    .pane_redraw_pending(pane),
                redraw
            );
            assert!(
                state
                    .borrow()
                    .editor()
                    .is_none()
            );
        }
    }

    /// C window-customize.c:2013-2017 rejects invalid option text without rebuilding or drawing the tree.
    #[test]
    fn invalid_editor_option_preserves_the_value_and_does_not_redraw() {
        use soma_emulator::pane_screens;
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let pane = fixture.pane();
        let state = open_customize(core, pane);
        let edit = server_edit(&state, b"escape-time");
        let original = core
            .options(OptionOwner::Global)
            .number(b"escape-time");
        core.mux_borrow()
            .screens()
            .remove_flags(pane, pane_screens::ScreenFlags::REDRAW);

        complete_edit(core, b"invalid\n".to_vec(), edit);

        assert_eq!(
            core.options(OptionOwner::Global)
                .number(b"escape-time"),
            original
        );
        assert!(
            !core
                .mux_borrow()
                .screens()
                .pane_redraw_pending(pane)
        );
    }

    /// C window-customize.c:1987-2002 ignores completion after the original customize mode has died.
    #[test]
    fn expired_editor_row_does_not_commit_or_redraw_a_replacement_mode() {
        use soma_emulator::pane_screens;
        use soma_server::pane_mode;
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let pane = fixture.pane();
        let mux = core.mux_borrow();
        let global_options = mux
            .globals()
            .global_options();
        global_options
            .borrow_mut()
            .set_string(b"@editor-witness", b"old", false);
        let state = open_customize(core, pane);
        let edit = server_edit(&state, b"@editor-witness");
        drop(state);
        pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(
            edit.item
                .mode()
                .upgrade()
                .is_none()
        );
        let replacement = open_customize(core, pane);
        mux.screens()
            .remove_flags(pane, pane_screens::ScreenFlags::REDRAW);
        let replacement = replacement.borrow_mut();

        complete_edit(core, b"late\n".to_vec(), edit);

        assert_eq!(
            core.options(OptionOwner::Global)
                .string(b"@editor-witness"),
            b"old"
        );
        assert!(
            !mux.screens()
                .pane_redraw_pending(pane)
        );
        assert!(
            replacement
                .editor()
                .is_none()
        );
    }

    /// C window-customize.c:2061-2096 validates rows before spawn; Rust also requires its optional client.
    #[test]
    fn editor_admission_without_a_row_or_client_is_a_noop() {
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let pane = fixture.pane();
        let state = open_customize(core, pane);
        let edit = server_edit(&state, b"escape-time");
        let original = core
            .options(OptionOwner::Global)
            .number(b"escape-time");

        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                window_customize_start_edit(core.command_borrow(), context, None, None);
                window_customize_start_edit(core.command_borrow(), context, None, Some(&edit.item));
            })
            .unwrap();

        assert!(
            state
                .borrow()
                .editor()
                .is_none()
        );
        assert_eq!(
            core.options(OptionOwner::Global)
                .number(b"escape-time"),
            original
        );
    }
}

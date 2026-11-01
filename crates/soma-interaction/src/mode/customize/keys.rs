use std::rc::Rc;

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_command::parser::entry::parse;
use soma_config::key_bindings::key_binding::KeyBinding;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_kernel::error::{Error, KernelError, Message, UiError};
use soma_kernel::key::key::Key;
use soma_kernel::model_key::ClientKey;
use soma_language::cmd_list::CmdList;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_ui::mode::customize::customize_item::CustomizeItem;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::prompt::prompt::PromptResult;
use soma_ui::status::status_line::status_message_plain;

use super::input::window_customize_item_state;

/// Replaces binding commands while preserving the snapshot's note and repeat flag.
fn window_customize_set_commands(
    bindings: &KeyBindings,
    characters: &LoggedCharacterTable,
    binding: &KeyBinding,
    commands: Rc<CmdList>,
) {
    let note = binding
        .note()
        .map(AsRef::as_ref);
    bindings.add(characters, binding.table_name(), binding.key(), note, binding.repeat(), Some(commands));
}

/// Replaces or removes a binding note while preserving its repeat flag and shared command list.
fn window_customize_set_note(
    bindings: &KeyBindings,
    characters: &LoggedCharacterTable,
    binding: &KeyBinding,
    note: Option<&[u8]>,
) {
    let commands = binding
        .command_list()
        .clone();
    bindings.add(characters, binding.table_name(), binding.key(), note, binding.repeat(), Some(commands));
}

/// Replaces the repeat flag without changing the snapshot's note or shared commands.
pub(super) fn window_customize_set_repeat(
    bindings: &KeyBindings,
    characters: &LoggedCharacterTable,
    binding: &KeyBinding,
    repeat: bool,
) {
    let note = binding
        .note()
        .map(AsRef::as_ref);
    let commands = binding
        .command_list()
        .clone();
    bindings.add(characters, binding.table_name(), binding.key(), note, repeat, Some(commands));
}

/// Port of `window_customize_set_command_value()`: parses editor bytes before replacing live binding commands.
/// Returns `false` for a missing binding or parse error, without displaying an error or rebuilding the tree.
pub(super) fn window_customize_set_command_value(
    command: CommandBorrow<'_>,
    item: &CustomizeItem,
    value: &[u8],
) -> bool {
    let clients = command.clients();
    let Some(binding) = item.binding(clients.bindings()) else {
        return false;
    };
    match parse(command, value, None) {
        Err(_) => return false,
        Ok(list) => window_customize_set_commands(clients.bindings(), clients.characters(), &binding, list),
    }
    true
}

/// Port of `window_customize_set_note_value()`: updates the live binding, removing its note for empty bytes.
/// Returns `false` only when the binding is missing; tree refresh remains the caller's responsibility.
pub(super) fn window_customize_set_note_value(
    bindings: &KeyBindings,
    characters: &LoggedCharacterTable,
    item: &CustomizeItem,
    value: &[u8],
) -> bool {
    let Some(binding) = item.binding(bindings) else {
        return false;
    };
    let note = if value.is_empty() { None } else { Some(value) };
    window_customize_set_note(bindings, characters, &binding, note);
    true
}

/// Port of `window_customize_set_command_callback()`: commits nonempty prompt text as binding commands.
/// Invalidated state or a missing binding closes unchanged; parse failures show a status message.
/// Successful parsing replaces commands, rebuilds and redraws, then closes the prompt.
pub(super) fn window_customize_set_command_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    client: Option<ClientKey>,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let dependencies = context.input();
    let Some(state) = window_customize_item_state(dependencies, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(binding) = item.binding(dependencies.bindings()) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    match parse(command, input, None) {
        Err(error) => {
            let error = error.capitalized_message();
            status_message_plain(command.ui(), client, |message| message.bytes(&error));
            PromptResult::PROMPT_CLOSE
        }
        Ok(list) => {
            window_customize_set_commands(dependencies.bindings(), dependencies.characters(), &binding, list);
            snapshot
                .tree()
                .rebuild(command.ui());
            snapshot
                .tree()
                .draw(command.ui());
            snapshot
                .tree()
                .mark_redraw(command.ui());
            PromptResult::PROMPT_CLOSE
        }
    }
}

/// Port of `window_customize_set_note_callback()`: commits a nonempty note and refreshes the tree.
/// Empty input, expired mode state or a missing binding closes without changing the note.
pub(super) fn window_customize_set_note_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let dependencies = context.input();
    let Some(state) = window_customize_item_state(dependencies, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(binding) = item.binding(dependencies.bindings()) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let tree = state
        .borrow()
        .tree()
        .clone();
    window_customize_set_note(dependencies.bindings(), dependencies.characters(), &binding, Some(input));
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    tree.mark_redraw(command.ui());
    PromptResult::PROMPT_CLOSE
}

/// Port of `window_customize_add_key_callback()`: parses a key name followed by whitespace and commands.
/// Invalid keys, incomplete input or parse errors show a status message; empty input or dead mode closes unchanged.
/// Valid input adds a non-repeating binding without a note, then rebuilds and redraws before closing.
pub(super) fn window_customize_add_key_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    client: Option<ClientKey>,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let dependencies = context.input();
    // Step 1: validate the mode before parsing user-controlled key and command bytes.
    let Some(state) = window_customize_item_state(dependencies, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let snapshot = state
        .borrow()
        .callback_snapshot();
    // Step 2: reject incomplete/unknown keys before command parsing can produce any effects.
    let Some((key, commands)) = parse_binding_input(command, client, input) else {
        return PromptResult::PROMPT_CLOSE;
    };
    // Step 3: install only a parsed command list, then refresh after the binding mutation.
    match parse(command, commands, None) {
        Err(error) => {
            let error = error.capitalized_message();
            status_message_plain(command.ui(), client, |message| message.bytes(&error));
            PromptResult::PROMPT_CLOSE
        }
        Ok(list) => {
            dependencies
                .bindings()
                .add(dependencies.characters(), item.table(), key, None, false, Some(list));
            snapshot
                .tree()
                .rebuild(command.ui());
            snapshot
                .tree()
                .draw(command.ui());
            snapshot
                .tree()
                .mark_redraw(command.ui());
            PromptResult::PROMPT_CLOSE
        }
    }
}

/// Parses the key/command boundary in `window_customize_add_key_callback()` and reports its original errors.
/// Returned command bytes borrow the submitted input; no binding is changed until command parsing succeeds.
fn parse_binding_input<'a>(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    input: &'a [u8],
) -> Option<(Key, &'a [u8])> {
    let keylen = match input
        .iter()
        .position(|byte| matches!(byte, b' ' | b'\t'))
    {
        Some(keylen) => keylen,
        None => input.len(),
    };
    if keylen == 0 || keylen == input.len() {
        let error = Error::from(UiError::ModeKeyBindingIncomplete);
        status_message_plain(command.ui(), client, |message| message.bytes(&error.message()));
        return None;
    }
    let mut commands = &input[keylen..];
    while matches!(commands.first(), Some(b' ' | b'\t')) {
        commands = &commands[1..];
    }
    if commands.is_empty() {
        let error = Error::from(UiError::ModeKeyBindingIncomplete);
        status_message_plain(command.ui(), client, |message| message.bytes(&error.message()));
        return None;
    }
    let key_name = &input[..keylen];
    let formats = command.formats();
    let key = match Key::from_name(formats.widths(), formats.characters(), key_name) {
        Some(key) => key,
        None => Key::UNKNOWN,
    };
    if key == Key::NONE || key == Key::UNKNOWN {
        let error = Error::from(KernelError::KeyUnknown {
            name: BString::from(key_name),
        });
        let message = error.capitalized_message();
        status_message_plain(command.ui(), client, |out| out.bytes(&message));
        return None;
    }
    Some((key, commands))
}

#[cfg(test)]
mod tests {
    use std::rc::Weak;

    use bstr::ByteSlice;

    use super::*;

    mod editing {
        use super::*;

        /// Given a row without a live binding, when edited, then neither command nor note edits create a binding.
        #[test]
        fn missing_bindings_reject_edits() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let clients = core.client_borrow();
            let item = CustomizeItem::new(Weak::new());
            // When / Then
            assert!(
                item.binding(clients.bindings())
                    .is_none()
            );
            assert!(!window_customize_set_command_value(core.command_borrow(), &item, b"display-message test"));
            assert!(!window_customize_set_note_value(
                clients.bindings(),
                core.format_borrow()
                    .characters(),
                &item,
                b"note-\xff"
            ));
            assert!(
                item.binding(clients.bindings())
                    .is_none()
            );
        }

        #[test]
        fn binding_edits_preserve_snapshot_metadata_and_shared_commands() {
            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            let original = parse(core.command_borrow(), b"display-message original", None).unwrap();
            let replacement = parse(core.command_borrow(), b"display-message replacement", None).unwrap();
            let bindings = KeyBindings::new();
            let characters = LoggedCharacterTable::default();
            let mut item = CustomizeItem::new(Weak::new());
            item.set_table(BString::from(b"edits".as_slice()));
            let key = Key::from_char('x');
            item.set_key(key);
            bindings.add(&characters, item.table(), key, Some(b"note-\xff"), true, Some(original.clone()));
            let snapshot = item
                .binding(&bindings)
                .unwrap();

            window_customize_set_commands(&bindings, &characters, &snapshot, replacement.clone());
            let current = item
                .binding(&bindings)
                .unwrap();
            assert_eq!(current.table_name(), snapshot.table_name());
            assert_eq!(current.key(), snapshot.key());
            assert_eq!(current.note(), snapshot.note());
            assert!(current.repeat());
            assert!(Rc::ptr_eq(current.command_list(), &replacement));
            assert!(Rc::ptr_eq(snapshot.command_list(), &original));

            window_customize_set_note(&bindings, &characters, &current, Some(b"new-\xfe\0ignored"));
            let current = item
                .binding(&bindings)
                .unwrap();
            assert_eq!(current.note(), Some(b"new-\xfe".as_bstr()));
            assert!(current.repeat());
            assert!(Rc::ptr_eq(current.command_list(), &replacement));

            window_customize_set_repeat(&bindings, &characters, &current, false);
            let current = item
                .binding(&bindings)
                .unwrap();
            assert!(!current.repeat());
            assert_eq!(current.note(), Some(b"new-\xfe".as_bstr()));
            assert!(Rc::ptr_eq(current.command_list(), &replacement));
            window_customize_set_repeat(&bindings, &characters, &current, true);
            let current = item
                .binding(&bindings)
                .unwrap();
            assert!(current.repeat());
            assert_eq!(current.note(), Some(b"new-\xfe".as_bstr()));
            assert!(Rc::ptr_eq(current.command_list(), &replacement));

            window_customize_set_note(&bindings, &characters, &current, None);
            let current = item
                .binding(&bindings)
                .unwrap();
            assert_eq!(current.note(), None);
            assert!(current.repeat());
            assert!(Rc::ptr_eq(current.command_list(), &replacement));
            assert_eq!(snapshot.note(), Some(b"note-\xff".as_bstr()));
            assert!(snapshot.repeat());
        }

        #[test]
        fn note_values_resolve_the_live_binding_and_empty_bytes_remove_its_note() {
            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            let commands = parse(core.command_borrow(), b"display-message live", None).unwrap();
            let bindings = KeyBindings::new();
            let characters = LoggedCharacterTable::default();
            let mut item = CustomizeItem::new(Weak::new());
            item.set_table(BString::from(b"notes".as_slice()));
            let key = Key::from_char('n');
            item.set_key(key);
            bindings.add(&characters, item.table(), key, Some(b"old"), false, Some(commands.clone()));

            assert!(window_customize_set_note_value(&bindings, &characters, &item, b"note-\xff"));
            let current = item
                .binding(&bindings)
                .unwrap();
            assert_eq!(current.note(), Some(b"note-\xff".as_bstr()));
            assert!(!current.repeat());
            assert!(Rc::ptr_eq(current.command_list(), &commands));

            bindings.add(&characters, item.table(), key, Some(b"live"), true, Some(commands.clone()));
            assert!(window_customize_set_note_value(&bindings, &characters, &item, b""));
            let current = item
                .binding(&bindings)
                .unwrap();
            assert_eq!(current.note(), None);
            assert!(current.repeat());
            assert!(Rc::ptr_eq(current.command_list(), &commands));

            bindings.remove_binding(&characters, item.table(), key);
            assert!(!window_customize_set_note_value(&bindings, &characters, &item, b"missing"));
            assert!(
                item.binding(&bindings)
                    .is_none()
            );
        }
    }
}

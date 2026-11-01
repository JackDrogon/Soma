use std::ptr;

use soma_command::command_borrow::CommandBorrow;
use soma_command::parser::entry::{parse, parse_default};
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_entry::OptionEntry;
use soma_config::options::option_name::OptionName;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::{OptionFlags, OptionKind};
use soma_config::options::value::option_value::OptionValue;
use soma_events::{events, hooks};
use soma_kernel::error::{Error, Message, Result, UiError};
use soma_kernel::model_key::ClientKey;
use soma_platform::bytes::built_bytes;
use soma_server::option_changes::OptionChanges;
use soma_ui::mode::customize::customize_item::{
    CustomizeItem, CustomizeItemKind, CustomizeOptionKind, CustomizeScope,
};
use soma_ui::mode::customize::customize_mode_state::CustomizeModeState;
use soma_ui::mode::customize::customize_options::{resolve_owner_option, window_customize_resolve_owner_option};
use soma_ui::mode::customize::customize_owner::CustomizeOwner;
use soma_ui::mode::mode_borrow::ModeBorrow;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::prompt::prompt::PromptResult;
use soma_ui::status::status_line::status_message_plain;

use super::input::window_customize_item_state;

/// Parses and stores text using the resolved option schema, without notifying dependents or refreshing the tree.
/// Parsing corresponds to `window_customize_set_option_value()`; callers handle hook registration and changes.
/// The owner must be valid. `None` means no source option or required local array exists;
/// `Some(Err(_))` preserves parse/array errors, while `Some(Ok(()))` records a commit.
/// A whole-array edit inserts at the first unused numeric key rather than replacing the array.
///
/// # Errors
/// The inner result preserves command/scalar/array parse errors without notifying dependents or refreshing rows.
///
/// # Panics
/// Panics if a successfully parsed scalar is absent from its scratch store.
fn window_customize_store_option(
    command: CommandBorrow<'_>,
    owner: CustomizeOwner,
    name_bytes: &[u8],
    array_key: Option<&[u8]>,
    value: &[u8],
) -> Option<Result<()>> {
    // Step 1: resolve inherited schema and parse commands before borrowing the destination store.
    command
        .ui()
        .with_mode(|input| {
            let definition = resolve_owner_option(input.mux(), owner, |owner| {
                local_option_definition(input, owner, name_bytes)
            })?;
            let is_array = definition.is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::ARRAY)
            });
            let kind = definition.map_or(OptionKind::String, |definition| definition.kind);
            let commands = if !is_array && kind == OptionKind::Command {
                match parse(command, value, None) {
                    Ok(commands) => Some(commands),
                    Err(error) => return Some(Err(error)),
                }
            } else {
                None
            };
            let prepared_default = definition.and_then(|definition| parse_default(command, definition));
            // Step 2: validate scalar text in a scratch store before the destination can be changed.
            let parsed =
                match prepare_option_text(input, definition, name_bytes, value, !is_array && commands.is_none())
                {
                    Ok(parsed) => parsed,
                    Err(error) => return Some(Err(error)),
                };
            if is_array {
                return store_array_option(command, owner, name_bytes, array_key, value, kind);
            }
            // Step 3: commit defaults and the prepared value under one destination borrow.
            owner.with_options_mut(input.globals(), input.mux(), |options| {
                let option_is_set = options
                    .get_only(name_bytes)
                    .is_some();
                if !option_is_set && let Some(definition) = definition {
                    options.set_default(definition, prepared_default);
                }
                if let Some(commands) = commands {
                    options.set_command(name_bytes, commands);
                    return Some(Ok(()));
                }
                let parsed_entry = parsed
                    .get_only(name_bytes)
                    .expect("the scratch option was parsed");
                if kind == OptionKind::String {
                    options.set_string(
                        name_bytes,
                        parsed_entry.to_bytes(input.characters(), None, false),
                        false,
                    );
                } else {
                    options.set_number(name_bytes, parsed_entry.required_number(name_bytes));
                }
                Some(Ok(()))
            })
        })
}

/// Keeps customize's key-before-parse order while ending the owner borrow before command admission.
fn store_array_option(
    command: CommandBorrow<'_>,
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
    value: &[u8],
    kind: OptionKind,
) -> Option<Result<()>> {
    command
        .ui()
        .with_mode(|input| {
            let key = owner.with_options(input.globals(), input.mux(), |options| {
                let option = options.get_only(name)?;
                if let Some(key) = array_key {
                    return Some(option.array_key(key));
                }
                // Preserve the editor's original occupied-index selection, distinct from CLI free_index.
                let mut index = 0;
                while index < i32::MAX as u32
                    && option
                        .array_item_at(index)
                        .is_none()
                {
                    index += 1;
                }
                let key = built_bytes(|out| write!(out, "{index}"));
                Some(option.array_key(&key))
            })?;
            let key = match key {
                Ok(key) => key,
                Err(error) => return Some(Err(error)),
            };
            let commands = if kind == OptionKind::Command {
                match parse(command, value, None) {
                    Ok(commands) => Some(commands),
                    Err(error) => return Some(Err(error)),
                }
            } else {
                None
            };
            owner.with_options_mut(input.globals(), input.mux(), |options| {
                let option = options.get_only_mut(name)?;
                if let Some(commands) = commands {
                    option.store_item(key, OptionValue::Command(Some(commands)));
                    return Some(Ok(()));
                }
                Some(option.set_item_text(key, value, false))
            })
        })
}

/// Prepares the scratch-store phase of `window_customize_set_option_value()` without touching the owner.
/// The caller explicitly selects scalar parsing; command and array paths retain an empty scratch store.
///
/// # Errors
/// Propagates scalar option parsing errors before any destination defaults or values are changed.
fn prepare_option_text(
    input: ModeBorrow<'_>,
    definition: Option<&'static OptionDef>,
    name_bytes: &[u8],
    value: &[u8],
    parse_scalar: bool,
) -> Result<Box<OptionStore>> {
    let mut parsed = Box::new(OptionStore::new(None));
    if parse_scalar {
        // The scratch tree needs the entry the parse replaces: a schema default, or an empty user option.
        match definition {
            Some(definition) => {
                parsed.set_default(definition, None);
            }
            None => {
                parsed.set_string(name_bytes, b"", false);
            }
        }
        parsed.set_from_text(
            input.style_links(),
            (input.widths(), input.characters()),
            definition,
            name_bytes,
            soma_config::options::option_store::OptionTextUpdate {
                value: Some(value),
                append: false,
                inherited_number: None,
            },
        )?;
    }
    Ok(parsed)
}

/// Distinguishes a missing local entry from a user entry, which has no schema definition.
fn local_option_definition(
    input: ModeBorrow<'_>,
    owner: CustomizeOwner,
    name: &[u8],
) -> Option<Option<&'static OptionDef>> {
    owner.with_options(input.globals(), input.mux(), |options| {
        options
            .get_only(name)
            .map(OptionEntry::definition)
    })
}

/// Port of `window_customize_option_editable()`: returns one for a revalidated, locally present text-editable option.
/// Returns zero for another row kind, changed owner, absent local option, flag or choice; this does not mutate it.
pub(super) fn window_customize_option_editable(
    command: CommandBorrow<'_>,
    mode: &CustomizeModeState,
    item: &CustomizeItem,
) -> i32 {
    if item.r#type() != CustomizeItemKind::Option
        || command
            .ui()
            .with_mode(|input| mode.check_item(input, item, None))
            == 0
    {
        return 0;
    }
    item.owner()
        .with_options(
            command
                .mux()
                .globals(),
            command
                .mux()
                .mux(),
            |options| {
                let Some(option) = options.get_only(item.name()) else {
                    return 0;
                };
                let definition = option.definition();
                match definition {
                    Some(definition) if matches!(definition.kind, OptionKind::Flag | OptionKind::Choice) => 0,
                    _ => 1,
                }
            },
        )
}

/// Commits valid editor text and registers user hooks before notifying option dependents.
/// Port of `window_customize_set_option_value()`; the caller must validate editability and owner first.
/// Returns `false` for an absent option or rejected value; the editor cannot display those errors.
pub(super) fn window_customize_set_option_value(
    command: CommandBorrow<'_>,
    item: &CustomizeItem,
    value: &[u8],
) -> bool {
    let result = window_customize_store_option(command, item.owner(), item.name(), item.array_key(), value);
    if !matches!(result, Some(Ok(()))) {
        return false;
    }
    if item.option_type() == CustomizeOptionKind::Hooks
        && item
            .name()
            .first()
            == Some(&b'@')
    {
        command
            .ui()
            .with_mode(|input| {
                events::register_hook(
                    &mut input
                        .events()
                        .registry()
                        .borrow_mut(),
                    item.name(),
                );
            });
    }
    OptionChanges::new(command.server()).push(item.name());
    true
}

/// Unsets one option or array entry, restoring the schema default for a global scalar.
/// Port of `window_customize_unset_option()`; changed owners and absent options are ignored.
/// Selection moves before deleting a current array row; the caller notifies dependents and refreshes the tree.
pub(super) fn window_customize_unset_option(
    command: CommandBorrow<'_>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) {
    command
        .ui()
        .with_mode(|input| {
            if data.check_item(input, item, None) == 0 {
                return;
            }
            let owner = item.owner();
            let name = item
                .name()
                .as_slice();
            let array_key = item.array_key();
            let Some(definition) = local_option_definition(input, owner, name) else {
                return;
            };
            if item
                .array_key()
                .is_some()
                && data
                    .tree()
                    .current_item()
                    .customize()
                    .as_ref()
                    .is_some_and(|current| ptr::eq(current.as_ref(), item))
            {
                data.tree()
                    .up(false);
            }
            let prepared = if owner.is_global_options() && array_key.is_none() {
                definition.and_then(|definition| parse_default(command, definition))
            } else {
                None
            };
            let removed = owner.with_options_mut(input.globals(), input.mux(), |options| {
                options.unset(name, array_key, prepared)
            });
            if let Ok(Some(monitor)) = removed {
                hooks::hook_monitor_state::release_hook_monitor(
                    command
                        .server()
                        .control()
                        .events(),
                    monitor,
                );
            }
        });
}

/// Removes overrides through the owner hierarchy without resetting an individual array entry.
/// Port of `window_customize_reset_option()`; changed owners and array-element rows are ignored.
/// Walks local to global, restoring global schema defaults; notification and tree refresh belong to the caller.
pub(super) fn window_customize_reset_option(
    command: CommandBorrow<'_>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) {
    command
        .ui()
        .with_mode(|input| {
            if data.check_item(input, item, None) == 0 {
                return;
            }
            if item
                .array_key()
                .is_some()
            {
                return;
            }
            let name = item
                .name()
                .as_slice();
            let mut owner = Some(item.owner());
            while let Some(current) = owner {
                owner = current.parent(input.mux());
                let Some(definition) = local_option_definition(input, current, name) else {
                    continue;
                };
                let prepared = if current.is_global_options() {
                    definition.and_then(|definition| parse_default(command, definition))
                } else {
                    None
                };
                let removed = current.with_options_mut(input.globals(), input.mux(), |options| {
                    options.unset(name, None, prepared)
                });
                if let Ok(Some(monitor)) = removed {
                    hooks::hook_monitor_state::release_hook_monitor(
                        command
                            .server()
                            .control()
                            .events(),
                        monitor,
                    );
                }
            }
        });
}

/// Port of `window_customize_set_option_callback()`: commits nonempty prompt text after state/owner revalidation.
/// Rejected values show a status error; absent options or invalidated rows close unchanged.
/// A successful commit registers user hooks, notifies option dependents, rebuilds and redraws before closing.
pub(super) fn window_customize_set_option_callback(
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
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if snapshot.check_item(dependencies, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(result) =
        window_customize_store_option(command, item.owner(), item.name(), item.array_key(), input)
    else {
        return PromptResult::PROMPT_CLOSE;
    };
    if let Err(error) = result {
        let text = option_error_text(&error);
        status_message_plain(command.ui(), client, |message| message.bytes(&text));
        return PromptResult::PROMPT_CLOSE;
    }
    if item.option_type() == CustomizeOptionKind::Hooks
        && item
            .name()
            .first()
            == Some(&b'@')
    {
        events::register_hook(
            &mut dependencies
                .events()
                .registry()
                .borrow_mut(),
            item.name(),
        );
    }
    OptionChanges::new(command.server()).push(item.name());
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

/// Why an edit was refused, as the status line shows it: first letter capitalised.
fn option_error_text(error: &Error) -> Vec<u8> {
    let mut text = error.message();
    // tmux insists on a UTF-8 locale, where C toupper() changes only ASCII bytes.
    if let Some(first) = text.first_mut() {
        first.make_ascii_uppercase();
    }
    text
}

/// Port of `window_customize_add_option_callback()`: accepts a user option/hook name followed by a nonempty value.
/// Only user names without array keys are allowed; malformed input reports a status error, invalidated rows close.
/// A commit registers a user hook when needed, notifies dependents, rebuilds and redraws, then closes the prompt.
pub(super) fn window_customize_add_option_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    client: Option<ClientKey>,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    // Step 1: validate the retained mode/owner before interpreting the submitted user name and value.
    let dependencies = context.input();
    let Some(state) = window_customize_item_state(dependencies, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if snapshot.check_item(dependencies, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    // Step 2: require a complete user name without an array key before any mutation.
    let name_length = input
        .iter()
        .position(|byte| matches!(byte, b' ' | b'\t'))
        .unwrap_or(input.len());
    let mut value = &input[name_length..];
    while matches!(value.first(), Some(b' ' | b'\t')) {
        value = &value[1..];
    }
    if name_length == 0 || value.is_empty() {
        let error = Error::from(UiError::ModeUserOptionIncomplete);
        status_message_plain(command.ui(), client, |message| message.bytes(&error.message()));
        return PromptResult::PROMPT_CLOSE;
    }
    let matched = OptionName::resolve(&input[..name_length]);
    // Only a user option without an array key can be added here.
    let name = match &matched {
        Ok(name)
            if name
                .key()
                .is_none()
                && OptionName::is_user(name.name()) =>
        {
            name.name()
        }
        _ => {
            let error = Error::from(UiError::ModeUserNameInvalid {
                hook: item.option_type() == CustomizeOptionKind::Hooks,
            });
            status_message_plain(command.ui(), client, |message| message.bytes(&error.message()));
            return PromptResult::PROMPT_CLOSE;
        }
    };
    // Step 3: commit, register hooks and notify before refreshing the list.
    commit_user_option(command, &snapshot, item, name, value);
    PromptResult::PROMPT_CLOSE
}

/// Commits `window_customize_add_option_callback()`'s validated user name and value at its original effect point.
/// Hook registration precedes option-change notification; tree refresh follows both without an owner borrow.
fn commit_user_option(
    command: CommandBorrow<'_>,
    snapshot: &CustomizeModeState,
    item: &CustomizeItem,
    name: &[u8],
    value: &[u8],
) {
    command
        .ui()
        .with_mode(|dependencies| {
            item.owner()
                .with_options_mut(dependencies.globals(), dependencies.mux(), |options| {
                    options.set_string(name, value, false);
                });
            if item.option_type() == CustomizeOptionKind::Hooks {
                events::register_hook(
                    &mut dependencies
                        .events()
                        .registry()
                        .borrow_mut(),
                    name,
                );
            }
        });
    OptionChanges::new(command.server()).push(name);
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

/// Resolves `window_customize_set_option()` scope policy without reading or mutating any owner.
/// Arrays stay at their displayed scope; unsupported pane requests have already been cleared by the caller.
pub(super) fn option_edit_scope(
    current: CustomizeScope,
    is_array: bool,
    global: bool,
    pane: bool,
) -> CustomizeScope {
    if is_array {
        current
    } else if global {
        match current {
            CustomizeScope::Session => CustomizeScope::GlobalSession,
            CustomizeScope::Window | CustomizeScope::Pane => CustomizeScope::GlobalWindow,
            scope => scope,
        }
    } else {
        match current {
            CustomizeScope::Window | CustomizeScope::Pane | CustomizeScope::GlobalWindow => {
                if pane {
                    CustomizeScope::Pane
                } else {
                    CustomizeScope::Window
                }
            }
            CustomizeScope::GlobalSession => CustomizeScope::Session,
            scope => scope,
        }
    }
}

/// Applies immediate flag/choice cases of `window_customize_set_option()`; reports whether no prompt is needed.
/// Destination defaults are installed only after reading the current inherited value.
///
/// # Panics
/// Panics if a schema flag or choice has no numeric value.
pub(super) fn set_immediate_option(
    command: CommandBorrow<'_>,
    owner: CustomizeOwner,
    name_bytes: &[u8],
    definition: Option<&'static OptionDef>,
) -> bool {
    if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Flag) {
        let current = window_customize_resolve_owner_option(command.ui(), owner, name_bytes, None)
            .and_then(|option| option.number)
            .expect("flag option has no number");
        owner.with_options_mut(
            command
                .mux()
                .globals(),
            command
                .mux()
                .mux(),
            |options| {
                if options
                    .get_only(name_bytes)
                    .is_none()
                {
                    options.set_default(definition, None);
                }
                options.set_number(name_bytes, (current == 0) as i64);
            },
        );
    } else if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Choice) {
        let current = window_customize_resolve_owner_option(command.ui(), owner, name_bytes, None)
            .and_then(|option| option.number)
            .expect("choice option has no number") as usize;
        let choice = if definition
            .choices
            .get(current + 1)
            .is_some()
        {
            current + 1
        } else {
            0
        };
        owner.with_options_mut(
            command
                .mux()
                .globals(),
            command
                .mux()
                .mux(),
            |options| {
                if options
                    .get_only(name_bytes)
                    .is_none()
                {
                    options.set_default(definition, None);
                }
                options.set_number(name_bytes, choice as i64);
            },
        );
    } else {
        return false;
    }
    true
}

/// Port of `window_customize_set_array_key_callback()`: copies an element to an unused key before removing the old key.
/// Dead state, empty input, a changed owner, missing option or occupied destination closes unchanged;
/// array parse errors show status text. Success notifies dependents and refreshes the tree before closing.
pub(super) fn window_customize_set_array_key_callback(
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
    let name = item.name();
    let Some(old_key) = item.array_key() else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if snapshot.check_item(dependencies, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name_bytes = name.as_slice();
    let new_key = input;
    let value = item
        .owner()
        .with_options(dependencies.globals(), dependencies.mux(), |options| {
            let option = options.get_only(name_bytes)?;
            if option
                .array_item(new_key)
                .is_some()
            {
                return None;
            }
            Some(option.to_bytes(dependencies.characters(), Some(old_key), false))
        });
    let Some(value) = value else {
        return PromptResult::PROMPT_CLOSE;
    };
    let Some(result) = window_customize_store_option(command, item.owner(), name_bytes, Some(new_key), &value)
    else {
        return PromptResult::PROMPT_CLOSE;
    };
    if let Err(error) = result {
        let text = option_error_text(&error);
        status_message_plain(command.ui(), client, |message| message.bytes(&text));
        return PromptResult::PROMPT_CLOSE;
    }
    item.owner()
        .with_options_mut(dependencies.globals(), dependencies.mux(), |options| {
            if let Some(option) = options.get_only_mut(name_bytes) {
                let _ = option.array_unset(old_key);
            }
        });
    OptionChanges::new(command.server()).push(name_bytes);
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

#[cfg(test)]
mod tests {
    mod editing {
        /// Given a live server option row, when edited, unset or reset, then parsing and schema defaults stay intact.
        #[test]
        fn edits_reject_invalid_numbers_and_restore_server_defaults() {
            use bstr::BString;
            use soma_command::target::find_state::FindState;
            use soma_config::options;
            use soma_config::options::option_owner::OptionOwner;
            use soma_deadline::deadline_kind::DeadlineKind;
            use soma_deadline::deadline_owner::DeadlineOwner;
            use soma_events::events::Events;
            use soma_events::monitor;
            use soma_kernel::key::key::Key;
            use soma_kernel::target::FindFlags;
            use soma_language::args::Args;
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;
            use soma_ui::mode::customize::customize_mode_state::{CustomizeChange, OPTIONS_TABLE_SERVER};
            use soma_ui::mode::customize::customize_options::{
                window_customize_option_value, window_customize_resolve_owner_option,
            };
            use soma_ui::mode::customize::customize_owner::CustomizeOwnerName;
            use soma_ui::mode::customize::lifecycle::WINDOW_CUSTOMIZE_MODE;
            use soma_ui::mode::list::nodes::ObjectTag;
            use soma_ui::mode::modes::Modes;

            use super::super::{
                CustomizeItem, CustomizeModeState, CustomizeOptionKind, CustomizeOwner, CustomizeScope,
                PromptResult, hooks, window_customize_add_option_callback, window_customize_item_state,
                window_customize_reset_option, window_customize_set_array_key_callback,
                window_customize_set_option_callback, window_customize_set_option_value,
                window_customize_unset_option,
            };
            use crate::mode::customize::change::{
                window_customize_change_current_callback, window_customize_change_tagged_callback,
            };
            use crate::mode::customize::input::window_customize_add_current;
            use crate::mode::entry::ModeEntry;
            use crate::mode::list::input::TreeInput;
            use crate::test_fixtures::root::PaneFixture;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            let formats = core.format_borrow();
            let events = core.events_borrow();
            let pane = fixture.pane();
            mux.with_registry_mut(|registry| {
                let window = registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
            let default = core
                .options(OptionOwner::Global)
                .number(b"escape-time");
            let mut target = FindState::default();
            let session = mux.with_registry(|registry| {
                registry
                    .first_session_key()
                    .unwrap()
            });
            mux.with_registry(|registry| target.fill_from_session(registry, session, FindFlags::empty()));
            assert!(
                mux.with_registry(|registry| registry.target_is_live(&target.snapshot())),
                "customize mode needs a complete target"
            );
            let mut arguments = Args::default();
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_CUSTOMIZE_MODE,
                None,
                Some(&target.snapshot()),
                Some(&mut arguments)
            ));
            let mode = ui
                .with_pane_ui(pane, |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();
            Modes::new(ui)
                .with_mode(mode, |context| {
                    let state = context.state::<CustomizeModeState>();
                    let snapshot = state
                        .borrow()
                        .callback_snapshot();
                    // The server owner holds the option locally, so resolution stops at its own snapshot.
                    let option = window_customize_resolve_owner_option(
                        core.ui_borrow(),
                        CustomizeOwner::new(CustomizeOwnerName::Server),
                        b"escape-time",
                        None,
                    )
                    .unwrap();
                    let group = (3u64 << 62) | ((OPTIONS_TABLE_SERVER << 1) as u64) | 1;
                    // A group opens an add prompt; an option row is not an add target.
                    assert!(
                        snapshot
                            .tree()
                            .set_current(ObjectTag::Value(group)),
                        "server option group is visible"
                    );
                    assert!(
                        window_customize_add_current(&snapshot, core.command_borrow(), None),
                        "group selection must open a prompt"
                    );
                    assert!(
                        snapshot
                            .tree()
                            .has_prompt()
                    );
                    snapshot
                        .tree()
                        .clear_prompt();
                    snapshot
                        .tree()
                        .expand(core.ui_borrow(), ObjectTag::Value(group));
                    assert!(
                        snapshot
                            .tree()
                            .set_current(ObjectTag::Value(option.tag)),
                        "server option row is visible"
                    );
                    assert!(
                        !window_customize_add_current(&snapshot, core.command_borrow(), None),
                        "an option row cannot add another row"
                    );
                    assert!(
                        !snapshot
                            .tree()
                            .has_prompt()
                    );
                    let item = snapshot
                        .tree()
                        .current_item()
                        .customize()
                        .unwrap();
                    // When / Then
                    assert!(window_customize_set_option_value(core.command_borrow(), &item, b"42"));
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        42
                    );
                    assert!(!window_customize_set_option_value(core.command_borrow(), &item, b"invalid"));
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        42
                    );
                    window_customize_unset_option(core.command_borrow(), &snapshot, &item);
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        default
                    );
                    assert!(window_customize_set_option_value(core.command_borrow(), &item, b"43"));
                    window_customize_reset_option(core.command_borrow(), &snapshot, &item);
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        default
                    );
                    assert!(
                        window_customize_set_option_callback(
                            core.command_borrow(),
                            context,
                            None,
                            &item,
                            b"invalid"
                        ) == PromptResult::PROMPT_CLOSE
                    );
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        default
                    );
                    window_customize_set_option_callback(core.command_borrow(), context, None, &item, b"44");
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        44
                    );
                    assert!(
                        snapshot
                            .tree()
                            .set_current(ObjectTag::Value(option.tag))
                    );
                    state
                        .borrow_mut()
                        .set_change(CustomizeChange::Reset);
                    window_customize_change_current_callback(
                        core.command_borrow(),
                        context,
                        snapshot.tree(),
                        b"n",
                    );
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        44
                    );
                    window_customize_change_current_callback(
                        core.command_borrow(),
                        context,
                        snapshot.tree(),
                        b"Y",
                    );
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        default
                    );
                    assert!(window_customize_set_option_value(core.command_borrow(), &item, b"45"));
                    assert!(
                        snapshot
                            .tree()
                            .set_current(ObjectTag::Value(option.tag))
                    );
                    TreeInput::new(snapshot.tree()).handle_key(
                        core.command_borrow(),
                        None,
                        &mut Key::from_char('t'),
                        None,
                        None,
                        None,
                    );
                    assert_eq!(
                        snapshot
                            .tree()
                            .tagged_count(),
                        1
                    );
                    state
                        .borrow_mut()
                        .set_change(CustomizeChange::Unset);
                    window_customize_change_tagged_callback(
                        core.command_borrow(),
                        context,
                        snapshot.tree(),
                        b"n",
                    );
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        45
                    );
                    window_customize_change_tagged_callback(
                        core.command_borrow(),
                        context,
                        snapshot.tree(),
                        b"y",
                    );
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .number(b"escape-time"),
                        default
                    );

                    let mut hook = Box::new(CustomizeItem::new(
                        snapshot
                            .weak()
                            .clone(),
                    ));
                    hook.set_scope(CustomizeScope::Server);
                    hook.set_owner(item.owner());
                    hook.set_option_type(CustomizeOptionKind::Hooks);
                    window_customize_add_option_callback(
                        core.command_borrow(),
                        context,
                        None,
                        &hook,
                        b"@raw-\xff value-\xfe",
                    );
                    assert!(Events::new(events.dispatch()).is_hook_event(b"@raw-\xff"));
                    hook.set_name(BString::from(b"@raw-\xff".as_slice()));
                    window_customize_set_option_callback(
                        core.command_borrow(),
                        context,
                        None,
                        &hook,
                        b"changed-\xfe",
                    );
                    assert_eq!(
                        window_customize_option_value(
                            mux.globals(),
                            mux.mux(),
                            formats.characters(),
                            hook.owner(),
                            hook.name(),
                            None
                        ),
                        Some(BString::from(b"changed-\xfe".as_slice()))
                    );

                    // Both customize removal paths must tear down the monitored hook, not only its value.
                    for reset in [false, true] {
                        hooks::hooks::Hooks::new(events).add_monitor(
                            hooks::hooks::HookMonitorSpec {
                                name: hook.name(),
                                kind: monitor::subscription::MonitorTargetKind::MONITOR_SESSION,
                                id: -1,
                                format: b"#{session_name}",
                                flags: monitor::subscription::MonitorNotifyFlags::empty(),
                            },
                            target.snapshot(),
                            None,
                            options::schema::OptionScope::SERVER,
                            true,
                        );
                        let key = hook
                            .owner()
                            .with_options(mux.globals(), mux.mux(), |store| {
                                let entry = store
                                    .get_only(hook.name())
                                    .unwrap();
                                let lease = entry
                                    .monitor()
                                    .unwrap();
                                let monitor =
                                    hooks::hook_monitor::HookMonitor::new(events.hook_monitors(), lease)
                                        .unwrap();
                                monitor
                                    .key()
                                    .unwrap()
                            });
                        let registrations = events
                            .hook_monitors()
                            .keys()
                            .len();
                        if reset {
                            window_customize_reset_option(core.command_borrow(), &snapshot, &hook);
                        } else {
                            window_customize_unset_option(core.command_borrow(), &snapshot, &hook);
                        }
                        assert_eq!(
                            events
                                .hook_monitors()
                                .keys()
                                .len(),
                            registrations - 1
                        );
                        assert!(
                            !mux.deadlines()
                                .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions,)
                        );
                    }

                    let mut array = Box::new(CustomizeItem::new(
                        snapshot
                            .weak()
                            .clone(),
                    ));
                    array.set_scope(CustomizeScope::GlobalSession);
                    array.set_owner(CustomizeOwner::new(CustomizeOwnerName::GlobalSession));
                    array.set_name(BString::from("update-environment"));
                    array.set_array_key(Some(BString::from("old")));
                    array
                        .owner()
                        .with_options_mut(mux.globals(), mux.mux(), |options| {
                            let entry = options
                                .get_only_mut(array.name())
                                .unwrap();
                            entry
                                .array_set(b"old", b"raw-\xfe", false)
                                .unwrap();
                            entry
                                .array_set(b"occupied", b"keep", false)
                                .unwrap();
                        });
                    window_customize_set_array_key_callback(
                        core.command_borrow(),
                        context,
                        None,
                        &array,
                        b"occupied",
                    );
                    window_customize_set_array_key_callback(
                        core.command_borrow(),
                        context,
                        None,
                        &array,
                        b"4294967296",
                    );
                    assert_eq!(
                        window_customize_option_value(
                            mux.globals(),
                            mux.mux(),
                            formats.characters(),
                            array.owner(),
                            array.name(),
                            Some(b"old")
                        ),
                        Some(BString::from(b"raw-\xfe".as_slice())),
                        "occupied or invalid destinations must not remove the source"
                    );
                    window_customize_set_array_key_callback(
                        core.command_borrow(),
                        context,
                        None,
                        &array,
                        b"new-\xff",
                    );
                    array
                        .owner()
                        .with_options(mux.globals(), mux.mux(), |options| {
                            let entry = options
                                .get_only(array.name())
                                .unwrap();
                            assert!(
                                entry
                                    .array_item(b"old")
                                    .is_none()
                            );
                            assert_eq!(
                                entry.to_bytes(formats.characters(), Some(b"new-\xff"), false),
                                b"raw-\xfe"
                            );
                            assert_eq!(entry.to_bytes(formats.characters(), Some(b"occupied"), false), b"keep");
                        });
                })
                .unwrap();
            let retained = Modes::new(ui)
                .with_mode(mode, |context| context.state::<CustomizeModeState>())
                .unwrap();
            let row = Box::new(CustomizeItem::new(
                retained
                    .borrow()
                    .weak()
                    .clone(),
            ));
            assert!(ui.with_mode(|input| window_customize_item_state(input, &row).is_some()));
            pane_mode::reset_pane(core.server_borrow(), pane);
            assert!(
                ui.with_mode(|input| window_customize_item_state(input, &row).is_none()),
                "retained storage must not revive a closed mode"
            );
        }
    }
}

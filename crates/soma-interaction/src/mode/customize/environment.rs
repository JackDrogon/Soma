use std::ptr;

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_kernel::environment::environment::Environment;
use soma_kernel::error::{Error, Message, UiError};
use soma_kernel::model_key::ClientKey;
use soma_ui::mode::customize::customize_item::CustomizeItem;
use soma_ui::mode::customize::customize_mode_state::CustomizeModeState;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::prompt::prompt::PromptResult;
use soma_ui::status::status_line::status_message_plain;

use super::input::window_customize_item_state;

/// Port of `window_customize_set_environment_value()`: sets bytes, preserving the live hidden flag.
/// Falls back to the row's saved flag only when the entry is absent; empty bytes are a value, not removal.
pub(super) fn window_customize_set_environment_value(
    environment: &mut Environment,
    name: &[u8],
    saved_hidden: bool,
    value: &[u8],
) {
    // The live entry, when it still exists, owns the hidden flag; the item only carries
    // the snapshot taken when the tree was built.
    let hidden = environment
        .find(name)
        .map(|entry| entry.is_hidden())
        .unwrap_or(saved_hidden);
    environment.set(name, value, hidden);
}

/// Port of `window_customize_set_environment_callback()`: commits input after mode and owner revalidation.
/// Even empty bytes set a value. Invalidated rows close unchanged; a commit rebuilds, draws and marks redraw.
pub(super) fn window_customize_set_environment_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let dependencies = context.input();
    let Some(state) = window_customize_item_state(dependencies, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if snapshot.check_item(dependencies, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name = item
        .name()
        .as_slice();
    let hidden = item.environ_hidden();
    item.owner()
        .with_environment_mut(dependencies.globals(), dependencies.mux(), |environment| {
            window_customize_set_environment_value(environment, name, hidden, input);
        });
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

/// Port of `window_customize_add_environment_callback()`: accepts `name=value` or a cleared entry as `-name`.
/// Empty input or invalidated state closes unchanged; malformed assignments/removals show a status error.
/// Valid input mutates the selected environment, then rebuilds and redraws before closing.
pub(super) fn window_customize_add_environment_callback(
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
    if let Some(name) = input.strip_prefix(b"-") {
        if name.is_empty() || name.contains(&b'=') {
            let error = Error::from(UiError::ModeEnvironmentRemovalInvalid {
                input: BString::from(input),
            });
            status_message_plain(command.ui(), client, |message| message.bytes(&error.message()));
            return PromptResult::PROMPT_CLOSE;
        }
        item.owner()
            .with_environment_mut(dependencies.globals(), dependencies.mux(), |environment| {
                environment.clear(name)
            });
    } else {
        let separator = match input
            .iter()
            .position(|byte| *byte == b'=')
        {
            Some(separator) if separator != 0 => separator,
            _ => {
                let error = Error::from(UiError::ModeEnvironmentAssignmentInvalid);
                status_message_plain(command.ui(), client, |message| message.bytes(&error.message()));
                return PromptResult::PROMPT_CLOSE;
            }
        };
        item.owner()
            .with_environment_mut(dependencies.globals(), dependencies.mux(), |environment| {
                environment.set(&input[..separator], &input[separator + 1..], false);
            });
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
    PromptResult::PROMPT_CLOSE
}

/// Port of `window_customize_unset_environment()`: revalidates and removes a locally present variable entirely.
/// Moves selection first when unsetting its current row; a missing variable or changed owner is a no-op.
pub(super) fn window_customize_unset_environment(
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
            if !owner.with_environment(input.globals(), input.mux(), |environment| {
                environment
                    .find(name)
                    .is_some()
            }) {
                return;
            }
            let current = data
                .tree()
                .current_item()
                .customize();
            if current
                .as_ref()
                .is_some_and(|current| ptr::eq(current.as_ref(), item))
            {
                data.tree()
                    .up(false);
            }
            owner.with_environment_mut(input.globals(), input.mux(), |environment| environment.unset(name));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    mod hidden_flags {
        use super::*;

        /// Given a hidden variable, when edited to empty bytes, then it remains a set hidden entry.
        #[test]
        fn an_empty_value_is_not_a_cleared_entry() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"NAME", b"old", true);
            // When
            let (value, hidden) = edited_entry(&mut environment, "NAME", false, b"");
            // Then
            assert_eq!(value.as_deref(), Some(b"".as_slice()));
            assert!(hidden);
        }

        /// Given a cleared hidden entry, when edited, then its live flag outranks the stale item snapshot.
        #[test]
        fn cleared_live_entry_keeps_its_hidden_flag() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"NAME", b"old", true);
            environment.clear(b"NAME");
            // When
            let (value, hidden) = edited_entry(&mut environment, "NAME", false, b"typed");
            // Then
            assert_eq!(value.as_deref(), Some(b"typed".as_slice()), "edited value must be stored");
            assert!(hidden, "live hidden flag must survive");
        }
    }

    fn edited_entry(
        environment: &mut Environment,
        name: &str,
        saved_hidden: bool,
        typed: &[u8],
    ) -> (Option<Vec<u8>>, bool) {
        window_customize_set_environment_value(environment, name.as_bytes(), saved_hidden, typed);

        let entry = environment
            .find(name.as_bytes())
            .expect("the edit must leave an entry behind");
        let value = entry
            .value()
            .map(|value| value.to_vec());
        (value, entry.is_hidden())
    }

    #[test]
    fn a_live_hidden_entry_stays_hidden_across_an_edit() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"old", true);

        let (value, hidden) = edited_entry(&mut environment, "NAME", false, b"new-\xfe");
        assert_eq!(value.as_deref(), Some(&b"new-\xfe"[..]));
        assert!(hidden);
    }

    #[test]
    fn a_live_entry_outranks_the_stale_flag_saved_on_the_item() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"live", false);

        let (value, hidden) = edited_entry(&mut environment, "NAME", true, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(!hidden);
    }

    #[test]
    fn a_missing_entry_falls_back_to_the_flag_saved_on_the_item() {
        let mut environment = Environment::default();

        let (value, hidden) = edited_entry(&mut environment, "NAME", true, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }

    #[test]
    fn the_flag_snapshotted_for_the_tree_survives_a_later_edit() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"old", true);

        // The tree records the flag seen at build time; the entry can be gone by
        // the time the prompt callback runs, which is exactly the fallback path.
        let saved_hidden = environment
            .entries()
            .find(|entry| entry.name() == b"NAME")
            .expect("the built tree saw the entry")
            .is_hidden();
        environment.unset(b"NAME");

        let (value, hidden) = edited_entry(&mut environment, "NAME", saved_hidden, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }

    #[test]
    fn a_cleared_live_entry_keeps_its_flag_when_given_a_value() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"old", true);
        environment.clear(b"NAME");

        let (value, hidden) = edited_entry(&mut environment, "NAME", false, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }
}

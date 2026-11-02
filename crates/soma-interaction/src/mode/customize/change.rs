use std::rc::Rc;

use soma_command::command_borrow::CommandBorrow;
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_server::option_changes::OptionChanges;
use soma_ui::mode::customize::customize_item::{CustomizeItem, CustomizeItemKind};
use soma_ui::mode::customize::customize_mode_state::{CustomizeChange, CustomizeModeState};
use soma_ui::mode::list::mode_tree::ModeTree;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::prompt::prompt::PromptResult;

use super::environment::window_customize_unset_environment;
use super::options::{window_customize_reset_option, window_customize_unset_option};

/// Port of `window_customize_change_current_callback()`: applies the pending change only for `y`.
/// Closes for any other input or a group row; accepted changes rebuild, draw and mark the tree in order.
pub(super) fn window_customize_change_current_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    input: &[u8],
) -> PromptResult {
    let state = context.state::<CustomizeModeState>();
    if !input.eq_ignore_ascii_case(b"y") {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(item) = tree
        .current_item()
        .customize()
    else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    window_customize_change_item(command, &snapshot, &item);
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    tree.mark_redraw(command.ui());
    PromptResult::PROMPT_CLOSE
}

/// Port of `window_customize_change_tagged_callback()`: applies the pending change to tagged rows for `y`.
/// Releases the live state borrow before mutations, then rebuilds and redraws; all input closes the prompt.
pub(super) fn window_customize_change_tagged_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    input: &[u8],
) -> PromptResult {
    let state = context.state::<CustomizeModeState>();
    if !input.eq_ignore_ascii_case(b"y") {
        return PromptResult::PROMPT_CLOSE;
    }
    let snapshot = state
        .borrow()
        .callback_snapshot();
    tree.each_tagged(
        |item| {
            if let Some(item) = item.customize() {
                window_customize_change_item(command, &snapshot, &item);
            }
        },
        false,
    );
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    tree.mark_redraw(command.ui());
    PromptResult::PROMPT_CLOSE
}

/// Applies an unset/reset to one owned row snapshot before notifying option dependents.
/// Port of `window_customize_change_each()`; environment reset is intentionally a no-op.
fn window_customize_change_item(command: CommandBorrow<'_>, data: &CustomizeModeState, item: &CustomizeItem) {
    let kind = item.r#type();
    match data.change() {
        CustomizeChange::Unset => match kind {
            CustomizeItemKind::Key => window_customize_unset_key(command, data, item),
            CustomizeItemKind::Environment => window_customize_unset_environment(command, data, item),
            CustomizeItemKind::Option => window_customize_unset_option(command, data, item),
        },
        CustomizeChange::Reset => match kind {
            CustomizeItemKind::Key => window_customize_reset_key(command, data, item),
            CustomizeItemKind::Option => window_customize_reset_option(command, data, item),
            CustomizeItemKind::Environment => {}
        },
    }
    if kind == CustomizeItemKind::Option {
        OptionChanges::new(command.server()).push(item.name());
    }
}

/// Port of `window_customize_unset_key()`: moves selection before removing the current binding.
/// A missing binding is a no-op; rebuilding and drawing remain the caller's responsibility.
fn window_customize_unset_key(command: CommandBorrow<'_>, data: &CustomizeModeState, item: &CustomizeItem) {
    let clients = command.clients();
    let bindings = clients.bindings();
    let Some(binding) = item.binding(bindings) else {
        return;
    };
    if data.is_current_item(item) {
        data.tree()
            .up(false);
    }
    bindings.remove_binding(clients.characters(), binding.table_name(), binding.key());
}

/// Port of `window_customize_reset_key()`: restores the default binding or removes an added one.
/// Missing bindings and bindings sharing the default command list are unchanged;
/// selection moves first when a current row has no default to restore.
fn window_customize_reset_key(command: CommandBorrow<'_>, data: &CustomizeModeState, item: &CustomizeItem) {
    let clients = command.clients();
    let bindings = clients.bindings();
    let Some(binding) = item.binding(bindings) else {
        return;
    };
    let default_binding = KeyTableRef::lookup(bindings, binding.table_name(), false).and_then(|table| {
        let default = table
            .table()
            .default_binding_cloned(binding.key());
        table.release();
        default
    });
    if default_binding
        .as_ref()
        .is_some_and(|default_binding| Rc::ptr_eq(binding.command_list(), default_binding.command_list()))
    {
        return;
    }
    if default_binding.is_none() && data.is_current_item(item) {
        data.tree()
            .up(false);
    }
    bindings.reset_binding(clients.characters(), binding.table_name(), binding.key());
}

#[cfg(test)]
mod tests {
    use soma_id::resolved_target::ResolvedTarget;
    use soma_ui::prompt::prompt_flags::PromptFlags;

    use super::*;

    /// Given a new row without a live binding, when unset or reset, then no key table is created.
    #[test]
    fn changes_to_missing_targets_leave_key_tables_empty() {
        use crate::mode::list::input::tests::buffer_tree;
        use crate::test_fixtures as command_test_support;
        // Given
        let core = command_test_support::test_core();
        let mut state =
            CustomizeModeState::new(buffer_tree(&core, &[]), None, PromptFlags::empty(), ResolvedTarget::ZEROED);
        let mut item = CustomizeItem::new(
            state
                .weak()
                .clone(),
        );
        item.set_type(CustomizeItemKind::Key);
        // When
        window_customize_change_item(core.command_borrow(), &state, &item);
        state.set_change(CustomizeChange::Reset);
        window_customize_change_item(core.command_borrow(), &state, &item);
        // Then
        assert!(
            KeyTableRef::all(
                core.client_borrow()
                    .bindings()
            )
            .is_empty()
        );
    }
}

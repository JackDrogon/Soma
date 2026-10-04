use super::*;

pub(super) fn window_customize_edit_close_cb(core: &CoreState, mut value: Vec<u8>, edit: CustomizeEditState) {
    let item = edit.item;
    let Some(state) = item
        .mode
        .upgrade()
    else {
        return;
    };
    state
        .borrow_mut()
        .editor = None;
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if value.is_empty() {
        return;
    }
    if value.last() == Some(&b'\n') {
        value.pop();
    }
    let value = crate::platform::bytes::c_string_bytes(&value);
    match edit.edit_type {
        CustomizeEditKind::Option => {
            if window_customize_option_editable(core, &snapshot, &item) != 0
                && !CustomizeOptions::new(core, &snapshot).set_value(&item, value)
            {
                return;
            }
        }
        CustomizeEditKind::KeyCommand => {
            if !window_customize_set_command_value(core, &item, value) {
                return;
            }
        }
        CustomizeEditKind::KeyNote => {
            if !window_customize_set_note_value(core, &item, value) {
                return;
            }
        }
        CustomizeEditKind::Environment => {
            if snapshot.check_item(core, &item, None) == 0 {
                return;
            }
            let name = item
                .name
                .as_slice();
            let hidden = item.environ_hidden;
            item.owner
                .with_environment_mut(core, |environment| {
                    window_customize_set_environment_value(environment, name, hidden, value);
                });
        }
    }
    snapshot
        .tree
        .rebuild(core);
    snapshot
        .tree
        .draw(core);
    snapshot
        .tree
        .mark_redraw(core);
}
pub(super) fn window_customize_start_edit(
    context: &ModeCtx<'_>,
    client: Option<ClientKey>,
    item: Option<&CustomizeItem>,
) {
    let Some(item) = item else { return };
    let core = context.core();
    let state = context.state::<CustomizeModeState>();
    let data = state
        .borrow()
        .callback_snapshot();
    let value: BString;
    let edit_type;
    if state
        .borrow()
        .editor
        .is_some()
    {
        return;
    }
    if item.r#type == CustomizeItemKind::Option {
        if window_customize_option_editable(core, &data, item) == 0 {
            return;
        }
        let array_key = item.array_key();
        let Some(option_value) = window_customize_option_value(core, item.owner, &item.name, array_key) else {
            return;
        };
        value = option_value;
        edit_type = CustomizeEditKind::Option;
    } else if item.r#type == CustomizeItemKind::Key {
        let name = data
            .tree
            .current_name();
        let Some(binding) = item.binding(core) else {
            return;
        };
        if name == b"Command" {
            value = BString::from(
                binding
                    .command_list()
                    .print(CmdListPrint::empty()),
            );
            edit_type = CustomizeEditKind::KeyCommand;
        } else if name == b"Note" {
            value = match binding.note() {
                Some(note) => BString::from(note),
                None => BString::default(),
            };
            edit_type = CustomizeEditKind::KeyNote;
        } else {
            return;
        }
    } else if item.r#type == CustomizeItemKind::Environment {
        if data.check_item(core, item, None) == 0 {
            return;
        }
        let name = item
            .name
            .as_slice();
        let environment_value = item
            .owner
            .with_environment(core, |environment| {
                environment
                    .find(name)
                    .and_then(|entry| entry.value())
            });
        let Some(environment_value) = environment_value else {
            return;
        };
        value = environment_value;
        edit_type = CustomizeEditKind::Environment;
    } else {
        return;
    }
    let edit = CustomizeEditState {
        edit_type,
        item: Rc::new(item.clone()),
    };
    let editor_input: &[u8] = if value.is_empty() { b"\n" } else { &value };
    let Some(client) = client else { return };
    let editor = spawn_editor(
        context.core(),
        client,
        editor_input,
        Box::new(move |core, value| {
            window_customize_edit_close_cb(core, value, edit);
        }),
    );
    state
        .borrow_mut()
        .editor = editor;
}

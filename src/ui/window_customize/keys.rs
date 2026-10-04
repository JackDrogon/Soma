use super::*;
use crate::command::cmd_parse::capitalized_message;
use crate::error::{Error, KernelError, Message, UiError};
use crate::format::{FormatFlags, FormatTag};

/// Key-table rows are built from binding snapshots rather than live binding addresses.
pub(super) struct CustomizeKeys<'a> {
    mode: &'a CustomizeModeState,
}

impl<'a> CustomizeKeys<'a> {
    pub(super) fn new(mode: &'a CustomizeModeState) -> Self {
        Self {
            mode,
        }
    }
}

pub(super) struct CustomizeKeyDraw<'a> {
    item: &'a CustomizeItem,
}

impl<'a> CustomizeKeyDraw<'a> {
    pub(super) fn new(item: &'a CustomizeItem) -> Self {
        Self {
            item,
        }
    }
}

pub(super) fn window_customize_replace_binding(
    core: &CoreState,
    binding: &KeyBinding,
    note: Option<&[u8]>,
    repeat: bool,
    commands: Rc<CmdList>,
) {
    core.key_bindings()
        .add(core.utf8(), binding.table_name(), binding.key(), note, repeat, Some(commands));
}
pub(super) fn window_customize_set_commands(core: &CoreState, binding: &KeyBinding, commands: Rc<CmdList>) {
    let note = binding
        .note()
        .map(AsRef::as_ref);
    window_customize_replace_binding(core, binding, note, binding.repeat(), commands);
}
pub(super) fn window_customize_set_note(core: &CoreState, binding: &KeyBinding, note: Option<&[u8]>) {
    let commands = binding
        .command_list()
        .clone();
    window_customize_replace_binding(core, binding, note, binding.repeat(), commands);
}
pub(super) fn window_customize_set_repeat(core: &CoreState, binding: &KeyBinding, repeat: bool) {
    let note = binding
        .note()
        .map(AsRef::as_ref);
    let commands = binding
        .command_list()
        .clone();
    window_customize_replace_binding(core, binding, note, repeat, commands);
}
pub(super) fn window_customize_set_command_value(core: &CoreState, item: &CustomizeItem, value: &[u8]) -> bool {
    let Some(binding) = item.binding(core) else {
        return false;
    };
    match CmdList::parse(core, value, None) {
        Err(_) => return false,
        Ok(list) => window_customize_set_commands(core, &binding, list),
    }
    true
}
pub(super) fn window_customize_set_note_value(core: &CoreState, item: &CustomizeItem, value: &[u8]) -> bool {
    let Some(binding) = item.binding(core) else {
        return false;
    };
    let note = if value.is_empty() { None } else { Some(value) };
    window_customize_set_note(core, &binding, note);
    true
}
fn binding_differs_from_default(table: &KeyTable, binding: &KeyBinding) -> bool {
    let Some(default_binding) = table.default_binding_cloned(binding.key()) else {
        return true;
    };
    binding.repeat() != default_binding.repeat()
        || binding.note() != default_binding.note()
        || binding
            .command_list()
            .print(CmdListPrint::empty())
            != default_binding
                .command_list()
                .print(CmdListPrint::empty())
}
// Stable across rebind: table name and key, not the binding allocation. Bit 60
// stays clear of option tags (bits 62-63); the low two bits carry the row part.
#[derive(Clone, Copy, Debug)]
enum CustomizeKeyPart {
    Binding,
    Command,
    Note,
    Repeat,
}

fn key_tag(table: &[u8], key: Option<Key>, part: CustomizeKeyPart) -> u64 {
    let mut hasher = DefaultHasher::new();
    (table, key.map(u64::from)).hash(&mut hasher);
    0x1000_0000_0000_0000 | (hasher.finish() & 0x0fff_ffff_ffff_fffc) | part as u64
}
impl CustomizeKeys<'_> {
    pub(super) fn build_keys(&self, core: &CoreState, kt: &KeyTable, filter: Option<&BStr>, target: &FindState) {
        let mut count = 0;
        let mut title = Vec::with_capacity(
            kt.name()
                .len()
                + 12,
        );
        title.extend_from_slice(b"Key Table - ");
        title.extend_from_slice(kt.name());
        let top = self
            .mode
            .tree
            .add(None, TreeItem::None, key_tag(kt.name(), None, CustomizeKeyPart::Binding), &title, None, false);
        self.mode
            .tree
            .disable_tag(top);
        let mut tree = FormatTree::new(core, None, None, FormatTag::None, FormatFlags::empty());
        tree.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
        tree.add(b"is_option", |message| message.bytes(b"0"));
        tree.add(b"is_key", |message| message.bytes(b"1"));
        tree.add(b"is_environment", |message| message.bytes(b"0"));
        for binding in kt.bindings() {
            if self
                .mode
                .presentation
                .hides_defaults()
                && !binding_differs_from_default(kt, &binding)
            {
                continue;
            }
            let key_name = binding
                .key()
                .name(core.utf8(), false);
            tree.add(b"key", |message| message.bytes(&key_name));
            if let Some(note) = binding.note() {
                tree.add(b"key_note", |message| message.bytes(note));
            }
            if let Some(filter) = filter {
                let expanded = tree.expand(filter);
                if !format_true(&expanded) {
                    continue;
                }
            }
            let mut item = self
                .mode
                .new_item();
            item.r#type = CustomizeItemKind::Key;
            item.scope = CustomizeScope::Key;
            item.table = BString::from(kt.name());
            item.key = binding.key();
            item.name = key_name;
            let item = Rc::from(item);
            let expanded = tree.expand(
                self.mode
                    .presentation
                    .format(),
            );
            let tag = key_tag(kt.name(), Some(binding.key()), CustomizeKeyPart::Binding);
            let child = self
                .mode
                .tree
                .add(Some(top), TreeItem::Customize(Rc::clone(&item)), tag, &expanded, None, false);
            let command = binding
                .command_list()
                .print(CmdListPrint::empty());
            let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
            text.extend_from_slice(&command);
            // The binding tag leaves the low bits clear for its child rows.
            let node = self
                .mode
                .tree
                .add(
                    Some(child),
                    TreeItem::Customize(Rc::clone(&item)),
                    tag | CustomizeKeyPart::Command as u64,
                    b"Command",
                    Some(&text),
                    true,
                );
            self.mode
                .tree
                .draw_as_parent(node);
            self.mode
                .tree
                .disable_tag(node);
            let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
            if let Some(note) = binding.note() {
                text.extend_from_slice(note);
            }
            let node = self
                .mode
                .tree
                .add(
                    Some(child),
                    TreeItem::Customize(Rc::clone(&item)),
                    tag | CustomizeKeyPart::Note as u64,
                    b"Note",
                    Some(&text),
                    true,
                );
            self.mode
                .tree
                .draw_as_parent(node);
            self.mode
                .tree
                .disable_tag(node);
            let flag = if binding.repeat() {
                b"on".as_slice()
            } else {
                b"off".as_slice()
            };
            let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
            text.extend_from_slice(flag);
            let node = self
                .mode
                .tree
                .add(
                    Some(child),
                    TreeItem::Customize(item),
                    tag | CustomizeKeyPart::Repeat as u64,
                    b"Repeat",
                    Some(&text),
                    true,
                );
            self.mode
                .tree
                .draw_as_parent(node);
            self.mode
                .tree
                .disable_tag(node);
            count += 1;
        }
        if self
            .mode
            .presentation
            .hides_defaults()
            && count == 0
        {
            self.mode
                .tree
                .remove(top);
        }
    }
}
impl CustomizeKeyDraw<'_> {
    pub(super) fn draw_key(&self, ctx: &mut ScreenWriter<'_>, sx: u32, sy: u32) {
        let cursor = ctx
            .screen()
            .cursor();
        let (cx, cy) = (cursor.x, cursor.y);
        let Some(binding) = self
            .item
            .binding(ctx.core())
        else {
            return;
        };
        let note: &[u8] = match binding.note() {
            Some(note) => note,
            None => b"There is no note for this key.",
        };
        let period: &[u8] = if !note.is_empty() && note.last() != Some(&b'.') {
            b"."
        } else {
            b""
        };
        if !ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| {
            out.bytes(note);
            out.bytes(period);
        }) {
            return;
        }
        ctx.cursor_move(
            Some(cx),
            Some(
                ctx.screen()
                    .cursor_y()
                    + 1,
            ),
            false,
        );
        if ctx
            .screen()
            .cursor_y()
            >= cy + sy - 1
        {
            return;
        }
        if !ctx.write_text(
            cx,
            sx,
            sy - (ctx
                .screen()
                .cursor_y()
                - cy),
            false,
            &GRID_DEFAULT_CELL,
            |out| {
                out.bytes(b"This key is in the ");
                out.bytes(binding.table_name());
                out.bytes(b" table.");
            },
        ) {
            return;
        }
        if window_customize_write_value(
            ctx,
            cx,
            sx,
            sy - (ctx
                .screen()
                .cursor_y()
                - cy),
            0,
            b"Repeat: ",
            |out| {
                out.bytes(if binding.repeat() {
                    b"on".as_slice()
                } else {
                    b"off".as_slice()
                });
            },
        ) == 0
        {
            return;
        }
        ctx.cursor_move(
            Some(cx),
            Some(
                ctx.screen()
                    .cursor_y()
                    + 1,
            ),
            false,
        );
        if ctx
            .screen()
            .cursor_y()
            >= cy + sy - 1
        {
            return;
        }
        let cmd = binding
            .command_list()
            .print(CmdListPrint::empty());
        if window_customize_write_value(
            ctx,
            cx,
            sx,
            sy - (ctx
                .screen()
                .cursor_y()
                - cy),
            0,
            b"Command: ",
            |out| out.bytes(&cmd),
        ) == 0
        {
            return;
        }
        let default_binding = KeyTableRef::lookup(ctx.core(), binding.table_name(), false).and_then(|table| {
            table
                .table()
                .default_binding_cloned(binding.key())
        });
        if let Some(default_binding) = default_binding {
            let default_cmd = default_binding
                .command_list()
                .print(CmdListPrint::empty());
            if cmd != default_cmd {
                window_customize_write_value(
                    ctx,
                    cx,
                    sx,
                    sy - (ctx
                        .screen()
                        .cursor_y()
                        - cy),
                    0,
                    b"The default is: ",
                    |out| out.bytes(&default_cmd),
                );
            }
        }
    }
}

pub(super) fn window_customize_set_command_callback(
    core: &CoreState,
    client: Option<ClientKey>,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let Some(state) = window_customize_item_state(core, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(binding) = item.binding(core) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    match CmdList::parse(core, input, None) {
        Err(error) => {
            let error = capitalized_message(&error);
            status_message_plain(core, client, |message| message.bytes(&error));
            PromptResult::PROMPT_CLOSE
        }
        Ok(list) => {
            window_customize_set_commands(core, &binding, list);
            snapshot
                .tree
                .rebuild(core);
            snapshot
                .tree
                .draw(core);
            snapshot
                .tree
                .mark_redraw(core);
            PromptResult::PROMPT_CLOSE
        }
    }
}
pub(super) fn window_customize_set_note_callback(
    core: &CoreState,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let Some(state) = window_customize_item_state(core, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(binding) = item.binding(core) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let tree = state
        .borrow()
        .tree
        .clone();
    window_customize_set_note(core, &binding, Some(input));
    tree.rebuild(core);
    tree.draw(core);
    tree.mark_redraw(core);
    PromptResult::PROMPT_CLOSE
}
pub(super) fn window_customize_set_key(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) {
    let Some(binding) = item.binding(core) else {
        return;
    };
    let key = binding.key();
    let selected_name = data
        .tree
        .current_name();
    if selected_name == b"Repeat" {
        window_customize_set_repeat(core, &binding, !binding.repeat());
    } else if selected_name == b"Command" {
        let key_name = key.name(core.utf8(), false);
        let prompt = build_c_string(|out| {
            out.bytes(b"(");
            out.bytes(&key_name);
            out.bytes(b") ");
        });
        let value = binding
            .command_list()
            .print(CmdListPrint::empty());
        let mut new_item = CustomizeItem::new(
            data.weak
                .clone(),
        );
        new_item.r#type = CustomizeItemKind::Key;
        new_item.scope = item.scope;
        new_item.table = item
            .table
            .clone();
        new_item.key = key;
        let new_item = Rc::new(new_item);
        data.tree
            .set_prompt(
                core,
                client,
                TreePromptSpec {
                    message: prompt.to_bytes(),
                    input: &value,
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                    flags: PromptFlags::NO_FORMAT,
                },
                Box::new(move |context, _tree, c, s, key| {
                    window_customize_prompt_callback(
                        context.core(),
                        CustomizePromptAction::SetCommand,
                        &new_item,
                        c,
                        s,
                        key,
                    )
                }),
            );
    } else if selected_name == b"Note" {
        let key_name = key.name(core.utf8(), false);
        let prompt = build_c_string(|out| {
            out.bytes(b"(");
            out.bytes(&key_name);
            out.bytes(b") ");
        });
        let mut new_item = CustomizeItem::new(
            data.weak
                .clone(),
        );
        new_item.r#type = CustomizeItemKind::Key;
        new_item.scope = item.scope;
        new_item.table = item
            .table
            .clone();
        new_item.key = key;
        let new_item = Rc::new(new_item);
        let note = match binding.note() {
            Some(note) => note,
            None => b"".as_bstr(),
        };
        data.tree
            .set_prompt(
                core,
                client,
                TreePromptSpec {
                    message: prompt.to_bytes(),
                    input: note,
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                    flags: PromptFlags::NO_FORMAT,
                },
                Box::new(move |context, _tree, c, s, key| {
                    window_customize_prompt_callback(
                        context.core(),
                        CustomizePromptAction::SetNote,
                        &new_item,
                        c,
                        s,
                        key,
                    )
                }),
            );
    }
}
pub(super) fn window_customize_add_key_callback(
    core: &CoreState,
    client: Option<ClientKey>,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let Some(state) = window_customize_item_state(core, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let snapshot = state
        .borrow()
        .callback_snapshot();
    let keylen = match input
        .iter()
        .position(|byte| matches!(byte, b' ' | b'\t'))
    {
        Some(keylen) => keylen,
        None => input.len(),
    };
    if keylen == 0 || keylen == input.len() {
        let error = Error::from(UiError::ModeKeyBindingIncomplete);
        status_message_plain(core, client, |message| message.bytes(&error.message()));
        return PromptResult::PROMPT_CLOSE;
    }
    let mut command = &input[keylen..];
    while matches!(command.first(), Some(b' ' | b'\t')) {
        command = &command[1..];
    }
    if command.is_empty() {
        let error = Error::from(UiError::ModeKeyBindingIncomplete);
        status_message_plain(core, client, |message| message.bytes(&error.message()));
        return PromptResult::PROMPT_CLOSE;
    }
    let key_name = &input[..keylen];
    let key = match Key::from_name(core.utf8(), key_name) {
        Some(key) => key,
        None => Key::UNKNOWN,
    };
    if key == Key::NONE || key == Key::UNKNOWN {
        let error = Error::from(KernelError::KeyUnknown {
            name: BString::from(key_name),
        });
        let message = capitalized_message(&error);
        status_message_plain(core, client, |output| output.bytes(&message));
        return PromptResult::PROMPT_CLOSE;
    }
    match CmdList::parse(core, command, None) {
        Err(error) => {
            let error = capitalized_message(&error);
            status_message_plain(core, client, |message| message.bytes(&error));
            PromptResult::PROMPT_CLOSE
        }
        Ok(list) => {
            core.key_bindings()
                .add(core.utf8(), &item.table, key, None, false, Some(list));
            snapshot
                .tree
                .rebuild(core);
            snapshot
                .tree
                .draw(core);
            snapshot
                .tree
                .mark_redraw(core);
            PromptResult::PROMPT_CLOSE
        }
    }
}
pub(super) fn window_customize_add_key(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    table: &[u8],
) {
    let mut prompt = Vec::with_capacity(table.len() + 13);
    prompt.extend_from_slice(b"New key in ");
    prompt.extend_from_slice(table);
    prompt.extend_from_slice(b": ");
    let mut new_item = CustomizeItem::new(
        data.weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::Key;
    new_item.scope = CustomizeScope::Key;
    new_item.table = BString::from(table);
    let new_item = Rc::new(new_item);
    data.tree
        .set_prompt(
            core,
            client,
            TreePromptSpec {
                message: &prompt,
                input: b"",
                kind: PromptKind::PROMPT_TYPE_COMMAND,
                flags: PromptFlags::NO_FORMAT,
            },
            Box::new(move |context, _tree, c, s, key| {
                window_customize_prompt_callback(
                    context.core(),
                    CustomizePromptAction::AddKey,
                    &new_item,
                    c,
                    s,
                    key,
                )
            }),
        );
}
#[cfg(test)]
mod tests {
    use super::*;

    mod editing {
        use super::*;

        /// Given a row without a live binding, when edited, then neither command nor note edits create a binding.
        #[test]
        fn missing_bindings_reject_edits() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let item = CustomizeItem::new(Weak::new());
            // When / Then
            assert!(
                item.binding(&core)
                    .is_none()
            );
            assert!(!window_customize_set_command_value(&core, &item, b"display-message test"));
            assert!(!window_customize_set_note_value(&core, &item, b"note-\xff"));
            assert!(
                item.binding(&core)
                    .is_none()
            );
        }
    }

    mod tags {
        use super::*;

        /// Given a table and key, when tags are assigned, then child kinds share the same stable base.
        #[test]
        fn child_kinds_only_change_the_low_two_bits() {
            // Given
            let table = b"table-\xff";
            let key = Key::from_char('x');
            let base = key_tag(table, Some(key), CustomizeKeyPart::Binding);
            for (part, value) in [
                (CustomizeKeyPart::Binding, 0),
                (CustomizeKeyPart::Command, 1),
                (CustomizeKeyPart::Note, 2),
                (CustomizeKeyPart::Repeat, 3),
            ] {
                // When
                let tag = key_tag(table, Some(key), part);
                // Then
                assert_eq!(tag, base + value, "part {part:?}");
                assert_eq!(tag >> 62, 0, "key tags must not collide with option tags");
            }
        }
    }
}

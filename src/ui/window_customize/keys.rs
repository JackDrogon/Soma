use super::*;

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

pub(super) fn window_customize_binding(core: &CoreState, item: &CustomizeItem) -> Option<KeyBinding> {
    KeyTableRef::lookup(core, &item.table, false)?
        .table()
        .binding_cloned(item.key)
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
    let Some(binding) = window_customize_binding(core, item) else {
        return false;
    };
    match CmdList::parse(core, value, None) {
        Err(_) => return false,
        Ok(list) => window_customize_set_commands(core, &binding, list),
    }
    true
}
pub(super) fn window_customize_set_note_value(core: &CoreState, item: &CustomizeItem, value: &[u8]) -> bool {
    let Some(binding) = window_customize_binding(core, item) else {
        return false;
    };
    let note = if value.is_empty() { None } else { Some(value) };
    window_customize_set_note(core, &binding, note);
    true
}
pub(super) fn window_customize_key_is_changed(table: &KeyTable, binding: &KeyBinding) -> bool {
    let Some(default_binding) = table.default_binding_cloned(binding.key()) else {
        return true;
    };
    binding.repeat() != default_binding.repeat()
        || binding.note() != default_binding.note()
        || binding
            .command_list()
            .print(0)
            != default_binding
                .command_list()
                .print(0)
}
// Stable across rebind: table name and key, not the binding allocation. Bit 60
// stays clear of option tags (bits 62-63); the low two bits carry `kind`.
pub(super) fn window_customize_key_tag(table: &[u8], key: Option<Key>, kind: u32) -> u64 {
    let mut hasher = DefaultHasher::new();
    (table, key.map(u64::from)).hash(&mut hasher);
    0x1000_0000_0000_0000 | (hasher.finish() & 0x0fff_ffff_ffff_fffc) | u64::from(kind)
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
            .add(None, TreeItem::None, window_customize_key_tag(kt.name(), None, 0), &title, None, 0 as i32);
        self.mode
            .tree
            .disable_tag(top);
        let mut tree = FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, 0, 0);
        tree.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
        tree.add(b"is_option", |message| message.bytes(b"0"));
        tree.add(b"is_key", |message| message.bytes(b"1"));
        tree.add(b"is_environment", |message| message.bytes(b"0"));
        for binding in kt.bindings() {
            if self
                .mode
                .presentation
                .hides_defaults()
                && !window_customize_key_is_changed(kt, &binding)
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
                &self
                    .mode
                    .presentation
                    .format(),
            );
            let tag = window_customize_key_tag(kt.name(), Some(binding.key()), 0);
            let child = self
                .mode
                .tree
                .add(Some(top), TreeItem::Customize(Rc::clone(&item)), tag, &expanded, None, 0);
            let command = binding
                .command_list()
                .print(0);
            let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
            text.extend_from_slice(&command);
            // kind 0 clears the low bits, so +1/+2/+3 are the child tags.
            let node = self
                .mode
                .tree
                .add(Some(child), TreeItem::Customize(Rc::clone(&item)), tag + 1, b"Command", Some(&text), -1);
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
                .add(Some(child), TreeItem::Customize(Rc::clone(&item)), tag + 2, b"Note", Some(&text), -1);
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
                .add(Some(child), TreeItem::Customize(item), tag + 3, b"Repeat", Some(&text), -1);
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
            && count == 0 as u32
        {
            self.mode
                .tree
                .remove(top);
        }
    }
}
impl CustomizeKeyDraw<'_> {
    pub(super) fn draw_key(&self, ctx: &mut ScreenWriter<'_>, sx: u32, sy: u32) {
        let cx = ctx
            .screen
            .cursor_x;
        let cy = ctx
            .screen
            .cursor_y;
        let Some(binding) = window_customize_binding(ctx.core(), self.item) else {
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
        if !ctx.write_text(cx, sx, sy, false, &grid_default_cell, |out| {
            out.bytes(note);
            out.bytes(period);
        }) {
            return;
        }
        ctx.cursor_move(
            Some(cx),
            Some(
                ctx.screen
                    .cursor_y
                    + 1,
            ),
            false,
        );
        if ctx
            .screen
            .cursor_y
            >= cy + sy - 1
        {
            return;
        }
        if !ctx.write_text(
            cx,
            sx,
            sy - (ctx
                .screen
                .cursor_y
                - cy),
            false,
            &grid_default_cell,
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
                .screen
                .cursor_y
                - cy),
            0 as i32,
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
                ctx.screen
                    .cursor_y
                    + 1,
            ),
            false,
        );
        if ctx
            .screen
            .cursor_y
            >= cy + sy - 1
        {
            return;
        }
        let cmd = binding
            .command_list()
            .print(0);
        if window_customize_write_value(
            ctx,
            cx,
            sx,
            sy - (ctx
                .screen
                .cursor_y
                - cy),
            0 as i32,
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
                .print(0);
            if cmd != default_cmd
                && window_customize_write_value(
                    ctx,
                    cx,
                    sx,
                    sy - (ctx
                        .screen
                        .cursor_y
                        - cy),
                    0 as i32,
                    b"The default is: ",
                    |out| out.bytes(&default_cmd),
                ) == 0
            {
                return;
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
    let Some(binding) = window_customize_binding(core, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    match CmdList::parse(core, input, None) {
        Err(error) => {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                first.make_ascii_uppercase();
            }
            status_message_set(core, client, -1, 1, 0, 0, |message| message.bytes(&error));
            return PromptResult::PROMPT_CLOSE;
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
    let Some(binding) = window_customize_binding(core, item) else {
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
    let Some(binding) = window_customize_binding(core, item) else {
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
        let prompt = build_c_string_or_fatal(|out| {
            out.bytes(b"(");
            out.bytes(&key_name);
            out.bytes(b") ");
        });
        let value = binding
            .command_list()
            .print(0);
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
                prompt.to_bytes(),
                &value,
                PromptKind::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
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
        let prompt = build_c_string_or_fatal(|out| {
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
                prompt.to_bytes(),
                note,
                PromptKind::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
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
        status_message_set(core, client, -1, 1, 0, 0, |message| {
            message.bytes(b"Key binding must be key command")
        });
        return PromptResult::PROMPT_CLOSE;
    }
    let mut command = &input[keylen..];
    while matches!(command.first(), Some(b' ' | b'\t')) {
        command = &command[1..];
    }
    if command.is_empty() {
        status_message_set(core, client, -1, 1, 0, 0, |message| {
            message.bytes(b"Key binding must be key command")
        });
        return PromptResult::PROMPT_CLOSE;
    }
    let key_name = &input[..keylen];
    let key = match Key::from_name(core.utf8(), key_name) {
        Some(key) => key,
        None => Key::UNKNOWN,
    };
    if key == Key::NONE || key == Key::UNKNOWN {
        status_message_set(core, client, -1, 1, 0, 0, |message| {
            message.bytes(b"Unknown key: ");
            message.bytes(key_name);
        });
        return PromptResult::PROMPT_CLOSE;
    }
    match CmdList::parse(core, command, None) {
        Err(error) => {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                first.make_ascii_uppercase();
            }
            status_message_set(core, client, -1, 1, 0, 0, |message| message.bytes(&error));
            return PromptResult::PROMPT_CLOSE;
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
            &prompt,
            b"",
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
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
pub(super) fn window_customize_unset_key(core: &CoreState, data: &CustomizeModeState, item: &CustomizeItem) {
    let Some(binding) = window_customize_binding(core, item) else {
        return;
    };
    if (*data)
        .tree
        .current_item()
        .customize()
        .as_ref()
        .is_some_and(|current| ptr::eq(current.as_ref(), item))
    {
        (*data)
            .tree
            .up(false);
    }
    core.key_bindings()
        .remove_binding(core.utf8(), binding.table_name(), binding.key());
}
pub(super) fn window_customize_reset_key(core: &CoreState, data: &CustomizeModeState, item: &CustomizeItem) {
    let Some(binding) = window_customize_binding(core, item) else {
        return;
    };
    let default_binding = KeyTableRef::lookup(core, binding.table_name(), false).and_then(|table| {
        table
            .table()
            .default_binding_cloned(binding.key())
    });
    if default_binding
        .as_ref()
        .is_some_and(|default_binding| Rc::ptr_eq(binding.command_list(), default_binding.command_list()))
    {
        return;
    }
    if default_binding.is_none()
        && (*data)
            .tree
            .current_item()
            .customize()
            .as_ref()
            .is_some_and(|current| ptr::eq(current.as_ref(), item))
    {
        (*data)
            .tree
            .up(false);
    }
    core.key_bindings()
        .reset_binding(core.utf8(), binding.table_name(), binding.key());
}

#[cfg(test)]
mod tests {
    use super::*;

    mod tags {
        use super::*;

        /// Given a table and key, when tags are assigned, then child kinds share the same stable base.
        #[test]
        fn child_kinds_only_change_the_low_two_bits() {
            // Given
            let table = b"table-\xff";
            let key = Key::from_char('x');
            let base = window_customize_key_tag(table, Some(key), 0);
            for kind in 0..4 {
                // When
                let tag = window_customize_key_tag(table, Some(key), kind);
                // Then
                assert_eq!(tag, base + u64::from(kind), "kind {kind}");
                assert_eq!(tag >> 62, 0, "key tags must not collide with option tags");
            }
        }
    }
}

use super::*;

#[derive(Clone, Copy)]
pub(super) enum CustomizePromptAction {
    SetEnvironment,
    AddOption,
    AddEnvironment,
    SetOption,
    SetArrayKey,
    SetCommand,
    SetNote,
    AddKey,
}

pub(super) fn window_customize_prompt_callback(
    core: &CoreState,
    action: CustomizePromptAction,
    item: &Rc<CustomizeItem>,
    client_key: Option<ClientKey>,
    input: Option<&[u8]>,
    _key: PromptKeyResult,
) -> PromptResult {
    let Some(input) = input else {
        return PromptResult::PROMPT_CLOSE;
    };
    match action {
        CustomizePromptAction::SetEnvironment => window_customize_set_environment_callback(core, item, input),
        CustomizePromptAction::AddOption => window_customize_add_option_callback(core, client_key, item, input),
        CustomizePromptAction::AddEnvironment => {
            window_customize_add_environment_callback(core, client_key, item, input)
        }
        CustomizePromptAction::SetOption => window_customize_set_option_callback(core, client_key, item, input),
        CustomizePromptAction::SetArrayKey => {
            window_customize_set_array_key_callback(core, client_key, item, input)
        }
        CustomizePromptAction::SetCommand => {
            window_customize_set_command_callback(core, client_key, item, input)
        }
        CustomizePromptAction::SetNote => window_customize_set_note_callback(core, item, input),
        CustomizePromptAction::AddKey => window_customize_add_key_callback(core, client_key, item, input),
    }
}

pub(super) fn window_customize_change_each(core: &CoreState, data: &CustomizeModeState, item: &CustomizeItem) {
    let r#type = item.r#type;
    match data.change {
        CustomizeChange::Unset => {
            if r#type == CustomizeItemKind::Key {
                window_customize_unset_key(core, data, item);
            } else if r#type == CustomizeItemKind::Environment {
                window_customize_unset_environment(core, data, item);
            } else {
                window_customize_unset_option(core, data, item);
            }
        }
        CustomizeChange::Reset => {
            if r#type == CustomizeItemKind::Key {
                window_customize_reset_key(core, data, item);
            } else if r#type == CustomizeItemKind::Option {
                window_customize_reset_option(core, data, item);
            }
        }
    }
    if r#type == CustomizeItemKind::Option {
        window_customize_push_option_changes(core, &item.name);
    }
}

pub(super) fn window_customize_push_option_changes(core: &CoreState, name: &[u8]) {
    OptionChanges::new(core).push(name);
}
pub(super) fn window_customize_change_current_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    input: &[u8],
) -> PromptResult {
    let core = context.core();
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
    window_customize_change_each(core, &snapshot, &item);
    tree.rebuild(core);
    tree.draw(core);
    tree.mark_redraw(core);
    PromptResult::PROMPT_CLOSE
}
pub(super) fn window_customize_change_tagged_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    input: &[u8],
) -> PromptResult {
    let core = context.core();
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
                window_customize_change_each(core, &snapshot, &item);
            }
        },
        false,
    );
    tree.rebuild(core);
    tree.draw(core);
    tree.mark_redraw(core);
    PromptResult::PROMPT_CLOSE
}
pub(super) fn window_customize_add_current(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
) -> i32 {
    let mut target = FindState::default();
    let name = data
        .tree
        .current_name();
    let mode_target = &data.fs;
    if mode_target.is_valid(core) {
        cmd_find_copy_state(&mut target, mode_target);
    } else {
        target.fill_from_pane(
            core,
            data.pane
                .key()
                .expect("customize mode pane"),
            FindFlags::empty(),
        );
    }
    if name == b"Server Options" {
        window_customize_add_option(
            core,
            client,
            data,
            CustomizeScope::Server,
            CustomizeOwner::new(CustomizeOwnerName::Server),
            CustomizeOptionKind::Options,
        );
        return 1 as i32;
    }
    if name == b"Session Options" {
        window_customize_add_option(
            core,
            client,
            data,
            CustomizeScope::Session,
            window_customize_owner(CustomizeScope::Session, &target),
            CustomizeOptionKind::Options,
        );
        return 1 as i32;
    }
    if name == b"Window & Pane Options" {
        window_customize_add_option(
            core,
            client,
            data,
            CustomizeScope::Pane,
            window_customize_owner(CustomizeScope::Pane, &target),
            CustomizeOptionKind::Options,
        );
        return 1 as i32;
    }
    if name == b"Session Hooks" {
        window_customize_add_option(
            core,
            client,
            data,
            CustomizeScope::Session,
            window_customize_owner(CustomizeScope::Session, &target),
            CustomizeOptionKind::Hooks,
        );
        return 1 as i32;
    }
    if name == b"Window & Pane Hooks" {
        window_customize_add_option(
            core,
            client,
            data,
            CustomizeScope::Pane,
            window_customize_owner(CustomizeScope::Pane, &target),
            CustomizeOptionKind::Hooks,
        );
        return 1 as i32;
    }
    if name == b"Global Environment" {
        window_customize_add_environment(
            core,
            client,
            data,
            CustomizeScope::GlobalEnvironment,
            CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment),
        );
        return 1 as i32;
    }
    if name == b"Session Environment" {
        window_customize_add_environment(
            core,
            client,
            data,
            CustomizeScope::SessionEnvironment,
            window_customize_owner(CustomizeScope::SessionEnvironment, &target),
        );
        return 1 as i32;
    }
    if let Some(table) = name.strip_prefix(b"Key Table - ") {
        window_customize_add_key(core, client, data, table);
        return 1 as i32;
    }
    return 0 as i32;
}
pub(super) fn window_customize_confirm(
    context: &ModeCtx<'_>,
    client: Option<ClientKey>,
    prompt: &[u8],
    change: CustomizeChange,
    tagged: bool,
) {
    let state = context.state::<CustomizeModeState>();
    let (tree, prompt_flags) = {
        let mut data = state.borrow_mut();
        data.change = change;
        (
            data.tree
                .clone(),
            data.prompt_flags,
        )
    };
    tree.set_prompt(
        context.core(),
        client,
        prompt,
        b"",
        PromptKind::PROMPT_TYPE_COMMAND,
        PROMPT_SINGLE | PROMPT_NOFORMAT | prompt_flags,
        Box::new(move |context, tree, _client, text, _key| {
            let text = text.unwrap_or_default();
            if tagged {
                window_customize_change_tagged_callback(context, tree, text)
            } else {
                window_customize_change_current_callback(context, tree, text)
            }
        }),
    );
}
pub(super) fn window_customize_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let core = context.core();
    let mut key = arguments.key;
    let state = context.state::<CustomizeModeState>();
    let (tree, editor_active) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .is_some(),
        )
    };
    let mut finished = false;
    if editor_active {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = true;
        }
    } else {
        finished = tree.handle_key(core, arguments.client, &mut key, arguments.mouse, None, None);
        let item = tree
            .current_item()
            .customize();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        match u64::from(key) {
            101 => {
                window_customize_start_edit(context, arguments.client, item.as_deref());
            }
            97 => {
                if let Some(item) = item.as_deref()
                    && item.r#type == CustomizeItemKind::Option
                {
                    window_customize_set_array_key(core, arguments.client, &snapshot, item);
                }
            }
            13 | 115 => {
                if let Some(item) = item.as_deref() {
                    if item.r#type == CustomizeItemKind::Key {
                        window_customize_set_key(core, arguments.client, &snapshot, item);
                    } else if item.r#type == CustomizeItemKind::Environment {
                        window_customize_set_environment(core, arguments.client, &snapshot, item, 0);
                    } else {
                        window_customize_set_option(core, arguments.client, &snapshot, item, 0, 1);
                        window_customize_push_option_changes(core, &item.name);
                    }
                    tree.rebuild(core);
                } else if window_customize_add_current(core, arguments.client, &snapshot) != 0 {
                    tree.rebuild(core);
                }
            }
            119 => {
                if let Some(item) = item.as_deref()
                    && item.r#type == CustomizeItemKind::Option
                {
                    window_customize_set_option(core, arguments.client, &snapshot, item, 0, 0);
                    window_customize_push_option_changes(core, &item.name);
                    tree.rebuild(core);
                }
            }
            83 | 87 => {
                if let Some(item) = item.as_deref()
                    && item.r#type != CustomizeItemKind::Key
                {
                    if item.r#type == CustomizeItemKind::Environment {
                        window_customize_set_environment(core, arguments.client, &snapshot, item, 1);
                    } else {
                        window_customize_set_option(core, arguments.client, &snapshot, item, 1, 0);
                        window_customize_push_option_changes(core, &item.name);
                    }
                    tree.rebuild(core);
                }
            }
            100 => {
                if let Some(item) = item.as_deref()
                    && item.r#type != CustomizeItemKind::Environment
                    && !(item.r#type == CustomizeItemKind::Option
                        && item
                            .array_key
                            .is_some())
                {
                    let prompt = build_c_string_or_fatal(|out| {
                        out.bytes(b"Reset ");
                        out.bytes(&item.name);
                        out.bytes(b" to default? ");
                    });
                    window_customize_confirm(
                        context,
                        arguments.client,
                        prompt.to_bytes(),
                        CustomizeChange::Reset,
                        false,
                    );
                }
            }
            68 => {
                let tagged = tree.tagged_count();
                if tagged != 0 {
                    window_customize_confirm(
                        context,
                        arguments.client,
                        format!("Reset {tagged} tagged to default? ").as_bytes(),
                        CustomizeChange::Reset,
                        true,
                    );
                }
            }
            117 => {
                if let Some(item) = item.as_deref() {
                    if let Some(array_key) = item
                        .array_key
                        .as_deref()
                    {
                        let prompt = build_c_string_or_fatal(|out| {
                            out.bytes(b"Unset ");
                            out.bytes(&item.name);
                            out.bytes(b"[");
                            out.bytes(array_key);
                            out.bytes(b"]? ");
                        });
                        window_customize_confirm(
                            context,
                            arguments.client,
                            prompt.to_bytes(),
                            CustomizeChange::Unset,
                            false,
                        );
                    } else {
                        let prompt = build_c_string_or_fatal(|out| {
                            out.bytes(b"Unset ");
                            out.bytes(&item.name);
                            out.bytes(b"? ");
                        });
                        window_customize_confirm(
                            context,
                            arguments.client,
                            prompt.to_bytes(),
                            CustomizeChange::Unset,
                            false,
                        );
                    }
                }
            }
            85 => {
                let tagged = tree.tagged_count();
                if tagged != 0 {
                    window_customize_confirm(
                        context,
                        arguments.client,
                        format!("Unset {tagged} tagged? ").as_bytes(),
                        CustomizeChange::Unset,
                        true,
                    );
                }
            }
            72 => {
                state
                    .borrow_mut()
                    .presentation
                    .toggle_global();
                tree.rebuild(core);
            }
            67 => {
                state
                    .borrow_mut()
                    .presentation
                    .toggle_defaults();
                tree.rebuild(core);
            }
            _ => {}
        }
    }
    if finished {
        window_pane_reset_mode(core, context.pane_key());
    } else {
        tree.draw(core);
        window_customize_draw_waiting(context);
        tree.mark_redraw(core);
    };
}

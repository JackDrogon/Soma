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
    snapshot.change_item(core, &item);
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
                snapshot.change_item(core, &item);
            }
        },
        false,
    );
    tree.rebuild(core);
    tree.draw(core);
    tree.mark_redraw(core);
    PromptResult::PROMPT_CLOSE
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
        TreePromptSpec {
            message: prompt,
            input: b"",
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::SINGLE | PromptFlags::NO_FORMAT | prompt_flags,
        },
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
                        OptionChanges::new(core).push(&item.name);
                    }
                    tree.rebuild(core);
                } else if snapshot.add_current(core, arguments.client) {
                    tree.rebuild(core);
                }
            }
            119 => {
                if let Some(item) = item.as_deref()
                    && item.r#type == CustomizeItemKind::Option
                {
                    window_customize_set_option(core, arguments.client, &snapshot, item, 0, 0);
                    OptionChanges::new(core).push(&item.name);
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
                        OptionChanges::new(core).push(&item.name);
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
                    let prompt = build_c_string(|out| {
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
                        let prompt = build_c_string(|out| {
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
                        let prompt = build_c_string(|out| {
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
        core.modes()
            .reset_pane(context.pane_key());
    } else {
        tree.draw(core);
        window_customize_draw_waiting(context);
        tree.mark_redraw(core);
    };
}

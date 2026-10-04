use super::*;
use crate::error::{Error, Message, UiError};

/// Environment rows and their preview share the same owner revalidation rules.
pub(super) struct CustomizeEnvironment<'a> {
    core: &'a CoreState,
    mode: &'a CustomizeModeState,
}

impl<'a> CustomizeEnvironment<'a> {
    pub(super) fn new(core: &'a CoreState, mode: &'a CustomizeModeState) -> Self {
        Self {
            core,
            mode,
        }
    }
}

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
impl CustomizeEnvironment<'_> {
    pub(super) fn build_environment(
        &self,
        title: &[u8],
        tag: u64,
        (scope, owner): CustomizeScopeOwner,
        tree: &mut FormatTree,
        filter: Option<&BStr>,
        target: &FindState,
    ) {
        if self
            .mode
            .presentation
            .hides_defaults()
        {
            return;
        }
        let entries = owner.with_environment(self.core, |environment| {
            environment
                .entries()
                .map(|entry| {
                    (
                        entry
                            .name()
                            .to_owned(),
                        entry.value(),
                        entry.is_hidden(),
                        (2_u64 << 62)
                            | entry
                                .name()
                                .as_ptr()
                                .expose_provenance() as u64,
                    )
                })
                .collect::<Vec<_>>()
        });
        let top = self
            .mode
            .tree
            .add(None, TreeItem::None, tag, title, None, false);
        self.mode
            .tree
            .disable_tag(top);
        let global = (scope == CustomizeScope::GlobalEnvironment) as i32;
        tree.add(b"is_option", |message| message.bytes(b"0"));
        tree.add(b"is_key", |message| message.bytes(b"0"));
        tree.add(b"is_environment", |message| message.bytes(b"1"));
        tree.add(b"environment_is_global", |message| write!(message, "{global}"));
        let scope_text = window_customize_scope_text(self.core, scope, target);
        tree.add(b"environment_scope", |message| message.bytes(&scope_text));
        for (name, value, hidden, item_tag) in entries {
            tree.add(b"environment_name", |message| message.bytes(&name));
            tree.add(b"environment_hidden", |message| write!(message, "{}", hidden as i32));
            tree.add(b"environment_removed", |message| write!(message, "{}", value.is_none() as i32));
            let value_bytes: &[u8] = match &value {
                Some(value) => value,
                None => b"",
            };
            tree.add(b"environment_value", |message| message.bytes(value_bytes));
            if let Some(filter) = filter {
                let expanded = tree.expand(filter);
                if !format_true(&expanded) {
                    continue;
                }
            }
            let mut item = self
                .mode
                .new_item();
            item.r#type = CustomizeItemKind::Environment;
            item.scope = scope;
            item.owner = owner;
            item.environ_hidden = hidden;
            item.name = name.clone();
            let display_name = if value.is_none() {
                let mut display_name = Vec::with_capacity(name.len() + 1);
                display_name.push(b'-');
                display_name.extend_from_slice(&name);
                BString::from(display_name)
            } else {
                name
            };
            let text = value.map(|_| {
                tree.expand(
                    self.mode
                        .presentation
                        .format(),
                )
            });
            self.mode
                .tree
                .add(
                    Some(top),
                    TreeItem::Customize(Rc::from(item)),
                    item_tag,
                    &display_name,
                    text.as_ref()
                        .map(|value| value.as_ref() as &[u8]),
                    false,
                );
        }
    }
}
pub(super) fn window_customize_write_environment_value(
    ctx: &mut ScreenWriter<'_>,
    cx: u32,
    sx: u32,
    sy: u32,
    value: Option<BString>,
    value_label: &[u8],
    removed: &[u8],
) -> bool {
    match value {
        Some(value) => {
            window_customize_write_value(ctx, cx, sx, sy, 0, value_label, |out| out.bytes(&value)) != 0
        }
        None => ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| out.bytes(removed)),
    }
}

impl CustomizeEnvironment<'_> {
    pub(super) fn draw_environment(&self, item: &CustomizeItem, ctx: &mut ScreenWriter<'_>, sx: u32, sy: u32) {
        let cursor = ctx
            .screen()
            .cursor();
        let (cx, cy) = (cursor.x, cursor.y);
        let mut target = FindState::default();
        if self
            .mode
            .check_item(self.core, item, Some(&mut target))
            == 0
        {
            return;
        }
        let name = item
            .name
            .as_slice();
        let entry = item
            .owner
            .with_environment(self.core, |environment| {
                environment
                    .find(name)
                    .map(|entry| (entry.is_hidden(), entry.value()))
            });
        let Some((hidden, value)) = entry else {
            return;
        };
        let scope = if item.scope == CustomizeScope::GlobalEnvironment {
            b"global".as_slice()
        } else {
            b"session".as_slice()
        };
        if !ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| {
            out.bytes(b"This is a ");
            out.bytes(scope);
            out.bytes(b" environment variable.");
        }) {
            return;
        }
        if hidden
            && !ctx.write_text(
                cx,
                sx,
                sy - (ctx
                    .screen()
                    .cursor_y()
                    - cy),
                false,
                &GRID_DEFAULT_CELL,
                |out| out.bytes(b"This variable is hidden."),
            )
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
        if !window_customize_write_environment_value(
            ctx,
            cx,
            sx,
            sy - (ctx
                .screen()
                .cursor_y()
                - cy),
            value,
            b"Variable value: ",
            b"Variable is removed.",
        ) {
            return;
        }
        if item.scope != CustomizeScope::SessionEnvironment {
            return;
        }
        let global_owner = CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment);
        let parent = global_owner.with_environment(self.core, |environment| {
            environment
                .find(name)
                .map(|entry| entry.value())
        });
        let Some(parent_value) = parent else {
            return;
        };
        window_customize_write_environment_value(
            ctx,
            cx,
            sx,
            sy - (ctx
                .screen()
                .cursor_y()
                - cy),
            parent_value,
            b"Global value: ",
            b"Global variable is removed.",
        );
    }
}
pub(super) fn window_customize_set_environment_callback(
    core: &CoreState,
    item: &CustomizeItem,
    input: &[u8],
) -> PromptResult {
    let Some(state) = window_customize_item_state(core, item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if snapshot.check_item(core, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name = item
        .name
        .as_slice();
    let hidden = item.environ_hidden;
    item.owner
        .with_environment_mut(core, |environment| {
            window_customize_set_environment_value(environment, name, hidden, input);
        });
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
pub(super) fn window_customize_set_environment(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
    global: i32,
) {
    let mut target = FindState::default();
    if data.check_item(core, item, Some(&mut target)) == 0 {
        return;
    }
    let item_name = item
        .name
        .as_slice();
    let entry = item
        .owner
        .with_environment(core, |environment| {
            environment
                .find(item_name)
                .map(|entry| (entry.is_hidden(), entry.value()))
        });
    let Some((hidden, input)) = entry else {
        return;
    };
    let (scope, owner) = if global != 0 {
        (CustomizeScope::GlobalEnvironment, CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment))
    } else {
        (item.scope, item.owner)
    };
    let text = window_customize_scope_text(core, scope, &target);
    let space: &[u8] = if !text.is_empty() {
        b", for "
    } else if scope == CustomizeScope::GlobalEnvironment {
        b", global"
    } else {
        b""
    };
    let prompt = build_c_string(|out| {
        out.bytes(b"(");
        out.bytes(&item.name);
        out.bytes(space);
        out.bytes(&text);
        out.bytes(b") ");
    });
    let mut new_item = CustomizeItem::new(
        data.weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::Environment;
    new_item.scope = scope;
    new_item.owner = owner;
    new_item.environ_hidden = hidden;
    new_item.name = item
        .name
        .clone();
    let new_item = Rc::new(new_item);
    let input = input.unwrap_or_default();
    data.tree
        .set_prompt(
            core,
            client,
            TreePromptSpec {
                message: prompt.to_bytes(),
                input: &input,
                kind: PromptKind::PROMPT_TYPE_COMMAND,
                flags: PromptFlags::NO_FORMAT,
            },
            Box::new(move |context, _tree, c, s, key| {
                window_customize_prompt_callback(
                    context.core(),
                    CustomizePromptAction::SetEnvironment,
                    &new_item,
                    c,
                    s,
                    key,
                )
            }),
        );
}
pub(super) fn window_customize_add_environment_callback(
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
    if snapshot.check_item(core, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    if let Some(name) = input.strip_prefix(b"-") {
        if name.is_empty() || name.contains(&b'=') {
            let error = Error::from(UiError::ModeEnvironmentRemovalInvalid {
                input: BString::from(input),
            });
            status_message_plain(core, client, |message| message.bytes(&error.message()));
            return PromptResult::PROMPT_CLOSE;
        }
        item.owner
            .with_environment_mut(core, |environment| environment.clear(name));
    } else {
        let separator = match input
            .iter()
            .position(|byte| *byte == b'=')
        {
            Some(separator) if separator != 0 => separator,
            _ => {
                let error = Error::from(UiError::ModeEnvironmentAssignmentInvalid);
                status_message_plain(core, client, |message| message.bytes(&error.message()));
                return PromptResult::PROMPT_CLOSE;
            }
        };
        item.owner
            .with_environment_mut(core, |environment| {
                environment.set(&input[..separator], &input[separator + 1..], false);
            });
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
    PromptResult::PROMPT_CLOSE
}
pub(super) fn window_customize_add_environment(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    scope: CustomizeScope,
    owner: CustomizeOwner,
) {
    let mut new_item = CustomizeItem::new(
        data.weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::Environment;
    new_item.scope = scope;
    new_item.owner = owner;
    let new_item = Rc::new(new_item);
    data.tree
        .set_prompt(
            core,
            client,
            TreePromptSpec {
                message: b"New environment: ",
                input: b"",
                kind: PromptKind::PROMPT_TYPE_COMMAND,
                flags: PromptFlags::NO_FORMAT,
            },
            Box::new(move |context, _tree, c, s, key| {
                window_customize_prompt_callback(
                    context.core(),
                    CustomizePromptAction::AddEnvironment,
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
    use crate::format::{FormatFlags, FormatTag};
    use std::ffi::CStr;

    mod listing {
        use super::*;

        /// Given ordered environment entries including a cleared value, when filtered, then row order and removal labels survive.
        #[test]
        fn filtering_keeps_byte_order_and_cleared_entry_labels() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let owner = CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment);
            owner.with_environment_mut(&core, |environment| {
                environment.set(b"Z", b"last", false);
                environment.set(b"A", b"first", true);
                environment.set(b"M", b"removed", false);
                environment.clear(b"M");
            });
            let tree = crate::ui::mode_tree::test_support::tree();
            let mode = CustomizeModeState {
                pane: ModePane::default(),
                tree: tree.clone(),
                weak: Weak::new(),
                editor: None,
                presentation: CustomizePresentation::new(None),
                prompt_flags: PromptFlags::empty(),
                menu_items: [(b"", Key::NONE); 11],
                fs: FindState::default(),
                change: CustomizeChange::Unset,
            };
            let mut format = FormatTree::new(&core, None, None, FormatTag::None, FormatFlags::empty());
            // When
            CustomizeEnvironment::new(&core, &mode).build_environment(
                b"Environment",
                1,
                (CustomizeScope::GlobalEnvironment, owner),
                &mut format,
                Some(b"#{!=:#{environment_name},Z}".as_bstr()),
                &FindState::default(),
            );
            // Then
            let names = crate::ui::mode_tree::test_support::row_names(&tree);
            assert_eq!(
                names,
                [BString::from("Environment"), BString::from("A"), BString::from("-M")],
                "filtered rows {names:?}"
            );
        }
    }

    mod hidden_flags {
        use super::*;

        /// Given a hidden variable, when edited to empty bytes, then it remains a set hidden entry.
        #[test]
        fn an_empty_value_is_not_a_cleared_entry() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"NAME", b"old", true);
            // When
            let (value, hidden) = edited_entry(&mut environment, c"NAME", false, b"");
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
            let (value, hidden) = edited_entry(&mut environment, c"NAME", false, b"typed");
            // Then
            assert_eq!(value.as_deref(), Some(b"typed".as_slice()), "edited value must be stored");
            assert!(hidden, "live hidden flag must survive");
        }
    }

    fn edited_entry(
        environment: &mut Environment,
        name: &CStr,
        saved_hidden: bool,
        typed: &[u8],
    ) -> (Option<Vec<u8>>, bool) {
        window_customize_set_environment_value(environment, name.to_bytes(), saved_hidden, typed);

        let entry = environment
            .find(name.to_bytes())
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

        let (value, hidden) = edited_entry(&mut environment, c"NAME", false, b"new-\xfe");
        assert_eq!(value.as_deref(), Some(&b"new-\xfe"[..]));
        assert!(hidden);
    }

    #[test]
    fn a_live_entry_outranks_the_stale_flag_saved_on_the_item() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"live", false);

        let (value, hidden) = edited_entry(&mut environment, c"NAME", true, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(!hidden);
    }

    #[test]
    fn a_missing_entry_falls_back_to_the_flag_saved_on_the_item() {
        let mut environment = Environment::default();

        let (value, hidden) = edited_entry(&mut environment, c"NAME", true, b"typed");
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

        let (value, hidden) = edited_entry(&mut environment, c"NAME", saved_hidden, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }

    #[test]
    fn a_cleared_live_entry_keeps_its_flag_when_given_a_value() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"old", true);
        environment.clear(b"NAME");

        let (value, hidden) = edited_entry(&mut environment, c"NAME", false, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }
}

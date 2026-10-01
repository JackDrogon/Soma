use super::*;

/// Option rows are assembled from owned snapshots, with no store borrow across expansion.
pub(super) struct CustomizeOptions<'a> {
    core: &'a CoreState,
    mode: &'a CustomizeModeState,
}

impl<'a> CustomizeOptions<'a> {
    pub(super) fn new(core: &'a CoreState, mode: &'a CustomizeModeState) -> Self {
        Self {
            core,
            mode,
        }
    }
}

pub(super) fn window_customize_get_tag(
    option: &OptionEntry,
    item: Option<&OptionArrayItem>,
    definition: Option<&OptionDef>,
) -> u64 {
    if let Some(item) = item {
        return ptr::from_ref(item).addr() as u64;
    }
    let Some(definition) = definition else {
        return ptr::from_ref(option).addr() as u64;
    };
    let Some(index) = OPTIONS_TABLE
        .iter()
        .position(|candidate| ptr::eq(candidate, definition))
    else {
        unreachable!("option definition is in the schema table");
    };
    (2u64 << 62) | ((index as u64) << 32) | 1
}
/// Stores the edited text `s` as the item's option value and reports whether it
/// was stored; the editor has nowhere to show why not.
pub(super) fn window_customize_store_option(
    core: &CoreState,
    owner: CustomizeOwner,
    name_bytes: &[u8],
    array_key: Option<&[u8]>,
    value: &[u8],
) -> Option<Result<(), OptionError>> {
    let source = window_customize_resolve_owner_option(core, owner, name_bytes, array_key)?;
    let definition = source.definition;
    let is_array = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::ARRAY)
    });
    let kind = definition.map_or(OptionKind::String, |definition| definition.kind);
    let command = if !is_array && kind == OptionKind::Command {
        match CmdList::parse(core, value, None).map_err(OptionError::from) {
            Ok(command) => Some(command),
            Err(error) => return Some(Err(error)),
        }
    } else {
        None
    };
    let prepared_default = definition.and_then(|definition| definition.default_command(core));
    let mut parsed = Box::new(OptionStore::new(None));
    if !is_array && command.is_none() {
        // The scratch tree needs the entry the parse replaces: a schema default, or an empty user option.
        match definition {
            Some(definition) => {
                parsed.set_default(core, definition);
            }
            None => {
                parsed.set_string(name_bytes, b"", false);
            }
        }
        let result = core.with_style_hyperlinks(|links| {
            parsed.set_from_text(core, links, definition, name_bytes, Some(value), false, None)
        });
        if let Err(error) = result {
            return Some(Err(error));
        }
    }
    owner.with_options_mut(core, |options| {
        let option_is_set = options
            .get_only(name_bytes)
            .is_some();
        if !is_array
            && !option_is_set
            && let Some(definition) = source.definition
        {
            options.set_default_prepared(core, definition, prepared_default);
        }
        if !is_array && command.is_none() {
            let parsed_entry = parsed
                .get_only(name_bytes)
                .expect("the scratch option was parsed");
            if kind == OptionKind::String {
                options.set_string(name_bytes, parsed_entry.to_bytes(core.utf8(), None, false), false);
            } else {
                options.set_number(name_bytes, parsed_entry.required_number(name_bytes));
            }
            return Some(Ok(()));
        }
        if let Some(command) = command {
            options.set_command(name_bytes, command);
            return Some(Ok(()));
        }
        let option = options.get_only_mut(name_bytes)?;
        if let Some(key) = array_key {
            return Some(option.array_set(core, key, value, false));
        }
        let mut index = 0;
        while index < INT_MAX as u32
            && option
                .array_item_at(index)
                .is_none()
        {
            index += 1;
        }
        let key = build_c_string_or_fatal(|out| write!(out, "{index}"));
        Some(option.array_set(core, key.as_bytes(), value, false))
    })
}

pub(super) fn window_customize_set_option_value(core: &CoreState, item: &CustomizeItem, value: &[u8]) -> bool {
    let owner = item.owner;
    let result = window_customize_store_option(core, owner, &item.name, item.array_key(), value);
    if !matches!(result, Some(Ok(()))) {
        return false;
    }
    if item.option_type == CustomizeOptionKind::Hooks
        && item
            .name
            .first()
            == Some(&b'@')
    {
        crate::events::Events::new(core).add_hook(&item.name);
    }
    window_customize_push_option_changes(core, &item.name);
    true
}
pub(super) fn window_customize_option_editable(
    core: &CoreState,
    mode: &CustomizeModeState,
    item: &CustomizeItem,
) -> i32 {
    if item.r#type != CustomizeItemKind::Option || mode.check_item(core, item, None) == 0 {
        return 0;
    }
    item.owner
        .with_options(core, |options| {
            let Some(option) = options.get_only(&item.name) else {
                return 0;
            };
            let definition = option.definition();
            match definition {
                Some(definition) if matches!(definition.kind, OptionKind::Flag | OptionKind::Choice) => 0,
                _ => 1,
            }
        })
}
pub(super) fn window_customize_option_is_changed(
    core: &CoreState,
    option: &OptionEntry,
    array_key: Option<&[u8]>,
) -> bool {
    let Some(definition) = option.definition() else {
        return true;
    };
    if option
        .monitor()
        .is_some()
    {
        return true;
    }
    let name = option.name();
    if name.first() == Some(&b'@') {
        if crate::events::Events::new(core).is_hook_event(name) {
            return true;
        }
    }
    if definition
        .flags
        .contains(OptionFlags::ARRAY)
    {
        let mut default_options = Box::new(OptionStore::new(None));
        let defaults = default_options.set_default(core, definition);
        if let Some(array_key) = array_key {
            let item = option.array_item(array_key);
            let default_item = defaults.array_item(array_key);
            if item.is_none() || default_item.is_none() {
                return item.is_some() != default_item.is_some();
            }
        }
        return option.to_bytes(core.utf8(), array_key, false)
            != defaults.to_bytes(core.utf8(), array_key, false);
    }
    option.to_bytes(core.utf8(), None, false) != definition.default_to_string(core.utf8())
}

pub(super) struct CustomizeArraySnapshot {
    pub(super) key: BString,
    pub(super) value: BString,
    pub(super) tag: u64,
    pub(super) changed: bool,
}

pub(super) struct CustomizeOptionSnapshot {
    pub(super) owner: CustomizeOwner,
    pub(super) name: BString,
    pub(super) definition: Option<&'static OptionDef>,
    pub(super) tag: u64,
    pub(super) value: BString,
    pub(super) number: Option<i64>,
    pub(super) changed: bool,
    pub(super) is_monitor: bool,
    pub(super) monitor: Option<BString>,
    pub(super) fire_count: u32,
    pub(super) fire_time: i64,
    pub(super) array: Vec<CustomizeArraySnapshot>,
}

pub(super) fn window_customize_snapshot_option(
    core: &CoreState,
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
    compare_defaults: bool,
) -> Option<CustomizeOptionSnapshot> {
    owner.with_options_mut(core, |options| {
        let entry = options.get_only_mut(name)?;
        let definition = entry.definition();
        let is_array = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::ARRAY)
        });
        let value = if is_array && array_key.is_none() {
            BString::default()
        } else {
            entry.to_bytes(core.utf8(), array_key, false)
        };
        // Only a single colour has a number to preview; `pane-colours` is an array of them.
        let number = definition
            .filter(|definition| definition.kind == OptionKind::Colour && !is_array)
            .map(|_| entry.required_number(name));
        let is_monitor = entry
            .monitor()
            .is_some();
        let (fire_count, fire_time) = if is_monitor {
            (hooks_monitor_get_fire_count(core, entry), hooks_monitor_get_fire_time(core, entry))
        } else {
            (entry.fire_count(), entry.fire_time())
        };
        let monitor = entry
            .monitor()
            .and_then(|monitor| monitor.to_bytes(entry.name()));
        let array_keys: Vec<_> = entry
            .array_items()
            .map(OptionArrayItem::key)
            .collect();
        let mut array = Vec::with_capacity(array_keys.len());
        for key in array_keys {
            let item = entry.array_item(&key);
            let key_string = build_c_string_or_fatal(|output| output.bytes(&key));
            array.push(CustomizeArraySnapshot {
                value: entry.to_bytes(core.utf8(), Some(key_string.to_bytes()), false),
                changed: !compare_defaults || window_customize_option_is_changed(core, entry, Some(&key)),
                tag: window_customize_get_tag(entry, item, definition),
                key,
            });
        }
        Some(CustomizeOptionSnapshot {
            owner,
            name: BString::from(entry.name()),
            definition,
            tag: window_customize_get_tag(entry, None, definition),
            value,
            number,
            changed: !compare_defaults || window_customize_option_is_changed(core, entry, array_key),
            is_monitor,
            monitor,
            fire_count,
            fire_time,
            array,
        })
    })
}

pub(super) fn window_customize_resolve_owner_option(
    core: &CoreState,
    mut owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
) -> Option<CustomizeOptionSnapshot> {
    loop {
        if let Some(option) = window_customize_snapshot_option(core, owner, name, array_key, false) {
            return Some(option);
        }
        owner = owner.parent(core)?;
    }
}
impl CustomizeOptions<'_> {
    pub(super) fn build_array(
        &self,
        top: TreeNodeId,
        scope: CustomizeScope,
        option: &CustomizeOptionSnapshot,
        tree: &mut FormatTree,
    ) -> u32 {
        let definition = option.definition;
        let mut count = 0;
        for array_item in &option.array {
            if self
                .mode
                .presentation
                .hides_defaults()
                && !array_item.changed
            {
                continue;
            }
            let mut display_name = Vec::with_capacity(
                option
                    .name
                    .len()
                    + array_item
                        .key
                        .len()
                    + 2,
            );
            display_name.extend_from_slice(&option.name);
            display_name.push(b'[');
            display_name.extend_from_slice(&array_item.key);
            display_name.push(b']');
            tree.add(b"option_name", |message| message.bytes(&display_name));
            tree.add(b"option_value", |message| message.bytes(&array_item.value));

            let mut item = self
                .mode
                .new_item();
            item.r#type = CustomizeItemKind::Option;
            if definition.is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::HOOK)
            }) {
                item.option_type = CustomizeOptionKind::Hooks;
            }
            item.scope = scope;
            item.owner = option.owner;
            item.name = option
                .name
                .clone();
            item.array_key = Some(
                array_item
                    .key
                    .clone(),
            );
            let text = tree.expand(
                &self
                    .mode
                    .presentation
                    .format(),
            );
            self.mode
                .tree
                .add(
                    Some(top),
                    TreeItem::Customize(Rc::from(item)),
                    array_item.tag,
                    &display_name,
                    Some(&text),
                    -1,
                );
            count += 1;
        }
        count
    }
}
impl CustomizeOptions<'_> {
    pub(super) fn build_option(
        &self,
        mut top: TreeNodeId,
        scope: CustomizeScope,
        option: CustomizeOptionSnapshot,
        tree: &mut FormatTree,
        filter: Option<&BStr>,
        target: &FindState,
        option_type: CustomizeOptionKind,
    ) -> u32 {
        let definition = option.definition;
        let is_hook = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::HOOK)
        });
        let is_user_hook = if option
            .name
            .first()
            == Some(&b'@')
        {
            crate::events::Events::new(tree.core()).is_hook_event(&option.name)
        } else {
            false
        };
        let is_any_hook = is_hook || option.is_monitor || is_user_hook;
        if option_type == CustomizeOptionKind::Options && is_any_hook
            || option_type == CustomizeOptionKind::Hooks && !is_any_hook
        {
            return 0;
        }
        let is_array = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::ARRAY)
        });
        let is_global = scope == CustomizeScope::Server
            || scope == CustomizeScope::GlobalSession
            || scope == CustomizeScope::GlobalWindow;
        if self
            .mode
            .presentation
            .hides_global()
            && is_global
            || self
                .mode
                .presentation
                .hides_defaults()
                && !option.changed
        {
            return 0;
        }

        tree.add(b"option_name", |message| message.bytes(&option.name));
        tree.add(b"option_is_global", |message| write!(message, "{}", is_global as i32));
        tree.add(b"option_is_array", |message| write!(message, "{}", is_array as i32));
        tree.add(b"option_is_hook", |message| write!(message, "{}", is_hook as i32));
        tree.add(b"option_is_monitor", |message| write!(message, "{}", option.is_monitor as i32));
        let scope_text = window_customize_scope_text(self.core, scope, target);
        tree.add(b"option_scope", |message| message.bytes(&scope_text));
        let unit = definition
            .and_then(|definition| definition.unit)
            .map_or(b"".as_slice(), str::as_bytes);
        tree.add(b"option_unit", |message| message.bytes(unit));
        let monitor: &[u8] = match option
            .monitor
            .as_ref()
        {
            Some(value) => value.as_ref(),
            None => b"",
        };
        tree.add(b"option_monitor", |message| message.bytes(monitor));
        if !is_array {
            tree.add(b"option_value", |message| message.bytes(&option.value));
        }
        if filter.is_some_and(|filter| !format_true(&tree.expand(filter))) {
            return 0;
        }
        let expanded_text = if is_array {
            None
        } else {
            Some(
                tree.expand(
                    &self
                        .mode
                        .presentation
                        .format(),
                ),
            )
        };
        let mut item = self
            .mode
            .new_item();
        item.r#type = CustomizeItemKind::Option;
        item.option_type = option_type;
        item.owner = option.owner;
        item.scope = scope;
        item.name = option
            .name
            .clone();
        top = self
            .mode
            .tree
            .add(
                Some(top),
                TreeItem::Customize(Rc::from(item)),
                option.tag,
                &option.name,
                expanded_text
                    .as_ref()
                    .map(|value| value.as_ref() as &[u8]),
                0,
            );
        if !is_array {
            return 1;
        }
        1 + self.build_array(top, scope, &option, tree)
    }
}

pub(super) type CustomizeScopeOwner = (CustomizeScope, CustomizeOwner);

pub(super) fn window_customize_collect_option_names(
    core: &CoreState,
    owner: CustomizeOwner,
    user_options: bool,
    names: &mut Vec<BString>,
) {
    owner.with_options_mut(core, |options| {
        for entry in options.entries() {
            let name = entry.name();
            if (name.first() == Some(&b'@')) == user_options
                && !names
                    .iter()
                    .any(|candidate| candidate == name)
            {
                names.push(BString::from(name));
            }
        }
    });
}

pub(super) fn window_customize_resolve_option(
    core: &CoreState,
    owners: &[CustomizeScopeOwner],
    name: &[u8],
    compare_defaults: bool,
) -> Option<(CustomizeScope, CustomizeOptionSnapshot)> {
    owners
        .iter()
        .rev()
        .find_map(|&(scope, owner)| {
            window_customize_snapshot_option(core, owner, name, None, compare_defaults)
                .map(|option| (scope, option))
        })
}

impl CustomizeOptions<'_> {
    pub(super) fn build_options(
        &self,
        title: &[u8],
        tag: u64,
        owners: &[CustomizeScopeOwner],
        tree: &mut FormatTree,
        filter: Option<&BStr>,
        target: &FindState,
        option_type: CustomizeOptionKind,
    ) {
        let top = self
            .mode
            .tree
            .add(None, TreeItem::None, tag, title, None, 0);
        self.mode
            .tree
            .disable_tag(top);
        let mut names = Vec::new();
        for &(_, owner) in owners {
            window_customize_collect_option_names(self.core, owner, true, &mut names);
        }
        window_customize_collect_option_names(self.core, owners[0].1, false, &mut names);
        let mut count = 0;
        for name in names {
            let (scope, option) = window_customize_resolve_option(
                self.core,
                owners,
                &name,
                self.mode
                    .presentation
                    .hides_defaults(),
            )
            .expect("customize option name has no owner");
            count += self.build_option(top, scope, option, tree, filter, target, option_type);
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
pub(super) fn window_customize_option_value(
    core: &CoreState,
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
) -> Option<BString> {
    owner.with_options(core, |options| {
        options
            .get_only(name)
            .map(|option| option.to_bytes(core.utf8(), array_key, false))
    })
}

pub(super) fn window_customize_parent_value(
    core: &CoreState,
    owner: CustomizeOwner,
    parent: Option<CustomizeOwner>,
    name: &[u8],
) -> Option<BString> {
    let parent = parent?;
    if parent == owner {
        return None;
    }
    window_customize_option_value(core, parent, name, None)
}

pub(super) fn window_customize_set_option_callback(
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
    let Some(result) = window_customize_store_option(core, item.owner, &item.name, item.array_key(), input)
    else {
        return PromptResult::PROMPT_CLOSE;
    };
    if let Err(error) = result {
        let text = window_customize_error_text(&error);
        status_message_set(core, client, -1, 1, 0, 0, |message| message.bytes(&text));
        return PromptResult::PROMPT_CLOSE;
    }
    if item.option_type == CustomizeOptionKind::Hooks
        && item
            .name
            .first()
            == Some(&b'@')
    {
        crate::events::Events::new(core).add_hook(&item.name);
    }
    window_customize_push_option_changes(core, &item.name);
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
/// Why an edit was refused, as the status line shows it: first letter capitalised.
pub(super) fn window_customize_error_text(error: &OptionError) -> Vec<u8> {
    let mut text = error
        .message()
        .to_vec();
    // tmux insists on a UTF-8 locale, where C toupper() changes only ASCII bytes.
    if let Some(first) = text.first_mut() {
        first.make_ascii_uppercase();
    }
    text
}
pub(super) fn window_customize_add_option_callback(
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
    let name_length = input
        .iter()
        .position(|byte| matches!(byte, b' ' | b'\t'))
        .unwrap_or(input.len());
    let mut value = &input[name_length..];
    while matches!(value.first(), Some(b' ' | b'\t')) {
        value = &value[1..];
    }
    if name_length == 0 || value.is_empty() {
        status_message_set(core, client, -1, 1, 0, 0, |message| {
            message.bytes(b"User option must be @name value")
        });
        return PromptResult::PROMPT_CLOSE;
    }
    let matched = OptionName::resolve(&input[..name_length]);
    // Only a user option without an array key can be added here.
    let name = match matched {
        Ok(OptionName {
            name,
            key: None,
        }) if OptionName::is_user(&name) => name,
        _ => {
            let what: &[u8] = if item.option_type == CustomizeOptionKind::Hooks {
                b"hook"
            } else {
                b"option"
            };
            status_message_set(core, client, -1, 1, 0, 0, |message| {
                message.bytes(b"User ");
                message.bytes(what);
                message.bytes(b" name must start with @");
            });
            return PromptResult::PROMPT_CLOSE;
        }
    };
    item.owner
        .with_options_mut(core, |options| {
            options.set_string(&name, value, false);
        });
    if item.option_type == CustomizeOptionKind::Hooks {
        crate::events::Events::new(core).add_hook(&name);
    }
    window_customize_push_option_changes(core, &name);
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
pub(super) fn window_customize_add_option(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    scope: CustomizeScope,
    owner: CustomizeOwner,
    option_type: CustomizeOptionKind,
) {
    let prompt: &[u8] = if option_type == CustomizeOptionKind::Hooks {
        b"New user hook: "
    } else {
        b"New user option: "
    };
    let mut new_item = CustomizeItem::new(
        data.weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::Option;
    new_item.option_type = option_type;
    new_item.scope = scope;
    new_item.owner = owner;
    let new_item = Rc::new(new_item);
    data.tree
        .set_prompt(
            core,
            client,
            prompt,
            b"@",
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |context, _tree, c, s, key| {
                window_customize_prompt_callback(
                    context.core(),
                    CustomizePromptAction::AddOption,
                    &new_item,
                    c,
                    s,
                    key,
                )
            }),
        );
}
pub(super) fn window_customize_set_option(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
    global: i32,
    mut pane: i32,
) {
    let name = &item.name;
    let array_key = item.array_key();
    let mut target = FindState::default();
    if data.check_item(core, item, Some(&mut target)) == 0 {
        return;
    }
    let name_bytes = name.as_slice();
    let Some(option) = window_customize_resolve_owner_option(core, item.owner, name_bytes, array_key) else {
        return;
    };
    let definition = option.definition;
    if definition.is_some_and(|definition| {
        !definition
            .scope
            .contains(OptionScope::PANE)
    }) {
        pane = 0;
    }
    let is_array = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::ARRAY)
    });
    let scope = if is_array {
        item.scope
    } else if global != 0 {
        match item.scope {
            CustomizeScope::Session => CustomizeScope::GlobalSession,
            CustomizeScope::Window | CustomizeScope::Pane => CustomizeScope::GlobalWindow,
            scope => scope,
        }
    } else {
        match item.scope {
            CustomizeScope::Window | CustomizeScope::Pane | CustomizeScope::GlobalWindow => {
                if pane != 0 {
                    CustomizeScope::Pane
                } else {
                    CustomizeScope::Window
                }
            }
            CustomizeScope::GlobalSession => CustomizeScope::Session,
            scope => scope,
        }
    };
    let owner = if scope == item.scope {
        item.owner
    } else {
        window_customize_owner(scope, &target)
    };
    if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Flag) {
        let current = window_customize_resolve_owner_option(core, owner, name_bytes, None)
            .and_then(|option| option.number)
            .expect("flag option has no number");
        owner.with_options_mut(core, |options| {
            if options
                .get_only(name_bytes)
                .is_none()
            {
                options.set_default(core, definition);
            }
            options.set_number(name_bytes, (current == 0) as i64);
        });
    } else if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Choice) {
        let current = window_customize_resolve_owner_option(core, owner, name_bytes, None)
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
        owner.with_options_mut(core, |options| {
            if options
                .get_only(name_bytes)
                .is_none()
            {
                options.set_default(core, definition);
            }
            options.set_number(name_bytes, choice as i64);
        });
    } else {
        let text = window_customize_scope_text(core, scope, &target);
        let space: &[u8] = if !text.is_empty() {
            b", for "
        } else if scope != CustomizeScope::Server {
            b", global"
        } else {
            b""
        };
        let prompt = build_c_string_or_fatal(|out| {
            out.bytes(b"(");
            out.bytes(name);
            if is_array {
                out.bytes(b"[");
                out.bytes(array_key.unwrap_or(b"+"));
                out.bytes(b"]");
            }
            out.bytes(space);
            out.bytes(&text);
            out.bytes(b") ");
        });
        let mut new_item = CustomizeItem::new(
            data.weak
                .clone(),
        );
        new_item.r#type = CustomizeItemKind::Option;
        new_item.option_type = item.option_type;
        new_item.scope = scope;
        new_item.owner = owner;
        new_item.name = name.clone();
        new_item.array_key = item
            .array_key
            .clone();
        let new_item = Rc::new(new_item);
        data.tree
            .set_prompt(
                core,
                client,
                prompt.to_bytes(),
                &option.value,
                PromptKind::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
                Box::new(move |context, _tree, c, s, key| {
                    window_customize_prompt_callback(
                        context.core(),
                        CustomizePromptAction::SetOption,
                        &new_item,
                        c,
                        s,
                        key,
                    )
                }),
            );
    }
}
pub(super) fn window_customize_set_array_key_callback(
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
    let name = &item.name;
    let Some(old_key) = item.array_key() else {
        return PromptResult::PROMPT_CLOSE;
    };
    let snapshot = state
        .borrow()
        .callback_snapshot();
    if snapshot.check_item(core, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name_bytes = name.as_slice();
    let new_key = input;
    let result = item
        .owner
        .with_options_mut(core, |options| {
            let option = options.get_only_mut(name_bytes)?;
            if option
                .array_item(new_key)
                .is_some()
            {
                return None;
            }
            let value = option.to_bytes(core.utf8(), Some(old_key), false);
            if let Err(error) = option.array_set(core, new_key, &value, false) {
                return Some(Err(error));
            }
            let _ = option.array_unset(old_key);
            Some(Ok(()))
        });
    let Some(result) = result else {
        return PromptResult::PROMPT_CLOSE;
    };
    if let Err(error) = result {
        let text = window_customize_error_text(&error);
        status_message_set(core, client, -1, 1, 0, 0, |message| message.bytes(&text));
        return PromptResult::PROMPT_CLOSE;
    }
    window_customize_push_option_changes(core, name);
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
pub(super) fn window_customize_set_array_key(
    core: &CoreState,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) {
    if item
        .array_key
        .is_none()
        || data.check_item(core, item, None) == 0
    {
        return;
    }
    let prompt = build_c_string_or_fatal(|out| {
        out.bytes(b"(");
        out.bytes(&item.name);
        out.bytes(b"[");
        out.bytes(
            item.array_key()
                .unwrap(),
        );
        out.bytes(b"]) ");
    });
    let mut new_item = CustomizeItem::new(
        data.weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::Option;
    new_item.option_type = item.option_type;
    new_item.scope = item.scope;
    new_item.owner = item.owner;
    new_item.name = item
        .name
        .clone();
    new_item.array_key = item
        .array_key
        .clone();
    let new_item = Rc::new(new_item);
    data.tree
        .set_prompt(
            core,
            client,
            prompt.to_bytes(),
            item.array_key()
                .unwrap(),
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |context, _tree, c, s, key| {
                window_customize_prompt_callback(
                    context.core(),
                    CustomizePromptAction::SetArrayKey,
                    &new_item,
                    c,
                    s,
                    key,
                )
            }),
        );
}
pub(super) fn window_customize_unset_environment(
    core: &CoreState,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) {
    if data.check_item(core, item, None) == 0 {
        return;
    }
    let owner = (*item).owner;
    let name = item
        .name
        .as_slice();
    if !owner.with_environment(core, |environment| {
        environment
            .find(name)
            .is_some()
    }) {
        return;
    }
    let current = (*data)
        .tree
        .current_item()
        .customize();
    if current
        .as_ref()
        .is_some_and(|current| ptr::eq(current.as_ref(), item))
    {
        (*data)
            .tree
            .up(false);
    }
    owner.with_environment_mut(core, |environment| environment.unset(name));
}
pub(super) fn window_customize_unset_option(core: &CoreState, data: &CustomizeModeState, item: &CustomizeItem) {
    if data.check_item(core, item, None) == 0 {
        return;
    }
    let owner = (*item).owner;
    let name = item
        .name
        .as_slice();
    let array_key = item.array_key();
    let Some(option) = window_customize_snapshot_option(core, owner, name, array_key, false) else {
        return;
    };
    if item
        .array_key
        .is_some()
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
    let prepared = if owner.is_global_options() && array_key.is_none() {
        option
            .definition
            .map(|definition| definition.default_command(core))
    } else {
        None
    };
    owner.with_options_mut(core, |options| {
        let _ = options.unset(core, name, array_key, prepared);
    });
}
pub(super) fn window_customize_reset_option(core: &CoreState, data: &CustomizeModeState, item: &CustomizeItem) {
    if data.check_item(core, item, None) == 0 {
        return;
    }
    if item
        .array_key
        .is_some()
    {
        return;
    }
    let name = item
        .name
        .as_slice();
    let mut owner = Some((*item).owner);
    while let Some(current) = owner {
        owner = current.parent(core);
        let Some(option) = window_customize_snapshot_option(core, current, name, None, false) else {
            continue;
        };
        let prepared = if current.is_global_options() {
            option
                .definition
                .map(|definition| definition.default_command(core))
        } else {
            None
        };
        current.with_options_mut(core, |options| {
            let _ = options.unset(core, name, None, prepared);
        });
    }
}

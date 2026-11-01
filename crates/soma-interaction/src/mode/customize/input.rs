use std::cell::RefCell;
use std::rc::Rc;

use bstr::{BString, ByteSlice};
use soma_command::command_borrow::CommandBorrow;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::schema::{OptionFlags, OptionScope};
use soma_kernel::key::key::Key;
use soma_kernel::model_key::ClientKey;
use soma_kernel::target::ResolvedTarget;
use soma_language::cmd_list::CmdListPrint;
use soma_platform::bytes::built_bytes;
use soma_server::option_changes::OptionChanges;
use soma_server::pane_mode::reset_pane;
use soma_ui::mode::customize::customize_item::{
    CustomizeItem, CustomizeItemKind, CustomizeOptionKind, CustomizeScope,
};
use soma_ui::mode::customize::customize_mode_state::{
    CustomizeChange, CustomizeModeState, window_customize_draw_waiting,
};
use soma_ui::mode::customize::customize_options::window_customize_resolve_owner_option;
use soma_ui::mode::customize::customize_owner::{
    CustomizeOwner, CustomizeOwnerName, window_customize_owner, window_customize_scope_text,
};
use soma_ui::mode::customize::lifecycle::WINDOW_CUSTOMIZE_MENU_ITEMS;
use soma_ui::mode::customize::option_snapshot::CustomizeOptionSnapshot;
use soma_ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use soma_ui::mode::list::mode_tree::{ModeTree, TreePromptSpec};
use soma_ui::mode::mode_borrow::ModeBorrow;
use soma_ui::mode::mode_ctx::ModeCtx;
/// Deferred customize mutation selected when a tree prompt is installed.
/// The callback owns a row snapshot and resolves its weak mode link when input is submitted.
use soma_ui::prompt::continuation::CustomizePromptAction;
/// Deferred customize mutation selected when a tree prompt is installed.
/// The callback owns a row snapshot and resolves its weak mode link when input is submitted.
use soma_ui::prompt::continuation::TreePromptAction;
use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_kind::PromptKind;

use super::super::list::input::TreeInput;
use super::super::list::zoom::zoom_tree;
use super::change::{window_customize_change_current_callback, window_customize_change_tagged_callback};
use super::editor::window_customize_start_edit;
use super::environment::{window_customize_add_environment_callback, window_customize_set_environment_callback};
use super::keys::{
    window_customize_add_key_callback, window_customize_set_command_callback,
    window_customize_set_note_callback, window_customize_set_repeat,
};
use super::options::{
    option_edit_scope, set_immediate_option, window_customize_add_option_callback,
    window_customize_set_array_key_callback, window_customize_set_option_callback,
};

/// Port of `window_customize_init()`: requires command arguments and a target, then installs customize state.
/// Establishes the weak row link before zooming, rebuilding and drawing, so reentrant tree callbacks can find it.
/// Returns `true` after initialization; `-y` enables automatic acceptance of confirmation prompts.
pub(crate) fn window_customize_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    init: ModeInitArgs<'_>,
) -> bool {
    // Step 1: interpret the target, `-F` format and `-y` acceptance before installing state.
    let target = init
        .target
        .expect("customize mode requires a command target");
    let arguments = init
        .arguments
        .expect("customize mode requires command arguments");
    let tree = ModeTree::for_mode::<CustomizeModeState>(context, Some(arguments), &WINDOW_CUSTOMIZE_MENU_ITEMS);
    let prompt_flags = if arguments.flag_count(b'y') != 0 {
        PromptFlags::ACCEPT
    } else {
        PromptFlags::empty()
    };
    let state = CustomizeModeState::new(tree.clone(), arguments.get(b'F'), prompt_flags, *target);
    // Step 2: link rows weakly before zoom, rebuild and draw can reenter tree callbacks.
    let state = context.install_state(state, false);
    state
        .borrow_mut()
        .set_weak(Rc::downgrade(&state));
    zoom_tree(command, &tree, Some(arguments));
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    true
}

/// Upgrades a row's weak mode link only while its tree remains live in the pane.
/// Returns `None` after mode storage expires or tree teardown has made deferred row edits invalid.
pub(super) fn window_customize_item_state(
    input: ModeBorrow<'_>,
    item: &CustomizeItem,
) -> Option<Rc<RefCell<CustomizeModeState>>> {
    let state = item
        .mode()
        .upgrade()?;
    let tree = state
        .borrow()
        .tree()
        .clone();
    if !tree.is_live(input) {
        return None;
    }
    Some(state)
}

/// Routes shared tree input before row edits, confirmations and presentation-only toggles.
pub(crate) fn window_customize_mode_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeKeyArgs<'_>,
) {
    // Step 1: snapshot the facade and editor latch before shared tree handling can reenter.
    let mut key = arguments.key;
    let state = context.state::<CustomizeModeState>();
    let (tree, editor_active) = {
        let state = state.borrow();
        (
            state
                .tree()
                .clone(),
            state
                .editor()
                .is_some(),
        )
    };
    let mut finished = false;
    if editor_active {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = true;
        }
    } else {
        finished =
            TreeInput::new(&tree).handle_key(command, arguments.client, &mut key, arguments.mouse, None, None);
        let item = tree
            .current_item()
            .customize();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        // Step 2: row edits and destructive confirmations precede visibility toggles.
        if !customize_edit_key(command, context, arguments.client, &tree, &snapshot, item.as_deref(), key)
            && !customize_change_key(command, context, arguments.client, &tree, item.as_deref(), key)
        {
            match u64::from(key) {
                72 => {
                    state
                        .borrow_mut()
                        .presentation_mut()
                        .toggle_global();
                    tree.rebuild(command.ui());
                }
                67 => {
                    state
                        .borrow_mut()
                        .presentation_mut()
                        .toggle_defaults();
                    tree.rebuild(command.ui());
                }
                _ => {}
            }
        }
    }
    // Step 3: finish reset and kill-on-exit before returning, or draw rows before the waiting overlay.
    if finished {
        reset_pane(command.server(), context.pane_key());
    } else {
        tree.draw(command.ui());
        window_customize_draw_waiting(context);
        tree.mark_redraw(command.ui());
    }
}

/// Applies row edits from the post-navigation snapshot; option notifications stay at each action's original point.
fn customize_edit_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    client: Option<ClientKey>,
    tree: &ModeTree,
    snapshot: &CustomizeModeState,
    item: Option<&CustomizeItem>,
    key: Key,
) -> bool {
    match u64::from(key) {
        101 => window_customize_start_edit(command, context, client, item),
        97 => {
            if let Some(item) = item
                && item.r#type() == CustomizeItemKind::Option
            {
                window_customize_set_array_key(command, client, snapshot, item);
            }
        }
        13 | 115 => {
            if let Some(item) = item {
                if item.r#type() == CustomizeItemKind::Key {
                    window_customize_set_key(command, client, snapshot, item);
                } else if item.r#type() == CustomizeItemKind::Environment {
                    window_customize_set_environment(command, client, snapshot, item, 0);
                } else {
                    window_customize_set_option(command, client, snapshot, item, 0, 1);
                    OptionChanges::new(command.server()).push(item.name());
                }
                tree.rebuild(command.ui());
            } else if window_customize_add_current(snapshot, command, client) {
                tree.rebuild(command.ui());
            }
        }
        119 => {
            if let Some(item) = item
                && item.r#type() == CustomizeItemKind::Option
            {
                window_customize_set_option(command, client, snapshot, item, 0, 0);
                OptionChanges::new(command.server()).push(item.name());
                tree.rebuild(command.ui());
            }
        }
        83 | 87 => {
            if let Some(item) = item
                && item.r#type() != CustomizeItemKind::Key
            {
                if item.r#type() == CustomizeItemKind::Environment {
                    window_customize_set_environment(command, client, snapshot, item, 1);
                } else {
                    window_customize_set_option(command, client, snapshot, item, 1, 0);
                    OptionChanges::new(command.server()).push(item.name());
                }
                tree.rebuild(command.ui());
            }
        }
        _ => return false,
    }
    true
}

/// Prepares reset/unset confirmations without mutating the selected targets.
fn customize_change_key(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    client: Option<ClientKey>,
    tree: &ModeTree,
    item: Option<&CustomizeItem>,
    key: Key,
) -> bool {
    match u64::from(key) {
        100 => {
            if let Some(item) = item
                && item.r#type() != CustomizeItemKind::Environment
                && !(item.r#type() == CustomizeItemKind::Option
                    && item
                        .array_key()
                        .is_some())
            {
                let prompt = built_bytes(|out| {
                    out.bytes(b"Reset ");
                    out.bytes(item.name());
                    out.bytes(b" to default? ");
                });
                window_customize_confirm(command, context, client, &prompt, CustomizeChange::Reset, false);
            }
        }
        68 => {
            let tagged = tree.tagged_count();
            if tagged != 0 {
                window_customize_confirm(
                    command,
                    context,
                    client,
                    format!("Reset {tagged} tagged to default? ").as_bytes(),
                    CustomizeChange::Reset,
                    true,
                );
            }
        }
        117 => {
            let Some(item) = item else { return true };
            let prompt = built_bytes(|out| {
                out.bytes(b"Unset ");
                out.bytes(item.name());
                if let Some(key) = item.array_key() {
                    out.bytes(b"[");
                    out.bytes(key);
                    out.bytes(b"]");
                }
                out.bytes(b"? ");
            });
            window_customize_confirm(command, context, client, &prompt, CustomizeChange::Unset, false);
        }
        85 => {
            let tagged = tree.tagged_count();
            if tagged != 0 {
                window_customize_confirm(
                    command,
                    context,
                    client,
                    format!("Unset {tagged} tagged? ").as_bytes(),
                    CustomizeChange::Unset,
                    true,
                );
            }
        }
        _ => return false,
    }
    true
}

/// Records change policy before installing a confirmation that may synchronously accept itself through the queue.
fn window_customize_confirm(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    client: Option<ClientKey>,
    prompt: &[u8],
    change: CustomizeChange,
    tagged: bool,
) {
    let state = context.state::<CustomizeModeState>();
    let (tree, flags) = {
        let mut state = state.borrow_mut();
        state.set_change(change);
        (
            state
                .tree()
                .clone(),
            state.prompt_flags(),
        )
    };
    TreeInput::new(&tree).set_prompt(
        command,
        client,
        TreePromptSpec {
            message: prompt,
            input: b"",
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::SINGLE | PromptFlags::NO_FORMAT | flags,
        },
        TreePromptAction::CustomizeConfirm(tagged),
    );
}

/// Applies the saved confirmation policy at the original tree delivery point.
pub(crate) fn confirm_input(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    tagged: bool,
    text: Option<&[u8]>,
) -> PromptResult {
    let text = text.unwrap_or_default();
    if tagged {
        window_customize_change_tagged_callback(command, context, tree, text)
    } else {
        window_customize_change_current_callback(command, context, tree, text)
    }
}

/// Selects an add prompt from the current group, resolving the owner from the mode's current target.
pub(super) fn window_customize_add_current(
    data: &CustomizeModeState,
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
) -> bool {
    let name = data
        .tree()
        .current_name();
    let target = command
        .ui()
        .with_mode(|input| data.resolve_target(input));
    let (scope, kind) = match name.as_slice() {
        b"Server Options" => (CustomizeScope::Server, CustomizeOptionKind::Options),
        b"Session Options" => (CustomizeScope::Session, CustomizeOptionKind::Options),
        b"Window & Pane Options" => (CustomizeScope::Pane, CustomizeOptionKind::Options),
        b"Session Hooks" => (CustomizeScope::Session, CustomizeOptionKind::Hooks),
        b"Window & Pane Hooks" => (CustomizeScope::Pane, CustomizeOptionKind::Hooks),
        b"Global Environment" | b"Session Environment" => {
            let scope = if name == b"Global Environment" {
                CustomizeScope::GlobalEnvironment
            } else {
                CustomizeScope::SessionEnvironment
            };
            window_customize_add_environment(
                command,
                client,
                data,
                scope,
                window_customize_owner(scope, &target),
            );
            return true;
        }
        _ => {
            let Some(table) = name.strip_prefix(b"Key Table - ") else {
                return false;
            };
            window_customize_add_key(command, client, data, table);
            return true;
        }
    };
    window_customize_add_option(command, client, data, scope, window_customize_owner(scope, &target), kind);
    true
}

/// Routes synchronous prompt input to the selected mutation; cancellation closes without changing a resource.
/// Empty input remains distinct from cancellation and is interpreted by each action's handler.
pub(crate) fn window_customize_prompt_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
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
        CustomizePromptAction::SetEnvironment => {
            window_customize_set_environment_callback(command, context, item, input)
        }
        CustomizePromptAction::AddOption => {
            window_customize_add_option_callback(command, context, client_key, item, input)
        }
        CustomizePromptAction::AddEnvironment => {
            window_customize_add_environment_callback(command, context, client_key, item, input)
        }
        CustomizePromptAction::SetOption => {
            window_customize_set_option_callback(command, context, client_key, item, input)
        }
        CustomizePromptAction::SetArrayKey => {
            window_customize_set_array_key_callback(command, context, client_key, item, input)
        }
        CustomizePromptAction::SetCommand => {
            window_customize_set_command_callback(command, context, client_key, item, input)
        }
        CustomizePromptAction::SetNote => window_customize_set_note_callback(command, context, item, input),
        CustomizePromptAction::AddKey => {
            window_customize_add_key_callback(command, context, client_key, item, input)
        }
    }
}

/// Installs one owned weak-linked row callback, shared by all customize value/add prompt kinds.
fn window_customize_set_item_prompt(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: CustomizeItem,
    spec: TreePromptSpec<'_>,
    action: CustomizePromptAction,
) {
    let item = Rc::new(item);
    TreeInput::new(data.tree()).set_prompt(
        command,
        client,
        spec,
        TreePromptAction::CustomizeEdit {
            item,
            action,
        },
    );
}

/// Opens a user option/hook prompt prefilled with `@`, retaining the requested scope for later revalidation.
fn window_customize_add_option(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    scope: CustomizeScope,
    owner: CustomizeOwner,
    kind: CustomizeOptionKind,
) {
    let prompt: &[u8] = if kind == CustomizeOptionKind::Hooks {
        b"New user hook: "
    } else {
        b"New user option: "
    };
    let mut item = CustomizeItem::new(
        data.weak()
            .clone(),
    );
    item.set_type(CustomizeItemKind::Option);
    item.set_option_type(kind);
    item.set_scope(scope);
    item.set_owner(owner);
    window_customize_set_item_prompt(
        command,
        client,
        data,
        item,
        TreePromptSpec {
            message: prompt,
            input: b"@",
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::NO_FORMAT,
        },
        CustomizePromptAction::AddOption,
    );
}

/// Resolves inherited schema and destination scope before immediate flag/choice changes or prompt installation.
fn window_customize_set_option(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
    global: i32,
    pane: i32,
) {
    // Step 1: revalidate the row and resolve inherited schema before choosing a destination.
    let mut target = ResolvedTarget::ZEROED;
    if command
        .ui()
        .with_mode(|input| data.check_item(input, item, Some(&mut target)))
        == 0
    {
        return;
    }
    let name = item
        .name()
        .as_slice();
    let Some(option) = window_customize_resolve_owner_option(command.ui(), item.owner(), name, item.array_key())
    else {
        return;
    };
    let definition = option.definition;
    let pane = pane != 0
        && !definition.is_some_and(|definition| {
            !definition
                .scope
                .contains(OptionScope::PANE)
        });
    let is_array = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::ARRAY)
    });
    // Step 2: arrays retain their owner; scalar scope follows the requested global/pane policy.
    let scope = option_edit_scope(item.scope(), is_array, global != 0, pane);
    let owner = if scope == item.scope() {
        item.owner()
    } else {
        window_customize_owner(scope, &target)
    };
    // Step 3: flag/choice mutation finishes immediately; all other values retain a prompt row snapshot.
    if set_immediate_option(command, owner, name, definition) {
        return;
    }
    set_option_prompt(command, client, data, item, (&option, &target), (scope, owner), is_array);
}

/// Builds the effective scope label and captures the original resolved option value for prompt input.
fn set_option_prompt(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
    (option, target): (&CustomizeOptionSnapshot, &ResolvedTarget),
    (scope, owner): (CustomizeScope, CustomizeOwner),
    is_array: bool,
) {
    let pane_base = if scope == CustomizeScope::Pane {
        let window = target
            .window
            .expect("customize pane window");
        target
            .pane
            .expect("customize pane");
        Some(
            command
                .formats()
                .options(OptionOwner::Window(window))
                .number(b"pane-base-index") as u32,
        )
    } else {
        None
    };
    let text = window_customize_scope_text(
        command
            .mux()
            .mux(),
        scope,
        target,
        pane_base,
    );
    let space: &[u8] = if !text.is_empty() {
        b", for "
    } else if scope != CustomizeScope::Server {
        b", global"
    } else {
        b""
    };
    let prompt = built_bytes(|out| {
        out.bytes(b"(");
        out.bytes(item.name());
        if is_array {
            out.bytes(b"[");
            out.bytes(
                item.array_key()
                    .unwrap_or(b"+"),
            );
            out.bytes(b"]");
        }
        out.bytes(space);
        out.bytes(&text);
        out.bytes(b") ");
    });
    window_customize_set_item_prompt(
        command,
        client,
        data,
        option_prompt_row(data, item, scope, owner),
        TreePromptSpec {
            message: &prompt,
            input: &option.value,
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::NO_FORMAT,
        },
        CustomizePromptAction::SetOption,
    );
}

/// Snapshots the option row the prompt will commit to: the effective scope and owner, not the displayed row's.
fn option_prompt_row(
    data: &CustomizeModeState,
    item: &CustomizeItem,
    scope: CustomizeScope,
    owner: CustomizeOwner,
) -> CustomizeItem {
    let mut row = CustomizeItem::new(
        data.weak()
            .clone(),
    );
    row.set_type(CustomizeItemKind::Option);
    row.set_option_type(item.option_type());
    row.set_scope(scope);
    row.set_owner(owner);
    row.set_name(
        item.name()
            .clone(),
    );
    row.set_array_key(
        item.array_key()
            .map(BString::from),
    );
    row
}

/// Opens a rename prompt only for a still-valid array element, preserving its original key snapshot.
fn window_customize_set_array_key(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) {
    if item
        .array_key()
        .is_none()
        || command
            .ui()
            .with_mode(|input| data.check_item(input, item, None))
            == 0
    {
        return;
    }
    let key = item
        .array_key()
        .expect("checked above");
    let prompt = built_bytes(|out| {
        out.bytes(b"(");
        out.bytes(item.name());
        out.bytes(b"[");
        out.bytes(key);
        out.bytes(b"]) ");
    });
    let mut row = CustomizeItem::new(
        data.weak()
            .clone(),
    );
    row.set_type(CustomizeItemKind::Option);
    row.set_option_type(item.option_type());
    row.set_scope(item.scope());
    row.set_owner(item.owner());
    row.set_name(
        item.name()
            .clone(),
    );
    row.set_array_key(
        item.array_key()
            .map(BString::from),
    );
    window_customize_set_item_prompt(
        command,
        client,
        data,
        row,
        TreePromptSpec {
            message: &prompt,
            input: key,
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::NO_FORMAT,
        },
        CustomizePromptAction::SetArrayKey,
    );
}

/// Revalidates the existing environment row before redirecting global edits and retaining callback identity.
fn window_customize_set_environment(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
    global: i32,
) {
    // Step 1: read the live entry from the validated original owner before choosing the effective edit scope.
    let mut target = ResolvedTarget::ZEROED;
    if command
        .ui()
        .with_mode(|input| data.check_item(input, item, Some(&mut target)))
        == 0
    {
        return;
    }
    let entry = item
        .owner()
        .with_environment(
            command
                .mux()
                .globals(),
            command
                .mux()
                .mux(),
            |environment| {
                environment
                    .find(item.name())
                    .map(|entry| (entry.is_hidden(), entry.value()))
            },
        );
    let Some((hidden, input)) = entry else { return };
    let (scope, owner) = if global != 0 {
        (CustomizeScope::GlobalEnvironment, CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment))
    } else {
        (item.scope(), item.owner())
    };
    // Step 2: owner borrows end before prompt installation and any callback-driven reentry.
    let prompt = environment_prompt(command, scope, &target, item.name());
    let mut row = CustomizeItem::new(
        data.weak()
            .clone(),
    );
    row.set_type(CustomizeItemKind::Environment);
    row.set_scope(scope);
    row.set_owner(owner);
    row.set_environ_hidden(hidden);
    row.set_name(
        item.name()
            .clone(),
    );
    let input = input.unwrap_or_default();
    window_customize_set_item_prompt(
        command,
        client,
        data,
        row,
        TreePromptSpec {
            message: &prompt,
            input: &input,
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::NO_FORMAT,
        },
        CustomizePromptAction::SetEnvironment,
    );
}

/// Describes the effective environment scope without changing its owner or input bytes.
fn environment_prompt(
    command: CommandBorrow<'_>,
    scope: CustomizeScope,
    target: &ResolvedTarget,
    name: &[u8],
) -> BString {
    let pane_base = if scope == CustomizeScope::Pane {
        let window = target
            .window
            .expect("customize pane window");
        target
            .pane
            .expect("customize pane");
        Some(
            command
                .formats()
                .options(OptionOwner::Window(window))
                .number(b"pane-base-index") as u32,
        )
    } else {
        None
    };
    let text = window_customize_scope_text(
        command
            .mux()
            .mux(),
        scope,
        target,
        pane_base,
    );
    let space: &[u8] = if !text.is_empty() {
        b", for "
    } else if scope == CustomizeScope::GlobalEnvironment {
        b", global"
    } else {
        b""
    };
    built_bytes(|out| {
        out.bytes(b"(");
        out.bytes(name);
        out.bytes(space);
        out.bytes(&text);
        out.bytes(b") ");
    })
}

/// Opens an empty environment add prompt with the exact requested scope and owner snapshot.
fn window_customize_add_environment(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    scope: CustomizeScope,
    owner: CustomizeOwner,
) {
    let mut item = CustomizeItem::new(
        data.weak()
            .clone(),
    );
    item.set_type(CustomizeItemKind::Environment);
    item.set_scope(scope);
    item.set_owner(owner);
    window_customize_set_item_prompt(
        command,
        client,
        data,
        item,
        TreePromptSpec {
            message: b"New environment: ",
            input: b"",
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::NO_FORMAT,
        },
        CustomizePromptAction::AddEnvironment,
    );
}

/// Toggles Repeat immediately or opens a Command/Note prompt from the same live binding snapshot.
fn window_customize_set_key(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    item: &CustomizeItem,
) {
    // Step 1: resolve the live binding before choosing an immediate toggle or value prompt.
    let clients = command.clients();
    let Some(binding) = item.binding(clients.bindings()) else {
        return;
    };
    let key = binding.key();
    let selected_name = data
        .tree()
        .current_name();
    if selected_name == b"Repeat" {
        window_customize_set_repeat(clients.bindings(), clients.characters(), &binding, !binding.repeat());
        return;
    }
    let action = if selected_name == b"Command" {
        CustomizePromptAction::SetCommand
    } else if selected_name == b"Note" {
        CustomizePromptAction::SetNote
    } else {
        return;
    };
    // Step 2: print before cloning callback identity; prompt creation runs after all binding-store borrows end.
    let key_name = key.name(clients.characters(), false);
    let prompt = built_bytes(|out| {
        out.bytes(b"(");
        out.bytes(&key_name);
        out.bytes(b") ");
    });
    let printed = if selected_name == b"Command" {
        Some(
            binding
                .command_list()
                .print(CmdListPrint::empty()),
        )
    } else {
        None
    };
    let mut row = CustomizeItem::new(
        data.weak()
            .clone(),
    );
    row.set_type(CustomizeItemKind::Key);
    row.set_scope(item.scope());
    row.set_table(
        item.table()
            .clone(),
    );
    row.set_key(key);
    let input = match printed.as_ref() {
        Some(value) => value.as_slice(),
        None => binding
            .note()
            .unwrap_or(b"".as_bstr())
            .as_ref(),
    };
    window_customize_set_item_prompt(
        command,
        client,
        data,
        row,
        TreePromptSpec {
            message: &prompt,
            input,
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::NO_FORMAT,
        },
        action,
    );
}

/// Opens a key-and-command prompt retaining a weak-linked row for the selected table.
fn window_customize_add_key(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    data: &CustomizeModeState,
    table: &[u8],
) {
    let mut prompt = Vec::with_capacity(table.len() + 13);
    prompt.extend_from_slice(b"New key in ");
    prompt.extend_from_slice(table);
    prompt.extend_from_slice(b": ");
    let mut row = CustomizeItem::new(
        data.weak()
            .clone(),
    );
    row.set_type(CustomizeItemKind::Key);
    row.set_scope(CustomizeScope::Key);
    row.set_table(BString::from(table));
    window_customize_set_item_prompt(
        command,
        client,
        data,
        row,
        TreePromptSpec {
            message: &prompt,
            input: b"",
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags: PromptFlags::NO_FORMAT,
        },
        CustomizePromptAction::AddKey,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    mod preview_goldens {
        use soma_command::target::find_state::FindState;
        use soma_emulator::grid::grid::GridStringFlags;
        use soma_kernel::target::FindFlags;
        use soma_language::args::Args;
        use soma_ui::mode::customize::customize_mode_state::OPTIONS_TABLE_WINDOW;
        use soma_ui::mode::customize::lifecycle;
        use soma_ui::mode::list::nodes::ObjectTag;
        use soma_ui::mode::list::tree_item::TreeItem;
        use soma_ui::mode::modes::Modes;

        use super::*;
        use crate::test_fixtures::CommandFixture;
        use crate::test_fixtures::root::PaneFixture;

        fn preview_mode(fixture: &PaneFixture) -> CustomizeModeState {
            let core = fixture.core();
            let pane = fixture.pane();
            core.mux_borrow()
                .with_registry_mut(|registry| {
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
            let mut target = FindState::default();
            assert!(
                core.mux_borrow()
                    .with_registry(|registry| target.fill_from_pane(registry, pane, FindFlags::empty()))
            );
            let mut args = Args::default();
            assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &lifecycle::WINDOW_CUSTOMIZE_MODE,
                None,
                Some(&target.snapshot()),
                Some(&mut args),
            ));
            let id = core
                .ui_borrow()
                .with_pane_ui(pane, |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();
            Modes::new(core.ui_borrow())
                .with_mode(id, |context| {
                    context
                        .state::<CustomizeModeState>()
                        .borrow()
                        .callback_snapshot()
                })
                .unwrap()
        }

        fn preview_rows(core: &CommandFixture, tree: &ModeTree, tag: ObjectTag) -> Vec<BString> {
            tree.with_mode(core.ui_borrow(), |context, _| context.resize(100, 40));
            assert!(tree.set_current(tag));
            tree.draw(core.ui_borrow());
            let screen = tree
                .model()
                .borrow()
                .screen()
                .clone();
            let screen = screen.borrow();
            let screen = screen
                .as_deref()
                .unwrap();
            (29..39)
                .map(|y| {
                    let row = screen
                        .grid()
                        .string_cells(2, y, 96, None, GridStringFlags::empty(), None);
                    BString::from(row.trim_ascii_end())
                })
                .collect()
        }

        #[test]
        fn option_preview_golden_preserves_expansion_and_inherited_values() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let mode = preview_mode(&fixture);
            let target = core
                .ui_borrow()
                .with_mode(|input| mode.resolve_target(input));
            let owner = window_customize_owner(CustomizeScope::Pane, &target);
            let window = owner
                .parent(mux.mux())
                .unwrap();
            let global = window
                .parent(mux.mux())
                .unwrap();
            for (owner, value) in [(owner, b"#{pane_id}".as_slice()), (window, b"window"), (global, b"global")] {
                owner.with_options_mut(mux.globals(), mux.mux(), |options| {
                    options.set_string(b"@preview", value, false);
                });
            }
            mode.tree()
                .rebuild(core.ui_borrow());
            mode.tree()
                .expand(
                    core.ui_borrow(),
                    ObjectTag::Value((3u64 << 62) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1),
                );
            let option =
                window_customize_resolve_owner_option(core.ui_borrow(), owner, b"@preview", None).unwrap();
            assert_eq!(
                preview_rows(core, mode.tree(), ObjectTag::Value(option.tag)),
                [
                    "This option doesn't have a description.",
                    "",
                    "This is a user option.",
                    "",
                    "Option value: #{pane_id}",
                    "This expands to: %0",
                    "",
                    "Window value (from window 0): window",
                    "Global value: global",
                    "",
                ]
                .map(BString::from)
            );
        }

        #[test]
        fn environment_preview_golden_preserves_hidden_empty_removed_and_global_values() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let mode = preview_mode(&fixture);
            let target = core
                .ui_borrow()
                .with_mode(|input| mode.resolve_target(input));
            let owner = window_customize_owner(CustomizeScope::SessionEnvironment, &target);
            let global = CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment);
            global.with_environment_mut(mux.globals(), mux.mux(), |environment| {
                environment.set(b"PREVIEW", b"global", false);
            });
            for (value, removed, expected) in [
                (b"local".as_slice(), false, "Variable value: local"),
                (b"".as_slice(), false, "Variable value:"),
                (b"ignored".as_slice(), true, "Variable is removed."),
            ] {
                owner.with_environment_mut(mux.globals(), mux.mux(), |environment| {
                    environment.set(b"PREVIEW", value, true);
                    if removed {
                        environment.clear(b"PREVIEW");
                    }
                });
                mode.tree()
                    .rebuild(core.ui_borrow());
                mode.tree()
                    .expand(core.ui_borrow(), ObjectTag::Value((3u64 << 62) | (2u64 << 8) | 3));
                let node = {
                    let model = mode
                        .tree()
                        .model()
                        .borrow();
                    let nodes: Vec<_> = model
                        .items()
                        .lines()
                        .iter()
                        .map(|line| line.item)
                        .collect();
                    nodes
                        .into_iter()
                        .find(|id| {
                            match model
                                .item(*id)
                                .itemdata()
                            {
                                TreeItem::Customize(item) => {
                                    item.name() == b"PREVIEW".as_slice()
                                        && item.scope() == CustomizeScope::SessionEnvironment
                                }
                                _ => false,
                            }
                        })
                        .unwrap()
                };
                let tag = mode
                    .tree()
                    .model()
                    .reveal_search_result(node);
                assert_eq!(
                    preview_rows(core, mode.tree(), tag),
                    [
                        "This is a session environment variable.",
                        "This variable is hidden.",
                        "",
                        expected,
                        "Global value: global",
                        "",
                        "",
                        "",
                        "",
                        "",
                    ]
                    .map(BString::from)
                );
            }
        }

        #[test]
        fn key_preview_golden_preserves_notes_repeat_commands_and_defaults() {
            use soma_command::parser::entry::parse;
            use soma_config::key_bindings::key_bindings::save_binding_defaults;
            use soma_ui::mode::list::tree_model::ModeTreeItem;

            /// Resolves a displayed row rather than duplicating the private tag-generation algorithm.
            fn visible_tag(tree: &ModeTree, matches: impl Fn(&ModeTreeItem) -> bool) -> ObjectTag {
                let model = tree
                    .model()
                    .borrow();
                let node = model
                    .items()
                    .lines()
                    .iter()
                    .find(|line| matches(model.item(line.item)))
                    .unwrap()
                    .item;
                drop(model);
                tree.model()
                    .reveal_search_result(node)
            }

            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mode = preview_mode(&fixture);
            let key = Key::from_char('x');
            let bindings = core
                .client_borrow()
                .bindings();
            let characters = core
                .format_borrow()
                .characters();
            let default = parse(core.command_borrow(), b"display-message default", None).unwrap();
            let changed = parse(core.command_borrow(), b"display-message changed", None).unwrap();
            bindings.add(characters, b"preview", key, None, false, Some(default.clone()));
            save_binding_defaults(bindings);
            for (note, repeat, commands, expected_note, expected_default) in [
                (
                    Some(b"Updated note".as_slice()),
                    true,
                    &changed,
                    "Updated note.",
                    "The default is: display-message default",
                ),
                (None, false, &default, "There is no note for this key.", ""),
                (Some(b"".as_slice()), false, &changed, "", "The default is: display-message default"),
                (Some(b"Ends.".as_slice()), false, &default, "Ends.", ""),
            ] {
                bindings.add(characters, b"preview", key, note, repeat, Some(commands.clone()));
                mode.tree()
                    .rebuild(core.ui_borrow());
                let group = visible_tag(mode.tree(), |item| item.name() == b"Key Table - preview");
                mode.tree()
                    .expand(core.ui_borrow(), group);
                let tag = visible_tag(
                    mode.tree(),
                    |row| matches!(row.itemdata(), TreeItem::Customize(item) if item.table() == b"preview" && item.name() == b"x"),
                );
                let command = if expected_default.is_empty() {
                    "Command: display-message default"
                } else {
                    "Command: display-message changed"
                };
                assert_eq!(
                    preview_rows(core, mode.tree(), tag),
                    [
                        expected_note,
                        "",
                        "This key is in the preview table.",
                        if repeat { "Repeat: on" } else { "Repeat: off" },
                        "",
                        command,
                        expected_default,
                        "",
                        "",
                        "",
                    ]
                    .map(BString::from)
                );
            }
        }
    }
}

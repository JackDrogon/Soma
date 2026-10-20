use super::list::{TreeInput, run_command, zoom_tree};
use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::config::options::OptionOwner;
use crate::format::pane_presentation_access::WINDOW_TREE_DEFAULT_FORMAT;
use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::target::ResolvedTarget;
use crate::mux::session::Session;
use crate::platform::bytes::build_c_string;
use crate::server::pane_mode::reset_pane;
use crate::server::window_resizes::WindowResizes;
use crate::server::{ServerActions, session_groups, session_links};
use crate::ui::mode::ModeCtx;
use crate::ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use crate::ui::mode::list::{LinkSwap, ModeTree, TreePromptSpec};
use crate::ui::mode::tree::window_tree_item::{WindowTreeItem, WindowTreeItemKind};
use crate::ui::mode::tree::window_tree_mode_state::{
    WINDOW_TREE_DEFAULT_COMMAND, WINDOW_TREE_DEFAULT_KEY_FORMAT, WINDOW_TREE_MENU_ITEMS, WindowTreeModeState,
};
use crate::ui::prompt::{PromptFlags, PromptKeyResult, PromptKind, PromptResult};
use bstr::BString;
use std::{cell::RefCell, ptr};

/// Installs choose-tree options and target, applies zoom, then builds/draws the initial hierarchy.
/// Port of `window_tree_init()`; requires a command target. Clears the initial selection
/// depth after the first draw so later rebuilds preserve user selection; returns true on installation.
pub(crate) fn window_tree_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    init: ModeInitArgs<'_>,
) -> bool {
    // Step 1: interpret the command arguments into the initial state.
    let target = init
        .target
        .expect("tree mode requires a command target");
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::for_mode::<WindowTreeModeState>(context, arguments, &WINDOW_TREE_MENU_ITEMS);
    let mut state = WindowTreeModeState::new(tree.clone(), *target);
    let data = &mut state;
    if arguments.is_some_and(|arguments| arguments.flag_count(b's') != 0) {
        data.set_type(WindowTreeItemKind::Session);
    } else if arguments.is_some_and(|arguments| arguments.flag_count(b'w') != 0) {
        data.set_type(WindowTreeItemKind::Window);
    } else {
        data.set_type(WindowTreeItemKind::Pane);
    }
    data.set_format(match arguments.and_then(|arguments| arguments.get(b'F')) {
        Some(format) => BString::from(format),
        None => BString::from(WINDOW_TREE_DEFAULT_FORMAT.to_bytes()),
    });
    data.set_key_format(match arguments.and_then(|arguments| arguments.get(b'K')) {
        Some(format) => BString::from(format),
        None => BString::from(WINDOW_TREE_DEFAULT_KEY_FORMAT.to_bytes()),
    });
    data.set_command(match arguments.and_then(|arguments| arguments.string(0)) {
        Some(command) => BString::from(command),
        None => BString::from(WINDOW_TREE_DEFAULT_COMMAND.to_bytes()),
    });
    data.set_squash_groups(!arguments.is_some_and(|arguments| arguments.flag_count(b'G') != 0));
    data.set_hide_preview_this_pane(arguments.is_some_and(|arguments| arguments.flag_count(b'h') != 0));
    if arguments.is_some_and(|arguments| arguments.flag_count(b'y') != 0) {
        data.set_prompt_flags(PromptFlags::ACCEPT);
    }
    // Step 2: install before zoom and the first build, whose callbacks reenter the state.
    let state = context.install_state(state, false);
    zoom_tree(command, &tree, arguments);
    tree.set_view_name(b"preview");
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    state
        .borrow_mut()
        .set_type(WindowTreeItemKind::None);
    true
}

/// Queues the retained original tree only after preceding commands or kills have been submitted.
fn window_tree_append_refresh(command: CommandBorrow<'_>, tree: &ModeTree, client: Option<ClientKey>) {
    CommandQueues::new(command).queue_tree_refresh(tree.clone(), client);
}

/// Submits nonempty input for each tagged row or the current row, resolving each saved index at submission.
fn window_tree_command_callback(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: &[u8],
    _key: PromptKeyResult,
) -> PromptResult {
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let dependencies = context.input();
    tree.each_tagged(
        |item| {
            let item = item.tree();
            let mut target = ResolvedTarget::ZEROED;
            if let Some(name) = item.target(dependencies, &mut target) {
                run_command(command, client, Some(&target), input, name.as_bytes());
            }
        },
        true,
    );
    window_tree_append_refresh(command, tree, client);
    PromptResult::PROMPT_CLOSE
}

/// Kills the newly resolved current row for `y`, renumbers, then appends refresh; every input closes the prompt.
fn window_tree_kill_current_callback(
    command: CommandBorrow<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: &[u8],
    _key: PromptKeyResult,
) -> PromptResult {
    if !input.eq_ignore_ascii_case(b"y") {
        return PromptResult::PROMPT_CLOSE;
    }
    let item = tree
        .current_item()
        .tree();
    window_tree_kill_each(command, &item);
    ServerActions::new(command.server()).renumber_all();
    window_tree_append_refresh(command, tree, client);
    PromptResult::PROMPT_CLOSE
}

/// Kills tagged snapshots, or the current row, before renumbering and appending exact-share refresh.
fn window_tree_kill_tagged_callback(
    command: CommandBorrow<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: &[u8],
    _key: PromptKeyResult,
) -> PromptResult {
    if !input.eq_ignore_ascii_case(b"y") {
        return PromptResult::PROMPT_CLOSE;
    }
    tree.each_tagged(|item| window_tree_kill_each(command, &item.tree()), true);
    ServerActions::new(command.server()).renumber_all();
    window_tree_append_refresh(command, tree, client);
    PromptResult::PROMPT_CLOSE
}

/// Policy retained by a command or kill-confirmation prompt without borrowing its installed state.
use crate::ui::prompt::continuation::{TreePromptAction, WindowTreePromptAction};

/// Dispatches the selected prompt action, treating cancellation as empty input.
pub(crate) fn window_tree_prompt_callback(
    command: CommandBorrow<'_>,
    action: WindowTreePromptAction,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: Option<&[u8]>,
    key: PromptKeyResult,
) -> PromptResult {
    let input = input.unwrap_or(b"");
    match action {
        WindowTreePromptAction::Command => {
            window_tree_command_callback(command, context, tree, client, input, key)
        }
        WindowTreePromptAction::KillCurrent => {
            window_tree_kill_current_callback(command, tree, client, input, key)
        }
        WindowTreePromptAction::KillTagged => {
            window_tree_kill_tagged_callback(command, tree, client, input, key)
        }
    }
}

/// Combines shared input with preview actions and prompts, resolving targets again only before effects.
pub(crate) fn window_tree_mode_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeKeyArgs<'_>,
) {
    // Step 1: snapshot before shared input and reset preview scrolling whenever mouse routing changes rows.
    let mut key = arguments.key;
    let has_mouse = arguments
        .mouse
        .is_some();
    let state = context.state::<WindowTreeModeState>();
    let tree = state
        .borrow()
        .tree()
        .clone();
    let mut snapshot = state
        .borrow()
        .callback_snapshot();
    let data = &mut snapshot;
    let mut target_state = ResolvedTarget::ZEROED;
    let mut x = 0;
    let mut y = 0;
    let mut item = tree
        .current_item()
        .tree();
    let mut finished = TreeInput::new(&tree).handle_key(
        command,
        arguments.client,
        &mut key,
        arguments.mouse,
        Some(&mut x),
        Some(&mut y),
    );
    loop {
        let new_item = tree
            .current_item()
            .tree();
        if item != new_item {
            item = new_item;
            data.set_offset(0);
            state
                .borrow_mut()
                .set_offset(0);
        }
        if !(key.is_mouse() && has_mouse) {
            break;
        }
        key = window_tree_mouse(data, command, &tree, key, x, &item);
    }
    // Step 2: view actions precede prompts; Enter resolves the live target only after input routing.
    if !window_tree_view_key(command, context, &tree, &state, data, &item, key)
        && !window_tree_prompt_key(command, context, arguments.client, &tree, data, &item, key)
        && key == Key::from_char('\r')
    {
        if let Some(name) = item.target(context.input(), &mut target_state) {
            run_command(command, arguments.client, None, data.command(), name.as_bytes());
        }
        finished = true;
    }
    // Step 3: complete teardown and kill-on-exit before returning; otherwise draw and mark redraw.
    if finished {
        reset_pane(command.server(), context.pane_key());
    } else {
        tree.draw(command.ui());
        tree.mark_redraw(command.ui());
    }
}

/// Commits each preview/marking mutation at its original point before a rebuild can reenter.
fn window_tree_view_key(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    tree: &ModeTree,
    state: &RefCell<WindowTreeModeState>,
    data: &mut WindowTreeModeState,
    item: &WindowTreeItem,
    key: Key,
) -> bool {
    match u64::from(key) {
        60 => {
            *data.offset_mut() -= 1;
            state
                .borrow_mut()
                .set_offset(data.offset());
        }
        62 => {
            *data.offset_mut() += 1;
            state
                .borrow_mut()
                .set_offset(data.offset());
        }
        72 => window_tree_select_origin(command, context, tree, &data.fs()),
        109 => {
            let target = item
                .resolve(context.input())
                .unwrap_or(ResolvedTarget::ZEROED);
            let mux = context
                .input()
                .mux();
            mux.set_marked(target.session, target.winlink, target.pane);
            tree.rebuild(command.ui());
        }
        77 => {
            context
                .input()
                .mux()
                .clear_marked();
            tree.rebuild(command.ui());
        }
        105 => {
            data.set_preview_is_info(!data.preview_is_info());
            state
                .borrow_mut()
                .set_preview_is_info(data.preview_is_info());
            if data.preview_is_info() {
                tree.set_view_name(b"info");
            } else {
                tree.set_view_name(b"preview");
            }
        }
        _ => return false,
    }
    true
}

/// Samples original row identities before expansion callbacks, falling back from the pane to its window row.
fn window_tree_select_origin(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    tree: &ModeTree,
    mode_target: &ResolvedTarget,
) {
    let (session_tag, winlink_tag, pane_tag) = command
        .mux()
        .with_registry(|registry| {
            let session = mode_target
                .session
                .and_then(|key| registry.session(key));
            let winlink = mode_target
                .winlink
                .and_then(|key| registry.winlink(key));
            let pane = registry
                .pane(context.pane_key())
                .expect("tree mode pane");
            (
                session.map_or(0, |session| ptr::from_ref(session).addr() as u64),
                winlink.map_or(0, |winlink| ptr::from_ref(winlink).addr() as u64),
                ptr::from_ref(pane).addr() as u64,
            )
        });
    tree.expand(command.ui(), session_tag);
    tree.expand(command.ui(), winlink_tag);
    if !tree.set_current(pane_tag) {
        tree.set_current(winlink_tag);
    }
}

/// Installs current/tagged kill confirmations or the command prompt without mutating selected targets.
fn window_tree_prompt_key(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    client: Option<ClientKey>,
    tree: &ModeTree,
    data: &WindowTreeModeState,
    item: &WindowTreeItem,
    key: Key,
) -> bool {
    match u64::from(key) {
        120 => {
            if let Some(prompt) = window_tree_kill_prompt(command, context, item) {
                window_tree_set_action_prompt(
                    command,
                    client,
                    tree,
                    prompt.as_bytes(),
                    PromptFlags::SINGLE | PromptFlags::NO_FORMAT | data.prompt_flags(),
                    WindowTreePromptAction::KillCurrent,
                );
            }
        }
        88 => {
            let tagged = tree.tagged_count();
            if tagged != 0 {
                let prompt = format!("Kill {tagged} tagged? ");
                window_tree_set_action_prompt(
                    command,
                    client,
                    tree,
                    prompt.as_bytes(),
                    PromptFlags::SINGLE | PromptFlags::NO_FORMAT | data.prompt_flags(),
                    WindowTreePromptAction::KillTagged,
                );
            }
        }
        58 => {
            let tagged = tree.tagged_count();
            let owned;
            let prompt: &[u8] = if tagged != 0 {
                owned = format!("({tagged} tagged) ");
                owned.as_bytes()
            } else {
                b"(current) "
            };
            window_tree_set_action_prompt(
                command,
                client,
                tree,
                prompt,
                PromptFlags::NO_FORMAT,
                WindowTreePromptAction::Command,
            );
        }
        _ => return false,
    }
    true
}

/// Builds the kill question from the row's newly resolved target and live display index.
fn window_tree_kill_prompt(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    item: &WindowTreeItem,
) -> Option<std::ffi::CString> {
    let target = item
        .resolve(context.input())
        .unwrap_or(ResolvedTarget::ZEROED);
    match item.r#type {
        WindowTreeItemKind::Session => command
            .mux()
            .with_registry(|registry| {
                let session = registry.session(target.session?)?;
                Some(build_c_string(|value| {
                    value.bytes(b"Kill session ");
                    value.bytes(session.name());
                    value.bytes(b"? ");
                }))
            }),
        WindowTreeItemKind::Window => command
            .mux()
            .with_registry(|registry| {
                let idx = registry
                    .winlink(target.winlink?)?
                    .index();
                Some(build_c_string(|value| write!(value, "Kill window {idx}? ")))
            }),
        WindowTreeItemKind::Pane
            if target
                .pane
                .is_some() =>
        {
            let window = target
                .window
                .expect("selected pane window");
            let base = command
                .formats()
                .options(OptionOwner::Window(window))
                .number(b"pane-base-index") as u32;
            let index = command
                .mux()
                .with_registry(|registry| {
                    registry
                        .window(window)
                        .and_then(|window| {
                            window.pane_index(
                                target
                                    .pane
                                    .unwrap(),
                                base,
                            )
                        })
                });
            index.map(|index| build_c_string(|value| write!(value, "Kill pane {index}? ")))
        }
        _ => None,
    }
}

/// Captures prompt policy only after target borrows end, retaining the existing callback protocol.
fn window_tree_set_action_prompt(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    tree: &ModeTree,
    message: &[u8],
    flags: PromptFlags,
    action: WindowTreePromptAction,
) {
    TreeInput::new(tree).set_prompt(
        command,
        client,
        TreePromptSpec {
            message,
            input: b"",
            kind: PromptKind::PROMPT_TYPE_COMMAND,
            flags,
        },
        TreePromptAction::Tree(action),
    );
}

/// Resolves each kill at the original session-local index; migrating clients still precedes session destruction.
pub(crate) fn window_tree_kill_each(command: CommandBorrow<'_>, item: &WindowTreeItem) {
    let Some(target) = command
        .ui()
        .with_mode(|input| item.resolve(input))
    else {
        return;
    };
    let actions = ServerActions::new(command.server());
    match item.r#type {
        WindowTreeItemKind::Session => {
            if let Some(session) = target.session {
                actions.move_session_clients(session);
                session_links::destroy(command.server(), session, true, "window_tree_kill_each");
            }
        }
        WindowTreeItemKind::Window => {
            if let Some(window) = target.window {
                actions.kill_window(window, false);
            }
        }
        WindowTreeItemKind::Pane => {
            if let Some(pane) = target.pane {
                actions.kill_pane(pane);
            }
        }
        WindowTreeItemKind::None => {}
    }
}

/// Exchanges the windows of approved links, keeps the session's current window selected,
/// synchronizes its group, redraws the group, then recalculates sizes.
/// Execution half of `window_tree_swap()`, run before the tree rebuilds.
pub(crate) fn window_tree_swap_links(command: CommandBorrow<'_>, swap: LinkSwap) {
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .swap_link_windows(swap.other, swap.current);
        });
    let selected = command
        .mux()
        .with_registry(|registry| {
            registry
                .session(swap.session)
                .and_then(Session::current_key)
        });
    if selected == Some(swap.current) {
        session_links::set_current(command.server(), swap.session, Some(swap.other));
    } else if selected == Some(swap.other) {
        session_links::set_current(command.server(), swap.session, Some(swap.current));
    }
    session_groups::synchronize_from(command.server(), swap.session);
    ServerActions::new(command.server()).redraw_session_group(swap.session);
    WindowResizes::new(command.server()).recalculate_all(false);
}

/// Maps preview hit geometry to arrow actions or expanded child selection before forwarding Enter.
pub(crate) fn window_tree_mouse(
    data: &WindowTreeModeState,
    command: CommandBorrow<'_>,
    tree: &ModeTree,
    key: Key,
    mut x: u32,
    item: &WindowTreeItem,
) -> Key {
    if key != Key::MOUSEDOWN1_PANE {
        return Key::NONE;
    }
    if data
        .left()
        .is_some_and(|left| x <= left)
    {
        return Key::from_char('<');
    }
    if data
        .right()
        .is_some_and(|right| x >= right)
    {
        return Key::from_char('>');
    }
    if let Some(left) = data.left() {
        x -= left;
    } else {
        x = x.saturating_sub(1);
    }
    if x == 0 || data.end() == 0 {
        x = 0;
    } else {
        x /= data.each();
        if data.start() + x >= data.end() {
            x = data.end() - 1;
        }
    }
    let target = command
        .ui()
        .with_mode(|input| item.resolve(input))
        .unwrap_or(ResolvedTarget::ZEROED);
    if item.r#type == WindowTreeItemKind::Session {
        let Some(session) = target.session else {
            return Key::NONE;
        };
        tree.expand_current(command.ui());
        let tag = command
            .mux()
            .with_registry(|registry| {
                let session = registry.session(session)?;
                let key = session
                    .winlink_keys()
                    .nth((data.start() + x) as usize)?;
                let link = registry.winlink(key)?;
                Some(ptr::from_ref(link).addr() as u64)
            });
        if let Some(tag) = tag {
            tree.set_current(tag);
        }
        return Key::from_char('\r');
    }
    if item.r#type == WindowTreeItemKind::Window {
        let Some(window) = target.window else { return Key::NONE };
        tree.expand_current(command.ui());
        let tag = command
            .mux()
            .with_registry(|registry| {
                let window = registry.window_storage(window)?;
                let key = window
                    .pane_keys()
                    .nth((data.start() + x) as usize)?;
                let pane = registry.pane(key)?;
                Some(ptr::from_ref(pane).addr() as u64)
            });
        if let Some(tag) = tag {
            tree.set_current(tag);
        }
        return Key::from_char('\r');
    }
    Key::NONE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::{register_test_client_with_session, session};
    use crate::kernel::client_flags::ClientFlags;
    use crate::mux::session::SessionGroups;

    /// Swapping approved session links redraws every group member, not only the originating session.
    #[test]
    fn session_swap_redraws_the_session_group() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        crate::command::test_support::initialize_options(&core);
        let first = session(&core, b"swap-first");
        let second = session(&core, b"swap-second");
        let links = [0, 1].map(|index| crate::command::test_support::link_window(&core, first, index, b"swap"));
        crate::command::test_support::link_window(&core, second, 0, b"member");
        let group = SessionGroups::new(core.mux_borrow()).ensure(b"swap-group");
        session_groups::add(core.server_borrow(), group, first);
        session_groups::add(core.server_borrow(), group, second);
        session_groups::synchronize_from(core.server_borrow(), first);
        let clients =
            [first, second].map(|session| register_test_client_with_session(&core, b"swap-viewer", session));
        window_tree_swap_links(
            core.command_borrow(),
            LinkSwap {
                session: first,
                current: links[0],
                other: links[1],
            },
        );
        core.client_borrow()
            .with_clients(|registry| {
                for client in clients {
                    let client = registry
                        .client(client)
                        .unwrap();
                    assert!(
                        client
                            .flags()
                            .contains(ClientFlags::ALL_REDRAW)
                    );
                }
            });
    }
}

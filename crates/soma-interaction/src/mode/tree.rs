use std::cell::RefCell;

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::executor::CommandResult;
use soma_command::queue::task_cx::TaskCx;
use soma_config::options::option_owner::OptionOwner;
use soma_error::error::sink_bytes::built_bytes;
use soma_format::pane_presentation_access::WINDOW_TREE_DEFAULT_FORMAT;
use soma_id::model_key::ClientKey;
use soma_id::resolved_target::ResolvedTarget;
use soma_key::key::Key;
use soma_mux::session::session::Session;
use soma_server::pane_mode::reset_pane;
use soma_server::server_actions::ServerActions;
use soma_server::window_resizes::WindowResizes;
use soma_server::{session_groups, session_links};
use soma_ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use soma_ui::mode::list::mode_tree::{ModeTree, TreePromptSpec};
use soma_ui::mode::list::nodes::ObjectTag;
use soma_ui::mode::list::tree_mode::LinkSwap;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::mode::tree::window_tree_item::{WindowTreeItem, WindowTreeItemKind};
use soma_ui::mode::tree::window_tree_mode_state::{
    WINDOW_TREE_DEFAULT_COMMAND, WINDOW_TREE_DEFAULT_KEY_FORMAT, WINDOW_TREE_MENU_ITEMS, WindowTreeModeState,
};
use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_kind::PromptKind;

use super::list::input::{TreeInput, run_command};
use super::list::zoom::zoom_tree;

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
        None => BString::from(WINDOW_TREE_DEFAULT_FORMAT),
    });
    data.set_key_format(match arguments.and_then(|arguments| arguments.get(b'K')) {
        Some(format) => BString::from(format),
        None => BString::from(WINDOW_TREE_DEFAULT_KEY_FORMAT),
    });
    data.set_command(match arguments.and_then(|arguments| arguments.string(0)) {
        Some(command) => BString::from(command),
        None => BString::from(WINDOW_TREE_DEFAULT_COMMAND),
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

/// Retains the original mode until preceding commands finish, without borrowing its installed state.
struct QueuedTreeRefresh {
    tree: ModeTree,
}

impl QueuedTreeRefresh {
    /// The live mode and this task share the exact instance, never a later replacement.
    fn append(command: CommandBorrow<'_>, tree: &ModeTree, client: Option<ClientKey>) {
        let refresh = Self {
            tree: tree.clone(),
        };

        command
            .command_state()
            .tasks()
            .append(command, client, b"window_tree_command_done", |cx, _| Box::pin(refresh.run(cx)));
    }

    /// Finishes within one state step, so subsequent queue items see the rebuilt view.
    async fn run(self, cx: TaskCx) -> CommandResult {
        cx.step(move |command, _| {
            self.tree
                .refresh_if_live(command.ui())
        })
        .await;

        Ok(())
    }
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
                run_command(command, client, Some(&target), input, &name);
            }
        },
        true,
    );
    QueuedTreeRefresh::append(command, tree, client);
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
    QueuedTreeRefresh::append(command, tree, client);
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
    QueuedTreeRefresh::append(command, tree, client);
    PromptResult::PROMPT_CLOSE
}

/// Policy retained by a command or kill-confirmation prompt without borrowing its installed state.
use soma_ui::prompt::continuation::TreePromptAction;
/// Policy retained by a command or kill-confirmation prompt without borrowing its installed state.
use soma_ui::prompt::continuation::WindowTreePromptAction;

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
    // A confirmed kill of the tree's own pane, window or session closes this mode inside the key: nothing below may
    // read its rows, draw it or reset its pane (C reads the freed mode data here and the server dies; DIFF.md).
    if !command
        .ui()
        .with_mode(|input| tree.is_live(input))
    {
        return;
    }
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
            run_command(command, arguments.client, None, data.command(), &name);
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
    let session_tag = mode_target
        .session
        .map_or(ObjectTag::None, ObjectTag::Session);
    let winlink_tag = mode_target
        .winlink
        .map_or(ObjectTag::None, ObjectTag::WinLink);
    let pane_tag = ObjectTag::Pane(context.pane_key());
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
                    &prompt,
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
) -> Option<BString> {
    let target = item
        .resolve(context.input())
        .unwrap_or(ResolvedTarget::ZEROED);
    match item.r#type {
        WindowTreeItemKind::Session => command
            .mux()
            .with_registry(|registry| {
                let session = registry.session(target.session?)?;
                Some(built_bytes(|value| {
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
                Some(built_bytes(|value| write!(value, "Kill window {idx}? ")))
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
                                    .expect("selected pane"),
                                base,
                            )
                        })
                });
            index.map(|index| built_bytes(|value| write!(value, "Kill pane {index}? ")))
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
                Some(ObjectTag::WinLink(key))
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
                Some(ObjectTag::Pane(key))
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
    use std::rc::Rc;

    use soma_client::client_flags::ClientFlags;
    use soma_config::options;
    use soma_id::model_key;
    use soma_mux::session::session_groups::SessionGroups;
    use soma_server::session_lifecycle;

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::root::clients::{register_test_client_with_session, session};

    #[test]
    fn queued_refresh_observes_preceding_commands_without_running_while_the_queue_waits() {
        use soma_test_harness::local_runtime;

        let scene = RefreshScene::new();

        local_runtime::run_local(|| scene.run()).unwrap();
    }

    /// A live buffer tree whose filter reads the user option written by the preceding command.
    struct RefreshScene {
        core: Rc<test_fixtures::CommandFixture>,
        tree: ModeTree,
    }

    impl RefreshScene {
        fn new() -> Self {
            use crate::mode::list::input::tests::buffer_tree;

            let core = test_fixtures::test_core();
            let tree = buffer_tree(&core, &[b"first", b"second"]);
            let mut state = tree
                .model()
                .borrow_mut();
            state
                .search_mut()
                .set_filter(Some(b"#{==:#{buffer_name},#{@queued-buffer}}"));
            drop(state);

            Self {
                core,
                tree,
            }
        }

        async fn run(self) {
            use soma_command::queue::queues::cmdq_next;

            use crate::test_fixtures::IoFixture;

            let command = self
                .core
                .command_borrow();
            let clients = command.clients();
            let mut driver = IoFixture::start(Rc::clone(&self.core)).unwrap();
            let head = test_fixtures::waiting_command(command, None);
            clients
                .admission()
                .append(
                    None,
                    test_fixtures::catalogue_command(
                        clients,
                        &[b"set-option", b"-g", b"@queued-buffer", b"second"],
                        None,
                    ),
                );
            let share = Rc::clone(
                self.tree
                    .interaction(),
            );
            let owners = Rc::strong_count(&share);

            QueuedTreeRefresh::append(command, &self.tree, None);
            assert_eq!(Rc::strong_count(&share), owners + 1);
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
            assert_eq!(self.rows(), 2);

            assert!(
                !head
                    .release
                    .is_abandoned()
            );
            head.release
                .complete(());
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 3);

            assert_eq!(Rc::strong_count(&share), owners);
            assert_eq!(self.rows(), 1);
            assert_eq!(
                self.tree
                    .current_name(),
                BString::from(b"second")
            );
            let pane = self
                .tree
                .pane_handle()
                .key()
                .unwrap();
            reset_pane(command.server(), pane);
        }

        fn rows(&self) -> usize {
            let state = self
                .tree
                .model()
                .borrow();

            state
                .items()
                .lines()
                .len()
        }
    }

    /// A named session using the real safe creation API, with status and locking disabled.
    fn registered_session(core: &test_fixtures::CommandFixture, name: &[u8]) -> model_key::SessionKey {
        let mut options =
            Box::new(options::option_store::OptionStore::new(Some(options::schema::OptionScope::SESSION)));
        options.set_number(b"status", 0);
        options.set_number(b"lock-after-time", 0);
        session_lifecycle::create_session(
            core.server_borrow(),
            soma_mux::session::sessions::SessionInit {
                prefix: None,
                name: Some(name),
                cwd: None,
                environment: Box::default(),
                options,
                termios: None,
            },
        )
    }

    /// An empty registered window with a real owner, created without UI or layout callbacks.
    fn registered_window(core: &test_fixtures::CommandFixture) -> model_key::WindowKey {
        use soma_server::window_lifecycle;
        test_fixtures::initialize_options(core.mux_borrow());
        window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0)
    }

    mod selection {
        use super::super::*;

        /// Given a window row whose index vanished, when killed, then the remaining window is untouched.
        #[test]
        fn missing_window_indices_do_not_kill_another_window() {
            use crate::test_fixtures as command_test_support;
            // Given
            let core = command_test_support::test_core();
            let session = super::registered_session(&core, b"tree-kill");
            let window = super::registered_window(&core);
            session_links::attach(core.server_borrow(), session, window, 3).unwrap();
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                session,
                winlink: Some(8),
                pane: None,
            };
            // When
            window_tree_kill_each(core.command_borrow(), &row);
            // Then
            assert!(
                core.mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .window(window)
                            .is_some()
                    })
            );
            assert!(
                core.ui_borrow()
                    .with_mode(|input| row.resolve(input))
                    .is_none()
            );
        }

        /// Given preview arrows at zero or later columns, when clicked, then only present arrows scroll.
        #[test]
        fn preview_arrow_boundaries_preserve_mouse_actions() {
            use soma_runtime::runtime_startup;
            use soma_ui::mode::modes::Modes;
            use soma_ui::mode::tree::window_tree_mode_state::WINDOW_TREE_MODE;

            use crate::mode::entry::ModeEntry;
            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::root;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = command_test_support::test_core();
            let session = super::registered_session(&core, b"tree-arrows");
            let (window, pane, _) = root::split_window(&core, 160, 60);
            session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            let links: Vec<_> = (1..8)
                .map(|index| command_test_support::link_window(core.server_borrow(), session, index, b"preview"))
                .collect();
            let target = core
                .mux_borrow()
                .with_registry_mut(|models| {
                    models
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(links[2]));
                    ResolvedTarget {
                        session: Some(session),
                        window: Some(window),
                        pane: Some(pane),
                        ..ResolvedTarget::ZEROED
                    }
                });
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_TREE_MODE,
                None,
                Some(&target),
                None
            ));
            let state = Modes::new(core.ui_borrow())
                .with_current(pane, |context| context.state::<WindowTreeModeState>())
                .unwrap();
            let tree = state
                .borrow()
                .tree()
                .clone();
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Pane,
                session,
                winlink: None,
                pane: None,
            };
            let initial = WindowTreeModeState::new(tree.clone(), target);
            assert_eq!(
                window_tree_mouse(&initial, core.command_borrow(), &tree, Key::MOUSEDOWN1_PANE, 0, &row),
                Key::from_char('<')
            );
            assert!(tree.set_current(ObjectTag::Session(session)));
            tree.draw(core.ui_borrow());
            let snapshot = state
                .borrow()
                .callback_snapshot();
            let left = snapshot
                .left()
                .expect("overflow exposes a left arrow");
            let right = snapshot
                .right()
                .expect("overflow exposes a right arrow");
            // When / Then
            for (x, expected) in [(0, Key::from_char('<')), (left + 1, Key::NONE), (right, Key::from_char('>'))]
            {
                assert_eq!(
                    window_tree_mouse(&snapshot, core.command_borrow(), &tree, Key::MOUSEDOWN1_PANE, x, &row),
                    expected,
                    "column {x}"
                );
            }
            assert!(tree.set_current(ObjectTag::WinLink(links[0])));
            tree.draw(core.ui_borrow());
            let snapshot = state
                .borrow()
                .callback_snapshot();
            assert_eq!((snapshot.left(), snapshot.right()), (None, None));
            assert_eq!(
                window_tree_mouse(&snapshot, core.command_borrow(), &tree, Key::MOUSEDOWN1_PANE, 0, &row),
                Key::NONE
            );
        }
    }

    /// Swapping approved session links redraws every group member, not only the originating session.
    #[test]
    fn session_swap_redraws_the_session_group() {
        use soma_runtime::runtime_startup;

        use crate::test_fixtures;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_fixtures::test_core();
        let core = owner.shared_state();
        test_fixtures::initialize_options(core.mux_borrow());
        let first = session(&core, b"swap-first");
        let second = session(&core, b"swap-second");
        let links = [0, 1].map(|index| test_fixtures::link_window(core.server_borrow(), first, index, b"swap"));
        test_fixtures::link_window(core.server_borrow(), second, 0, b"member");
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

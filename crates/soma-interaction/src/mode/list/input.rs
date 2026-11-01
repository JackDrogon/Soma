use std::cell::RefCell;
use std::rc::{Rc, Weak};

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::queues::CommandQueues;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::border::BoxLines;
use soma_kernel::error::Message;
use soma_kernel::geometry::Point;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::mouse::{MouseEvent, mouse_button};
use soma_kernel::target::ResolvedTarget;
use soma_platform::command_words::template_replace;
use soma_server::window_menu::display_menu as menu_display;
use soma_text::c_string::c_string_bytes;
use soma_ui::mode::descriptor::ModeKeyArgs;
use soma_ui::mode::list::mode_tree::{ModeTree, TreeKeys, TreePromptSpec, add_pane_offset};
use soma_ui::mode::list::preview::ModeTreePreviewMode;
use soma_ui::mode::list::tree_help::TreeHelp;
use soma_ui::mode::list::tree_model::{ModeTreeLine, ModeTreeSearchDirection, SwapDirection};
use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec};
use soma_ui::overlay::menu_state::MenuContinuation;
use soma_ui::prompt::continuation::TreePromptAction;
use soma_ui::prompt::prompt::{Prompt, PromptKeyResult, prompt_mouse};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_input::PromptInput;
use soma_ui::prompt::prompt_kind::PromptKind;
use soma_ui::status::status_line::status_message_plain;

use super::prompt::TreePrompt;
use super::search::TreeSearchController;
use crate::mode::dispatch;
use crate::mode::tree::window_tree_swap_links;
use crate::prompt::dispatch as prompt_dispatch;

/// Interprets input by composing the existing UI tree, never replacing its exact-share owner.
pub(crate) struct TreeInput<'a> {
    tree: &'a ModeTree,
}

impl<'a> TreeInput<'a> {
    /// Borrows the original facade without extending its lifetime or retaining a model borrow.
    pub(crate) fn new(tree: &'a ModeTree) -> Self {
        Self {
            tree,
        }
    }

    /// Routes prompt, help and mouse input before row accelerators and ordinary navigation.
    pub(crate) fn handle_key(
        &self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        key: &mut Key,
        mouse: Option<&mut MouseEvent>,
        x: Option<&mut u32>,
        y: Option<&mut u32>,
    ) -> bool {
        let tree = self.tree;
        // Step 1: empty lists finish; prompt callbacks run with only weak prompt identity retained.
        if tree
            .model()
            .borrow()
            .items()
            .lines()
            .is_empty()
        {
            *key = Key::NONE;
            return true;
        }
        let (prompt, prompt_client, pane) = {
            let state = tree
                .model()
                .borrow();
            let interaction = tree
                .interaction()
                .borrow();
            (
                interaction
                    .prompt()
                    .as_ref()
                    .map(Rc::downgrade),
                interaction
                    .prompt_client()
                    .clone(),
                state
                    .pane()
                    .key(),
            )
        };
        if let Some(prompt) = prompt {
            if let Some(client_slot) = &prompt_client {
                client_slot.set(client);
            }
            if self.prompt_key(command, key, mouse.as_deref(), pane, prompt) {
                return false;
            }
        }
        // Step 2: help takes precedence over pane hit testing and row shortcuts.
        if self.help_key(command, key) {
            return false;
        }
        if key.is_mouse()
            && let Some(mouse) = mouse.as_deref()
        {
            self.mouse_key(command, client, key, mouse, pane, (x, y));
            return false;
        }
        // Step 3: a row accelerator wins even over an exit key, rewriting it to Enter.
        let Some(line) = TreeKeys::new(tree).row_key(key) else {
            return false;
        };
        self.navigation_key(command, client, *key, mouse.is_some(), line)
    }

    /// Installs prompt policy only while this exact mode is live; UI keeps storage and VIEW callbacks.
    pub(crate) fn set_prompt(
        &self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        spec: TreePromptSpec<'_>,
        action: TreePromptAction,
    ) {
        self.tree
            .with_mode(command.ui(), |context, _| {
                TreePrompt::new(self.tree).set_prompt(command, context, client, spec, action)
            });
    }

    /// Edits a prompt before rechecking identity, releasing the original promptly even if its callback replaces it.
    fn prompt_key(
        &self,
        command: CommandBorrow<'_>,
        key: &mut Key,
        mouse: Option<&MouseEvent>,
        pane: Option<PaneKey>,
        prompt: Weak<RefCell<Prompt>>,
    ) -> bool {
        let tree = self.tree;
        command
            .ui()
            .with_mode(|input| {
                let mut redraw = 0;
                // Step 1: no tree-state borrow spans prompt editing or its synchronous callback.
                let result = if key.is_mouse() {
                    self.prompt_mouse(command, mouse, pane, &prompt, &mut redraw)
                } else {
                    let mut adapter =
                        PromptInput::new(input.prompt_borrow(), |edit: &mut dyn FnMut(&mut Prompt)| {
                            let prompt = tree
                                .interaction()
                                .borrow()
                                .prompt()
                                .clone();
                            if let Some(prompt) = prompt {
                                edit(&mut prompt.borrow_mut());
                            }
                        });
                    prompt_dispatch::key(command, None, &mut adapter, *key, &mut redraw)
                };
                // Step 2: close only the same prompt; redraw precedes key consumption and lower-priority routing.
                let closed = tree.same_prompt(&prompt)
                    && prompt
                        .upgrade()
                        .is_some_and(|current| {
                            current
                                .borrow()
                                .is_closed()
                        });
                if let Some(client_slot) = &tree
                    .interaction()
                    .borrow()
                    .prompt_client()
                {
                    client_slot.set(None);
                }
                let same_prompt = tree.same_prompt(&prompt);
                if same_prompt && (result == PromptKeyResult::PROMPT_KEY_CLOSE || closed) {
                    tree.clear_prompt();
                }
                if redraw != 0 || !tree.same_prompt(&prompt) {
                    tree.draw(command.ui());
                    tree.mark_redraw(command.ui());
                }
                if result != PromptKeyResult::PROMPT_KEY_NOT_HANDLED {
                    *key = Key::NONE;
                    return true;
                }
                false
            })
    }

    /// Resolves eligible left clicks against the exact prompt row before lending the prompt to its editor.
    fn prompt_mouse(
        &self,
        command: CommandBorrow<'_>,
        mouse: Option<&MouseEvent>,
        pane: Option<PaneKey>,
        prompt: &Weak<RefCell<Prompt>>,
        redraw: &mut i32,
    ) -> PromptKeyResult {
        command
            .ui()
            .with_mode(|input| {
                let position = mouse.and_then(|mouse| {
                    if mouse.button & mouse_button::BUTTON_MASK != mouse_button::LEFT
                        || mouse.button & mouse_button::DRAG != 0
                    {
                        return None;
                    }
                    let registry = input
                        .mux()
                        .borrow_registry();
                    registry
                        .pane(pane?)
                        .and_then(|pane| pane.mouse_position(mouse, false))
                });
                let (width, prompt_y) = {
                    let state = self
                        .tree
                        .model()
                        .borrow();
                    let screen = state
                        .screen()
                        .borrow();
                    let screen = screen
                        .as_deref()
                        .expect("mode screen is with its writer");
                    let grid = screen.grid();
                    (grid.width(), if state.prompt_top() != 0 { 0 } else { grid.height() - 1 })
                };
                if let Some((x, y)) = position
                    && y == prompt_y
                {
                    let current = prompt
                        .upgrade()
                        .expect("current tree prompt is owned");
                    prompt_mouse(input.prompt_borrow(), &mut current.borrow_mut(), x, 0, width, redraw)
                } else {
                    PromptKeyResult::PROMPT_KEY_NOT_HANDLED
                }
            })
    }

    /// Consumes help input without navigation; mouse and focus leave help open.
    fn help_key(&self, command: CommandBorrow<'_>, key: &mut Key) -> bool {
        let tree = self.tree;
        if tree
            .model()
            .borrow()
            .help()
            == 0
        {
            return false;
        }
        if (*key).is_mouse() {
            *key = Key::NONE;
            return true;
        }
        if *key == Key::FOCUS_IN || *key == Key::FOCUS_OUT {
            *key = Key::NONE;
            return true;
        }
        tree.model()
            .borrow_mut()
            .set_help(0);
        tree.draw(command.ui());
        *key = Key::NONE;
        true
    }

    /// Publishes pane coordinates before menus can reenter, retaining preview forwarding policy at that point.
    fn mouse_key(
        &self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        key: &mut Key,
        mouse: &MouseEvent,
        pane: Option<PaneKey>,
        (x_out, y_out): (Option<&mut u32>, Option<&mut u32>),
    ) {
        let tree = self.tree;
        let position = command
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(pane?)
                    .and_then(|pane| pane.mouse_position(mouse, false))
            });
        let Some((x, y)) = position else {
            *key = Key::NONE;
            return;
        };
        if let Some(out) = x_out {
            *out = x;
        }
        if let Some(out) = y_out {
            *out = y;
        }
        let (width, height, preview) = {
            let state = tree
                .model()
                .borrow();
            (state.width(), state.height(), state.preview())
        };
        if x > width || y > height {
            if *key == Key::MOUSEDOWN3_PANE {
                self.display_menu(command, client, x, y, true);
            }
            if preview == ModeTreePreviewMode::Off {
                *key = Key::NONE;
            }
            return;
        }
        let row = tree
            .model()
            .borrow()
            .cursor()
            .offset()
            + y;
        if row
            < tree
                .model()
                .borrow()
                .items()
                .lines()
                .len() as u32
        {
            if *key == Key::MOUSEDOWN1_PANE || *key == Key::MOUSEDOWN3_PANE || *key == Key::DOUBLECLICK1_PANE {
                tree.model()
                    .borrow_mut()
                    .cursor_mut()
                    .select_row(row);
            }
            if *key == Key::DOUBLECLICK1_PANE {
                *key = Key::from_char('\r');
            } else {
                if *key == Key::MOUSEDOWN3_PANE {
                    self.display_menu(command, client, x, y, false);
                }
                *key = Key::NONE;
            }
        } else {
            if *key == Key::MOUSEDOWN3_PANE {
                self.display_menu(command, client, x, y, false);
            }
            *key = Key::NONE;
        }
    }

    /// Expands a row's menu before sampling geometry, then installs weak delayed key routing.
    fn display_menu(
        &self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        mut x: u32,
        mut y: u32,
        outside: bool,
    ) {
        // Step 1: expansion may reenter, so only row metadata is snapshotted before it.
        let (menu, line, pane) = self.create_menu(command, client.expect("menu client"), y, outside);
        let (position, window) = command
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .expect("tree pane");
                (
                    pane.position(),
                    pane.window_key()
                        .expect("tree window"),
                )
            });
        let lines = BoxLines::from_option(
            command
                .formats()
                .options(OptionOwner::Window(window))
                .number(b"menu-border-lines"),
        );
        let half = menu
            .size(lines)
            .width
            / 2;
        x = x.saturating_sub(half);
        x = add_pane_offset(x, position.x);
        y = add_pane_offset(y, position.y);
        // Step 2: completion rechecks exact liveness and the saved row before the caller closes the menu.
        let tree = self
            .tree
            .downgrade();
        let _ = menu_display(
            command.server(),
            menu,
            client.expect("menu client"),
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: 0,
                event: None,
                position: Point {
                    x,
                    y,
                },
                lines,
                styles: [None; 3],
                target: None,
                callback: Some(MenuContinuation::TreeMenu {
                    tree,
                    client,
                    line,
                }),
            },
        );
    }

    /// Copies row/menu metadata before label expansion without retaining a state borrow.
    fn create_menu(
        &self,
        command: CommandBorrow<'_>,
        client: ClientKey,
        y: u32,
        outside: bool,
    ) -> (Menu, u32, PaneKey) {
        let (line, pane, items, title) = {
            let state = self
                .tree
                .model()
                .borrow();
            let row = state
                .cursor()
                .offset()
                + y;
            let line = if row
                < state
                    .items()
                    .lines()
                    .len() as u32
            {
                row
            } else {
                state
                    .cursor()
                    .current()
            };
            let item = state.item(
                state
                    .line(line)
                    .item,
            );
            let mut title = Vec::new();
            let items = if outside {
                &MODE_TREE_MENU_ITEMS[..]
            } else {
                title.reserve(
                    item.name()
                        .len()
                        + 16,
                );
                title.extend_from_slice(b"#[align=centre]");
                title.extend_from_slice(item.name());
                self.tree
                    .interaction()
                    .borrow()
                    .menu()
            };
            (
                line,
                state
                    .pane()
                    .key()
                    .expect("tree pane"),
                items,
                title,
            )
        };
        let mut menu = Menu::new(
            command
                .mux()
                .widths(),
            &title,
        );
        for &(name, key) in items {
            menu.add_item(
                command.ui(),
                MenuItemSpec {
                    name,
                    key,
                    command: None,
                },
                None,
                client,
                None,
            );
        }
        (menu, line, pane)
    }

    /// Selects the saved row before delivering a key to the exact live mode, outside model borrows.
    pub(crate) fn select_menu_key(
        command: CommandBorrow<'_>,
        tree: &ModeTree,
        client: Option<ClientKey>,
        line: u32,
        key: Key,
    ) {
        if !command
            .ui()
            .with_mode(|input| tree.is_live(input))
        {
            return;
        }
        {
            let mut state = tree
                .model()
                .borrow_mut();
            if line
                >= state
                    .items()
                    .lines()
                    .len() as u32
            {
                return;
            }
            state
                .cursor_mut()
                .select_row(line);
        }
        tree.with_mode(command.ui(), |context, _| {
            dispatch::key(
                command,
                context,
                ModeKeyArgs {
                    client,
                    key,
                    mouse: None,
                },
            )
        });
    }

    /// Applies navigation only after row shortcuts, mutating presentation before each rebuild.
    fn navigation_key(
        &self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        key: Key,
        has_mouse: bool,
        line: ModeTreeLine,
    ) -> bool {
        let tree = self.tree;
        let keys = TreeKeys::new(tree);
        // Step 1: movement and search precede tag, sort and branch changes.
        if self.move_key(command, key) || self.search_key(command, client, key) {
            return false;
        }
        // Step 2: exit is the only finishing action; every other case keeps the forwarded key.
        match u64::from(key) {
            113 | 27 | 35184372088923 | 35184372088935 => return true,
            116 => keys.toggle_tag(line.item, has_mouse),
            84 => keys.tag_visible_rows(false),
            35184372088948 => keys.tag_visible_rows(true),
            79 => {
                tree.model()
                    .borrow_mut()
                    .sort_crit_mut()
                    .next_order();
                tree.rebuild(command.ui());
            }
            114 => {
                {
                    let mut state = tree
                        .model()
                        .borrow_mut();
                    let reversed = i32::from(
                        state
                            .sort_crit()
                            .reversed()
                            == 0,
                    );
                    state
                        .sort_crit_mut()
                        .set_reversed(reversed);
                }
                tree.rebuild(command.ui());
            }
            8589934621 | 104 | 45 => keys.collapse_current(command.ui(), line),
            8589934622 | 108 | 43 => keys.expand_current(command.ui(), line),
            17592186044461 => keys.set_roots_expanded(command.ui(), false),
            17592186044459 => keys.set_roots_expanded(command.ui(), true),
            118 => keys.cycle_preview(command.ui()),
            _ => {}
        }
        false
    }

    /// Applies cursor, swap and help actions before the remaining content-changing cases.
    fn move_key(&self, command: CommandBorrow<'_>, key: Key) -> bool {
        let tree = self.tree;
        let keys = TreeKeys::new(tree);
        match u64::from(key) {
            8589934600 | 35184372088936 => {
                TreeHelp::new(tree.model()).display_help();
                tree.draw(command.ui());
            }
            8589934619 | 107 | 38654705664 | 35184372088944 => {
                tree.up(true);
            }
            8589934620 | 106 | 34359738368 | 35184372088942 => {
                tree.down(true);
            }
            70377334112283 | 75 => self.swap(command, SwapDirection::Up),
            70377334112284 | 74 => self.swap(command, SwapDirection::Down),
            8589934617 | 35184372088930 => keys.page_up(),
            8589934616 | 35184372088934 => keys.page_down(),
            103 | 8589934614 => tree.select_top(),
            71 | 8589934615 => {
                let mut state = tree
                    .model()
                    .borrow_mut();
                let count = state
                    .items()
                    .lines()
                    .len() as u32;
                let height = state.height();
                state
                    .cursor_mut()
                    .select_last(count, height);
            }
            _ => return false,
        }
        true
    }

    /// Port of `mode_tree_swap()`: the mode approves the neighbouring row, the approved links are
    /// exchanged, and only then does the tree select that neighbour and rebuild.
    fn swap(&self, command: CommandBorrow<'_>, direction: SwapDirection) {
        let Some(swap) = self
            .tree
            .swap(command.ui(), direction)
        else {
            return;
        };
        window_tree_swap_links(command, swap.links());
        self.tree
            .finish_swap(command.ui(), swap);
    }

    /// Sets search direction before callbacks and releases the filter borrow before prompt installation.
    fn search_key(&self, command: CommandBorrow<'_>, client: Option<ClientKey>, key: Key) -> bool {
        let tree = self.tree;
        match u64::from(key) {
            63 | 47 | 35184372088947 => {
                tree.model()
                    .borrow_mut()
                    .search_mut()
                    .set_direction(ModeTreeSearchDirection::Forward);
                self.set_prompt(
                    command,
                    client,
                    TreePromptSpec {
                        message: b"(search) ",
                        input: b"",
                        kind: PromptKind::PROMPT_TYPE_SEARCH,
                        flags: PromptFlags::NO_FORMAT,
                    },
                    TreePromptAction::Search,
                );
            }
            110 => {
                tree.model()
                    .borrow_mut()
                    .search_mut()
                    .set_direction(ModeTreeSearchDirection::Forward);
                TreeSearchController::set_result(command, tree);
            }
            78 => {
                tree.model()
                    .borrow_mut()
                    .search_mut()
                    .set_direction(ModeTreeSearchDirection::Backward);
                TreeSearchController::set_result(command, tree);
            }
            102 => {
                let input = match tree
                    .model()
                    .borrow()
                    .search()
                    .filter()
                {
                    Some(filter) => BString::from(filter),
                    None => BString::default(),
                };
                self.set_prompt(
                    command,
                    client,
                    TreePromptSpec {
                        message: b"(filter) ",
                        input: &input,
                        kind: PromptKind::PROMPT_TYPE_SEARCH,
                        flags: PromptFlags::NO_FORMAT,
                    },
                    TreePromptAction::Filter,
                );
            }
            99 => {
                tree.clear_prompt();
                TreeSearchController::clear_filter(command, tree);
            }
            _ => return false,
        }
        true
    }
}

static MODE_TREE_MENU_ITEMS: [(&[u8], Key); 4] = [
    (b"Scroll Left", Key::from_char('<')),
    (b"Scroll Right", Key::from_char('>')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];

/// Feeds automatic `y` only to a still-present prompt using the queue's runtime client.
pub(crate) fn prompt_accept(tree: ModeTree, command: CommandBorrow<'_>, client: Option<ClientKey>) {
    let mut key = Key::from_char('y');
    if tree.has_prompt() && client.is_some() {
        TreeInput::new(&tree).handle_key(command, client, &mut key, None, None, None);
    }
}

/// Expands the selected name and submits directly, capitalizing parse errors only for a supplied client.
pub(crate) fn run_command(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    target: Option<&ResolvedTarget>,
    template: &[u8],
    name: &[u8],
) {
    let command_line = template_replace(c_string_bytes(template), c_string_bytes(name), 1);
    if command_line.is_empty() {
        return;
    }
    if let Err(error) = CommandQueues::new(command).queue_tree_command(client, target, &command_line)
        && client.is_some()
    {
        let error = error.capitalized_message();
        status_message_plain(command.ui(), client, |message| message.bytes(&error));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use soma_config::options;
    use soma_kernel::key::key::KeyModifiers;
    use soma_kernel::model_key;
    use soma_server::session_lifecycle;
    use soma_ui::mode::list::nodes::ObjectTag;
    use soma_ui::mode::modes::Modes;

    use super::*;
    use crate::test_fixtures::root::PaneFixture;
    use crate::test_fixtures::{CommandFixture, test_core};

    /// Builds rows through the real buffer mode, keeping all owners in the caller's fixture.
    pub(crate) fn buffer_tree(core: &CommandFixture, names: &[&[u8]]) -> ModeTree {
        use soma_language::arg_value::ArgValue;
        use soma_language::args::Args;
        use soma_runtime::runtime_startup;
        use soma_ui::mode::buffer::buffer_mode_state::{BufferModeState, WINDOW_BUFFER_MODE};

        use crate::mode::entry::ModeEntry;
        use crate::test_fixtures;
        use crate::test_fixtures::root;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        test_fixtures::initialize_options(core.mux_borrow());
        let buffers = core
            .format_borrow()
            .buffers();
        for name in names {
            let mutation = buffers
                .prepare_set(
                    0,
                    core.mux_borrow()
                        .widths(),
                    b"row".to_vec(),
                    Some(name),
                )
                .unwrap();
            buffers
                .commit(mutation)
                .unwrap();
        }
        let (_, pane, _) = root::split_window(core, 40, 5);
        let mut args = Args::default();
        args.set(b'O', Some(ArgValue::from("name")), false);
        args.set(b'N', None, false);
        args.set(b'K', Some(ArgValue::from("#{?#{==:#{buffer_name},second},2,1}")), false);
        assert!(ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_BUFFER_MODE,
            None,
            Some(&ResolvedTarget::ZEROED),
            Some(&mut args),
        ));
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                context
                    .state::<BufferModeState>()
                    .borrow()
                    .tree()
                    .clone()
            })
            .unwrap()
    }

    /// A named session using the real safe creation API, with status and locking disabled.
    fn registered_session(core: &CommandFixture, name: &[u8]) -> model_key::SessionKey {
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

    mod selection {
        use soma_kernel::target::ResolvedTarget;
        use soma_ui::mode::tree::window_tree_mode_state::{WINDOW_TREE_MODE, WindowTreeModeState};

        use super::*;

        /// Given two window rows and their pane children, when swapping up and down, then only sibling windows move.
        #[test]
        fn swap_keys_skip_children_and_stop_at_session_boundaries() {
            use soma_server::{layout_fix, pane_create, session_links, window_lifecycle};
            use tokio::runtime;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let session = registered_session(core, b"swap-keys");
            let panes = [0, 1].map(|_| {
                let window = window_lifecycle::create_window(core.server_borrow(), 40, 12, 0, 0);
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                layout_fix::init(core.server_borrow(), window, pane);
                pane
            });
            let windows = panes.map(|pane| {
                mux.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                })
            });
            let links = [0, 1].map(|index| {
                session_links::attach(core.server_borrow(), session, windows[index], index as i32).unwrap()
            });
            let target = mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(links[0]));
                ResolvedTarget {
                    session: Some(session),
                    winlink: Some(links[0]),
                    window: Some(windows[0]),
                    pane: Some(panes[0]),
                    ..ResolvedTarget::ZEROED
                }
            });
            assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                panes[0],
                None,
                &WINDOW_TREE_MODE,
                None,
                Some(&target),
                None
            ));
            let mode = core
                .ui_borrow()
                .with_pane_ui(panes[0], |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();
            let tree = Modes::new(core.ui_borrow())
                .with_mode(mode, |context| {
                    context
                        .state::<WindowTreeModeState>()
                        .borrow()
                        .tree()
                        .clone()
                })
                .unwrap();
            let tag = ObjectTag::WinLink(links[0]);
            assert!(tree.set_current(tag));
            // When / Then
            for (key, expected) in [('K', windows[0]), ('J', windows[1]), ('J', windows[1]), ('K', windows[0])] {
                let mut key = Key::from_char(key);
                TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None);
                let first_window = mux.with_registry(|registry| {
                    registry
                        .winlink(links[0])
                        .unwrap()
                        .window_key()
                });
                assert_eq!(first_window, Some(expected), "swap key={key:?}");
            }
        }
    }

    fn two_rows(core: &CommandFixture) -> ModeTree {
        buffer_tree(core, &[b"first", b"second"])
    }

    #[test]
    fn menu_centres_using_displayed_width_not_a_hidden_title() {
        use soma_language::args::Args;
        use soma_runtime::runtime_startup;
        use soma_server::window_menu::close_menu as menu_close;
        use soma_ui::mode::buffer::buffer_mode_state::{BufferModeState, WINDOW_BUFFER_MODE};

        use crate::mode::entry::ModeEntry;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        for title in [b"short".as_slice(), b"This title must not reserve width"] {
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    (
                        clients.client_keys()[0],
                        models
                            .pane(pane)
                            .unwrap()
                            .window_key()
                            .unwrap(),
                    )
                });
            let buffers = core
                .format_borrow()
                .buffers();
            let mutation = buffers
                .prepare_set(
                    0,
                    core.mux_borrow()
                        .widths(),
                    b"row".to_vec(),
                    Some(title),
                )
                .unwrap();
            buffers
                .commit(mutation)
                .unwrap();
            let mut args = Args::default();
            args.set(b'N', None, false);
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_BUFFER_MODE,
                None,
                Some(&ResolvedTarget::ZEROED),
                Some(&mut args)
            ));
            let tree = Modes::new(core.ui_borrow())
                .with_current(pane, |context| {
                    ModeTree::for_mode::<BufferModeState>(context, Some(&args), &[(b"Select", Key::NONE)])
                })
                .unwrap();
            tree.rebuild(core.ui_borrow());
            for (lines, x) in [
                (BoxLines::BOX_LINES_NONE, 8),
                (BoxLines::BOX_LINES_SINGLE, if title == b"short" { 7 } else { 0 }),
                (BoxLines::BOX_LINES_PADDED, if title == b"short" { 7 } else { 0 }),
            ] {
                core.mux_borrow()
                    .with_registry_mut(|models| {
                        models
                            .window_mut(window)
                            .unwrap()
                            .options_mut()
                            .set_number(b"menu-border-lines", lines.choice());
                    });
                TreeInput::new(&tree).display_menu(core.command_borrow(), Some(client), 12, 1, false);
                assert_eq!(
                    core.ui_borrow()
                        .with_window_ui(window, |ui| {
                            let menu = ui
                                .menu()
                                .unwrap();
                            let cursor = menu.cursor();
                            let border = u32::from(lines != BoxLines::BOX_LINES_NONE);
                            Point {
                                x: cursor.x - 1 - border,
                                y: cursor.y,
                            }
                        })
                        .unwrap(),
                    Point {
                        x,
                        y: 1
                    },
                    "{title:?}, {lines:?}"
                );
            }
            menu_close(core.server_borrow(), window);
        }
    }

    #[test]
    fn tree_menu_continuation_selects_the_saved_row_and_ignores_cancelled_or_expired_modes() {
        use soma_mux::target_navigator::SessionChoice;
        use soma_runtime::runtime_startup;
        use soma_server::window_menu::close_menu;
        use soma_server::{layout_fix, pane_create, pane_mode, session_links, window_lifecycle};
        use soma_ui::mode::tree::window_tree_mode_state::{WINDOW_TREE_MODE, WindowTreeModeState};
        use soma_ui::overlay::menu::{MenuKeyInput, MenuKeyOutcome, menu_key};

        use crate::key_dispatch::continue_menu;
        use crate::mode::entry::ModeEntry;
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_core();
        let core = &owner.shared_state();
        let ui = core.ui_borrow();
        test_fixtures::initialize_options(core.mux_borrow());
        let session = clients::session(core, b"tree-menu");
        let window = window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
        let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
        layout_fix::init(core.server_borrow(), window, pane);
        let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
        core.mux_borrow()
            .with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
                models
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link));
            });
        let client = clients::register_test_client_with_session(core, b"tree-menu", session);
        let target = core
            .mux_borrow()
            .with_registry(|models| {
                models
                    .targets()
                    .pane_target(pane, SessionChoice::MostRecent)
                    .unwrap()
            });
        assert!(ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_TREE_MODE,
            None,
            Some(&target),
            None
        ));
        let tree = Modes::new(ui)
            .with_current(pane, |context| {
                context
                    .state::<WindowTreeModeState>()
                    .borrow()
                    .tree()
                    .clone()
            })
            .unwrap();
        TreeInput::new(&tree).display_menu(core.command_borrow(), Some(client), 12, 1, false);
        tree.model()
            .borrow_mut()
            .cursor_mut()
            .select_row(0);
        let outcome = menu_key(
            core.ui_borrow(),
            window,
            MenuKeyInput {
                key: Key::from_char('t'),
                mouse: &MouseEvent::default(),
            },
        );
        let MenuKeyOutcome::Continue {
            continuation,
            key,
        } = outcome
        else {
            panic!("tree selection must return its continuation");
        };
        assert_eq!(key, Key::from_char('t'));
        assert_eq!(
            tree.model()
                .borrow()
                .cursor()
                .current(),
            0
        );
        assert_eq!(tree.tagged_count(), 0);
        assert!(
            ui.with_window_ui(window, |ui| ui
                .menu()
                .is_some())
                .unwrap()
        );
        continue_menu(core.command_borrow(), continuation, key);
        assert_eq!(
            tree.model()
                .borrow()
                .cursor()
                .current(),
            1
        );
        assert_eq!(tree.tagged_count(), 1);
        close_menu(core.server_borrow(), window);
        assert_eq!(tree.tagged_count(), 1, "selected continuation cannot be cancelled again");

        tree.model()
            .borrow_mut()
            .cursor_mut()
            .select_row(0);
        let completion = || MenuContinuation::TreeMenu {
            tree: tree.downgrade(),
            client: Some(client),
            line: 1,
        };
        continue_menu(core.command_borrow(), completion(), Key::NONE);
        assert_eq!(
            tree.model()
                .borrow()
                .cursor()
                .current(),
            0,
            "NONE must not select the saved row"
        );
        TreeInput::new(&tree).display_menu(core.command_borrow(), Some(client), 12, 1, false);
        close_menu(core.server_borrow(), window);
        assert_eq!(
            tree.model()
                .borrow()
                .cursor()
                .current(),
            0,
            "cancellation must not select the saved row"
        );
        assert_eq!(tree.tagged_count(), 1);

        let expired_mode = completion();
        let dropped_tree = completion();
        pane_mode::reset_pane(core.server_borrow(), pane);
        let current = tree
            .model()
            .borrow()
            .cursor()
            .current();
        continue_menu(core.command_borrow(), expired_mode, Key::from_char('t'));
        assert_eq!(
            tree.model()
                .borrow()
                .cursor()
                .current(),
            current
        );
        let weak = tree.downgrade();
        drop(tree);
        assert!(
            weak.upgrade()
                .is_none(),
            "menu continuations must not retain the tree"
        );
        continue_menu(core.command_borrow(), dropped_tree, Key::from_char('t'));
        assert!(
            ui.with_window_ui(window, |ui| ui
                .menu()
                .is_none())
                .unwrap()
        );
    }

    #[test]
    fn disabled_rows_reject_tagging_and_eligible_rows_toggle() {
        let core = test_core();
        let tree = buffer_tree(&core, &[b"disabled", b"eligible"]);
        let disabled = tree
            .model()
            .borrow()
            .line(0)
            .item;
        tree.disable_tag(disabled);
        for (key, count) in [(Key::from_char('t'), 0), (Key::from_char('t') | KeyModifiers::CTRL, 1)] {
            let mut key = key;
            TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None);
            assert_eq!(tree.tagged_count(), count, "key={key:?}");
        }
        tree.model()
            .borrow_mut()
            .cursor_mut()
            .select_row(1);
        for count in [0, 1] {
            TreeInput::new(&tree).handle_key(
                core.command_borrow(),
                None,
                &mut Key::from_char('t'),
                None,
                None,
                None,
            );
            assert_eq!(tree.tagged_count(), count, "eligible row toggle");
        }
    }

    #[test]
    fn empty_lists_finish_and_consume_input() {
        let core = test_core();
        let tree = buffer_tree(&core, &[]);
        let mut key = Key::from_char('j');
        assert!(
            TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None),
            "empty mode must finish"
        );
        assert_eq!(key, Key::NONE, "empty mode must consume the key");
    }

    #[test]
    fn navigation_wraps_at_both_edges() {
        let core = test_core();
        let tree = two_rows(&core);
        for (input, expected) in [('k', "second"), ('j', "first"), ('j', "second"), ('j', "first")] {
            let mut key = Key::from_char(input);
            assert!(
                !TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None),
                "input {input}"
            );
            assert_eq!(tree.current_name(), BString::from(expected), "input {input}");
        }
    }

    #[test]
    fn row_shortcuts_select_and_forward_enter() {
        let core = test_core();
        let tree = two_rows(&core);
        let mut key = Key::from_char('2');
        assert!(
            !TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None),
            "a shortcut must not exit the mode"
        );
        assert_eq!(tree.current_name(), BString::from("second"), "shortcut row");
        assert_eq!(key, Key::from_char('\r'), "shortcut must become Enter");
    }

    #[test]
    fn navigation_and_tagging_preserve_the_selected_row() {
        let core = test_core();
        let tree = two_rows(&core);
        for input in ['j', 't'] {
            assert!(!TreeInput::new(&tree).handle_key(
                core.command_borrow(),
                None,
                &mut Key::from_char(input),
                None,
                None,
                None
            ));
        }
        assert_eq!(tree.current_name(), BString::from("second"), "selected row");
        assert_eq!(tree.tagged_count(), 1, "exactly the selected row must be tagged");
        assert!(!TreeInput::new(&tree).handle_key(
            core.command_borrow(),
            None,
            &mut Key::from_char('T'),
            None,
            None,
            None
        ));
        assert_eq!(tree.tagged_count(), 0, "T must clear all tags");
    }

    #[test]
    fn help_precedes_mouse_shortcuts_and_exit() {
        let core = test_core();
        let tree = two_rows(&core);
        tree.model()
            .borrow_mut()
            .set_help(1);
        let mut mouse = MouseEvent::default();
        let (mut x, mut y) = (99, 98);
        for input in [Key::MOUSEDOWN1_PANE, Key::FOCUS_IN, Key::FOCUS_OUT] {
            let mut key = input;
            assert!(!TreeInput::new(&tree).handle_key(
                core.command_borrow(),
                None,
                &mut key,
                Some(&mut mouse),
                Some(&mut x),
                Some(&mut y)
            ));
            assert_eq!(key, Key::NONE);
            assert_eq!(
                tree.model()
                    .borrow()
                    .help(),
                1
            );
            assert_eq!((x, y), (99, 98));
        }
        for input in ['2', 'q', 'j'] {
            tree.model()
                .borrow_mut()
                .set_help(1);
            let mut key = Key::from_char(input);
            assert!(!TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None));
            assert_eq!(key, Key::NONE);
            assert_eq!(
                tree.model()
                    .borrow()
                    .help(),
                0
            );
            assert_eq!(tree.current_name(), BString::from("first"));
        }
    }

    #[test]
    fn row_shortcuts_precede_exit_keys() {
        use soma_ui::mode::buffer::buffer_mode_state::BufferModeState;
        let core = test_core();
        let tree = two_rows(&core);
        tree.with_mode(core.ui_borrow(), |context, _| {
            context
                .state::<BufferModeState>()
                .borrow_mut()
                .set_key_format(BString::from("#{?#{==:#{buffer_name},second},q,1}"));
        });
        tree.rebuild(core.ui_borrow());
        let mut key = Key::from_char('q');
        assert!(!TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None));
        assert_eq!(key, Key::from_char('\r'));
        assert_eq!(tree.current_name(), BString::from("second"));
    }

    #[test]
    fn prompt_replacement_keeps_weak_identity_and_precedes_help() {
        use std::cell::Cell;

        use soma_command::queue::executor::Executor;
        use soma_ui::prompt::continuation::{PromptContinuation, TreePromptTarget};
        use soma_ui::prompt::options::PromptOptions;
        use soma_ui::prompt::prompt::PromptResult;
        use soma_ui::prompt::prompt_input::PromptFire;

        use crate::test_fixtures::mock;

        fn replace(command: CommandBorrow<'_>, _: Option<ClientKey>, fire: &mut PromptFire) -> PromptResult {
            let PromptContinuation::TreeSearch(target) = &fire.continuation else {
                panic!("expected the original tree search");
            };
            let tree = target
                .tree
                .upgrade()
                .unwrap();
            tree.clear_prompt();
            assert!(
                !fire
                    .identity
                    .get(),
                "weak dispatch must not delay release"
            );
            let client = Rc::new(Cell::new(None));
            let replacement = Prompt::new(
                command
                    .ui()
                    .prompt(),
                PromptOptions {
                    continuation: Some(PromptContinuation::TreeFilter(TreePromptTarget {
                        tree: tree.downgrade(),
                        client: Rc::clone(&client),
                    })),
                    ..Default::default()
                },
            );
            let mut state = tree
                .interaction()
                .borrow_mut();
            state.set_prompt(Some(Rc::new(RefCell::new(*replacement))));
            state.set_prompt_client(Some(client));
            PromptResult::PROMPT_CLOSE
        }
        static EXECUTOR: Executor = Executor::new(mock::command, mock::continuation, mock::file_event, replace);
        let core = CommandFixture::with_executor(&EXECUTOR);
        let tree = two_rows(&core);
        let client = Rc::new(Cell::new(None));
        let prompt = Prompt::new(
            core.ui_borrow()
                .prompt(),
            PromptOptions {
                flags: PromptFlags::KEY,
                continuation: Some(PromptContinuation::TreeSearch(TreePromptTarget {
                    tree: tree.downgrade(),
                    client: Rc::clone(&client),
                })),
                ..PromptOptions::default()
            },
        );
        let prompt = Rc::new(RefCell::new(*prompt));
        let original = Rc::downgrade(&prompt);
        {
            let mut state = tree
                .interaction()
                .borrow_mut();
            state.set_prompt(Some(prompt));
            state.set_prompt_client(Some(client));
            tree.model()
                .borrow_mut()
                .set_help(1);
        }
        let mut key = Key::from_char('q');
        assert!(!TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None));
        assert_eq!(key, Key::NONE);
        let state = tree
            .interaction()
            .borrow();
        let replacement = state
            .prompt()
            .as_ref()
            .unwrap();
        assert!(!Weak::ptr_eq(&original, &Rc::downgrade(replacement)));
        assert!(
            original
                .upgrade()
                .is_none(),
            "the old prompt is not retained by dispatch"
        );
        assert!(
            !replacement
                .borrow()
                .is_closed()
        );
        assert_eq!(
            state
                .prompt_client()
                .as_ref()
                .unwrap()
                .get(),
            None
        );
        assert_eq!(
            tree.model()
                .borrow()
                .help(),
            1,
            "handled prompt input must not dismiss help"
        );
    }

    #[test]
    fn unhandled_prompt_key_closes_prompt_then_reaches_help() {
        use std::cell::Cell;

        use soma_ui::prompt::continuation::{PromptContinuation, TreePromptTarget};
        use soma_ui::prompt::options::PromptOptions;

        let core = test_core();
        let tree = two_rows(&core);
        // The real search continuation publishes exactly the numeric input it receives.
        let client = Rc::new(Cell::new(None));
        let prompt = Prompt::new(
            core.ui_borrow()
                .prompt(),
            PromptOptions {
                input: BString::from("12"),
                flags: PromptFlags::NUMERIC,
                continuation: Some(PromptContinuation::TreeSearch(TreePromptTarget {
                    tree: tree.downgrade(),
                    client: Rc::clone(&client),
                })),
                ..PromptOptions::default()
            },
        );
        {
            let mut state = tree
                .interaction()
                .borrow_mut();
            state.set_prompt(Some(Rc::new(RefCell::new(*prompt))));
            state.set_prompt_client(Some(client));
            tree.model()
                .borrow_mut()
                .set_help(1);
        }
        let mut key = Key::from_char('q');
        assert!(!TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None));
        assert_eq!(key, Key::NONE);
        assert_eq!(
            tree.model()
                .borrow()
                .search()
                .pattern(),
            Some(bstr::BStr::new(b"12"))
        );
        assert!(!tree.has_prompt());
        assert!(
            tree.interaction()
                .borrow()
                .prompt_client()
                .is_none()
        );
        assert_eq!(
            tree.model()
                .borrow()
                .help(),
            0
        );
        key = Key::from_char('q');
        assert!(TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None));
    }

    #[test]
    fn mouse_coordinates_selection_and_preview_forwarding() {
        use bstr::BStr;
        use soma_kernel::sort::SortCriteria;
        use soma_language::arg_value::ArgValue;
        use soma_language::args::Args;
        use soma_ui::mode::buffer::buffer_mode_state::BufferModeState;
        use soma_ui::mode::list::tree_mode::TreeMode;
        use soma_ui::mode::mode_ctx::ModeCtx;

        struct TwoRowPreview;
        impl TreeMode for TwoRowPreview {
            fn build(
                context: &mut ModeCtx<'_>,
                tree: &ModeTree,
                sort: &mut SortCriteria,
                tag: &mut ObjectTag,
                filter: Option<&BStr>,
            ) {
                BufferModeState::build(context, tree, sort, tag, filter);
            }
            fn has_preview() -> bool {
                true
            }
            fn height(_: &mut ModeCtx<'_>, tree: &ModeTree, height: u32) -> Option<u32> {
                (tree
                    .model()
                    .borrow()
                    .preview()
                    != ModeTreePreviewMode::Off)
                    .then_some(height - 2)
            }
        }
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let original = two_rows(core);
        let mut args = Args::default();
        args.set(b'O', Some(ArgValue::from("name")), false);
        let tree = original
            .with_mode(core.ui_borrow(), |context, _| {
                ModeTree::for_mode::<TwoRowPreview>(context, Some(&args), &[])
            })
            .unwrap();
        tree.rebuild(core.ui_borrow());
        let (mut x, mut y) = (99, 98);
        let mut mouse = MouseEvent {
            x: 3,
            y: 1,
            status_at: None,
            ..MouseEvent::default()
        };
        let mut key = Key::DOUBLECLICK1_PANE;
        assert!(!TreeInput::new(&tree).handle_key(
            core.command_borrow(),
            None,
            &mut key,
            Some(&mut mouse),
            Some(&mut x),
            Some(&mut y)
        ));
        assert_eq!((x, y), (3, 1));
        assert_eq!(key, Key::from_char('\r'));
        assert_eq!(tree.current_name(), BString::from("second"));
        mouse.y = 3;
        for preview in [ModeTreePreviewMode::Off, ModeTreePreviewMode::Normal, ModeTreePreviewMode::Big] {
            while tree
                .model()
                .borrow()
                .preview()
                != preview
            {
                TreeKeys::new(&tree).cycle_preview(core.ui_borrow());
            }
            key = Key::MOUSEDOWN1_PANE;
            assert!(!TreeInput::new(&tree).handle_key(
                core.command_borrow(),
                None,
                &mut key,
                Some(&mut mouse),
                Some(&mut x),
                Some(&mut y)
            ));
            assert_eq!((x, y), (3, 3));
            assert_eq!(
                key,
                if preview == ModeTreePreviewMode::Off {
                    Key::NONE
                } else {
                    Key::MOUSEDOWN1_PANE
                }
            );
            assert_eq!(tree.current_name(), BString::from("second"));
        }
        mouse.x = 20;
        key = Key::MOUSEDOWN1_PANE;
        assert!(!TreeInput::new(&tree).handle_key(
            core.command_borrow(),
            None,
            &mut key,
            Some(&mut mouse),
            Some(&mut x),
            Some(&mut y)
        ));
        assert_eq!((x, y), (3, 3), "a failed pane hit must not publish coordinates");
        assert_eq!(key, Key::NONE);
    }

    #[test]
    fn wheel_keys_only_navigate_without_mouse_events() {
        let core = test_core();
        let tree = two_rows(&core);
        let mut key = Key::WHEELDOWN_PANE;
        assert!(!TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None));
        assert_eq!(tree.current_name(), BString::from("second"));
        key = Key::WHEELDOWN_PANE;
        let mut mouse = MouseEvent::default();
        assert!(!TreeInput::new(&tree).handle_key(
            core.command_borrow(),
            None,
            &mut key,
            Some(&mut mouse),
            None,
            None
        ));
        assert_eq!(tree.current_name(), BString::from("second"));
        assert_eq!(key, Key::NONE);
    }

    #[test]
    fn tag_side_effect_moves_only_after_an_eligible_toggle() {
        let core = test_core();
        let tree = two_rows(&core);
        let first = tree
            .model()
            .borrow()
            .line(0)
            .item;
        let mut mouse = MouseEvent::default();
        let mut key = Key::from_char('t');
        assert!(!TreeInput::new(&tree).handle_key(
            core.command_borrow(),
            None,
            &mut key,
            Some(&mut mouse),
            None,
            None
        ));
        assert_eq!(tree.current_name(), BString::from("second"));
        assert!(
            tree.model()
                .borrow()
                .item(first)
                .tagged()
        );
        tree.select_top();
        tree.disable_tag(first);
        assert!(!TreeInput::new(&tree).handle_key(
            core.command_borrow(),
            None,
            &mut key,
            Some(&mut mouse),
            None,
            None
        ));
        assert_eq!(tree.current_name(), BString::from("first"));
    }

    #[test]
    fn tag_keys_keep_the_selected_row_and_clear_all_tags() {
        let core = test_core();
        let tree = buffer_tree(&core, &[b"first", b"second", b"third"]);
        tree.model()
            .borrow_mut()
            .cursor_mut()
            .select_row(1);
        let mut key = Key::from_char('t');
        TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None);
        assert_eq!(tree.tagged_count(), 1, "one selected row must be tagged");
        assert_eq!(
            tree.model()
                .borrow()
                .cursor()
                .current(),
            1,
            "keyboard tagging must not advance"
        );
        key = Key::from_char('T');
        TreeInput::new(&tree).handle_key(core.command_borrow(), None, &mut key, None, None, None);
        assert_eq!(tree.tagged_count(), 0, "clear-tags key must remove visible tags");
    }

    #[test]
    fn commands_skip_empty_expansions_and_report_errors_only_to_a_client() {
        use soma_queue::queue_owner::QueueOwner;
        use soma_runtime::runtime_startup;

        use crate::test_fixtures::release_command_item;
        use crate::test_fixtures::root::clients;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let ui = core.ui_borrow();
        let client = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys()[0]);
        clients::install_status_deadline_orders(core, client);
        let owner = QueueOwner::Client(client);
        let store = core
            .client_borrow()
            .queue();
        let target = Some(&ResolvedTarget::ZEROED);
        run_command(core.command_borrow(), Some(client), target, b"\0ignored", b"name");
        assert!(store.with_queue(owner, |queue| {
            queue
                .items()
                .is_empty()
        }));
        assert!(
            ui.with_client_view(client, |view| {
                view.message_string()
                    .is_none()
            })
            .unwrap()
        );
        // Non-UTF-8 but not 0xff: in-memory command text is read as signed C chars, so 0xff ends the quoted word.
        run_command(
            core.command_borrow(),
            Some(client),
            target,
            b"display-message '%%'\0ignored",
            b"raw-\xfe\0ignored",
        );
        let item = store.with_queue(owner, |queue| queue.items()[0]);
        let handle = CommandQueues::new(core.command_borrow()).item(item);
        let (list, index) = handle
            .command()
            .unwrap();
        use bstr::ByteSlice;
        assert_eq!(
            list.commands()[index]
                .args()
                .string(0),
            Some(b"raw-\xfe".as_bstr())
        );
        assert_eq!(
            handle
                .state()
                .current_target(),
            ResolvedTarget::EMPTY
        );
        assert!(
            ui.with_client_view(client, |view| {
                view.message_string()
                    .is_none()
            })
            .unwrap()
        );
        run_command(core.command_borrow(), Some(client), target, b"bad", b"");
        assert_eq!(
            ui.with_client_view(client, |view| view
                .message_string()
                .map(BString::from))
                .unwrap(),
            Some(BString::from("Unknown command: bad"))
        );
        // A clientless failure must not replace the client's message with its own error.
        run_command(core.command_borrow(), None, target, b"worse", b"");
        assert!(store.with_queue(QueueOwner::Global, |queue| {
            queue
                .items()
                .is_empty()
        }));
        assert_eq!(
            ui.with_client_view(client, |view| view
                .message_string()
                .map(BString::from))
                .unwrap(),
            Some(BString::from("Unknown command: bad"))
        );
        let items: Vec<_> = store.with_queue(owner, |queue| {
            queue
                .items_mut()
                .drain(..)
                .collect()
        });
        for id in items {
            release_command_item(core.command_borrow(), store.remove_item(id));
        }
    }

    /// A queued tree owner is released when its continuation dispatches, before the queue empties.
    #[test]
    fn draining_global_continuations_releases_tree_owners() {
        use soma_command::queue::queues::cmdq_next;
        use soma_queue::continuation::Continuation;
        use soma_queue::queue_item_batch::QueueItemBatch;
        use soma_server::pane_mode;
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::IoFixture;

        // The tree fixture owns a short-lived runtime, so create it outside the async driver.
        let owner = test_core();
        let core = owner.shared_state();
        let tree = buffer_tree(&core, &[]);
        run_role(|| async {
            // Given
            // The queue owns a closed tree after its live mode releases its share.
            pane_mode::reset_pane(
                core.server_borrow(),
                tree.pane_handle()
                    .key()
                    .unwrap(),
            );
            let capture = Rc::clone(tree.interaction());
            let token = owner
                .command_borrow()
                .tree_continuations()
                .insert(tree);
            owner
                .client_borrow()
                .admission()
                .append(
                    None,
                    QueueItemBatch::continuation(
                        b"tree-owner",
                        Continuation::TreeRefresh {
                            token,
                        },
                    ),
                );
            assert_eq!(Rc::strong_count(&capture), 2);
            let mut driver = IoFixture::start(owner).unwrap();

            // When / Then
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
            assert_eq!(Rc::strong_count(&capture), 1);
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}

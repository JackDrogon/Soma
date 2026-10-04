use super::*;
use crate::terminal::tty_keys::mouse_button;

static MODE_TREE_MENU_ITEMS: [(&[u8], Key); 4] = [
    (b"Scroll Left", Key::from_char('<')),
    (b"Scroll Right", Key::from_char('>')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];
/// Pane `xoff`/`yoff` are signed. C adds them through `u32`, which wraps a
/// negative offset. A step that does not fit is clamped to 0.
pub(super) fn add_pane_offset(origin: u32, offset: i32) -> u32 {
    if offset >= 0 {
        origin + (offset as u32)
    } else {
        origin.saturating_sub(offset.unsigned_abs())
    }
}

/// Key and mouse dispatch; effects run through the facade without a state borrow.
pub(super) struct TreeKeys<'a> {
    tree: &'a ModeTree,
}

impl<'a> TreeKeys<'a> {
    pub(super) fn new(tree: &'a ModeTree) -> Self {
        Self {
            tree,
        }
    }
    pub(super) fn display_menu(
        &self,
        core: &CoreState,
        client_key: Option<crate::mux::model::ClientKey>,
        mut x: u32,
        mut y: u32,
        outside: bool,
    ) {
        let client = client_key.expect("menu client");
        let (line, pane_key, items, title) = {
            let state = self
                .tree
                .0
                .borrow();
            let row = state
                .cursor
                .offset()
                + y;
            let line = if row
                < state
                    .items
                    .lines()
                    .len() as u32
            {
                row
            } else {
                state
                    .cursor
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
                    item.name
                        .len()
                        + 16,
                );
                title.extend_from_slice(b"#[align=centre]");
                title.extend_from_slice(&item.name);
                state.menu
            };
            (
                line,
                state
                    .pane
                    .key()
                    .expect("tree pane"),
                items,
                title,
            )
        };
        let mut menu = Menu::new(core.utf8(), &title);
        for &(name, key) in items {
            let spec = crate::ui::menu::MenuItemSpec {
                name,
                key,
                command: None,
            };
            menu.add_item(core, spec, None, client, None);
        }
        let half = (menu.width() + 4) / 2;
        x = x.saturating_sub(half);
        // Pane offsets are signed. C adds them as `u32`, which wraps; a negative
        // offset larger than the origin is clamped to 0 (the menu cannot sit left of
        // the pane origin in a way a wrapped coordinate would draw).
        let position = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("tree pane");
            pane.position()
        });
        x = add_pane_offset(x, position.x);
        y = add_pane_offset(y, position.y);
        let _ = menu_display(
            core,
            menu,
            client_key.expect("menu client"),
            crate::ui::menu::MenuDisplayOptions {
                flags: crate::ui::menu::MenuFlags::empty(),
                starting_choice: 0,
                event: None,
                position: crate::geometry::Point {
                    x,
                    y,
                },
                lines: BoxLines::BOX_LINES_DEFAULT,
                styles: [None; 3],
                target: None,
                callback: Some(Box::new({
                    let tree = self
                        .tree
                        .downgrade();
                    move |core, _index, key| {
                        if key == Key::NONE {
                            return;
                        }
                        let core = core.expect("selection has a borrowed root");
                        let Some(tree) = tree.upgrade() else {
                            return;
                        };
                        if !tree.is_live(core) {
                            return;
                        }
                        {
                            let mut state = tree
                                .0
                                .borrow_mut();
                            if line
                                >= state
                                    .items
                                    .lines()
                                    .len() as u32
                            {
                                return;
                            }
                            state
                                .cursor
                                .select_row(line);
                        }
                        tree.with_mode(core, |context, _| {
                            context.key(ModeKeyArgs {
                                client: client_key,
                                key,
                                mouse: None,
                            })
                        });
                    }
                })),
            },
        );
    }
    pub fn key(
        &self,
        core: &CoreState,
        client_key: Option<crate::mux::model::ClientKey>,
        key: &mut Key,
        mouse: Option<&mut MouseEvent>,
        x_out: Option<&mut u32>,
        y_out: Option<&mut u32>,
    ) -> bool {
        if self
            .tree
            .0
            .borrow()
            .items
            .lines()
            .is_empty()
        {
            *key = Key::NONE;
            return true;
        }
        let (prompt, prompt_client, pane_key) = {
            let state = self
                .tree
                .0
                .borrow();
            (
                state
                    .prompt
                    .as_ref()
                    .map(Rc::downgrade),
                state
                    .prompt_client
                    .clone(),
                state
                    .pane
                    .key(),
            )
        };
        if let Some(prompt) = prompt {
            let mut redraw = 0;
            if let Some(prompt_client) = &prompt_client {
                prompt_client.set(client_key);
            }
            let result = if key.is_mouse() {
                let position = mouse
                    .as_deref()
                    .and_then(|mouse| {
                        if mouse.button & mouse_button::BUTTON_MASK != mouse_button::LEFT
                            || mouse.button & mouse_button::DRAG != 0
                        {
                            return None;
                        }
                        core.with_registry(|registry| {
                            registry
                                .pane(pane_key?)
                                .and_then(|pane| pane.mouse_position(mouse, false))
                        })
                    });
                let (width, prompt_y) = {
                    let state = self
                        .tree
                        .0
                        .borrow();
                    let screen = state
                        .screen
                        .borrow();
                    let screen = screen
                        .as_deref()
                        .expect("mode screen is with its writer");
                    let grid = screen.grid();
                    (grid.width(), if state.prompt_top != 0 { 0 } else { grid.height() - 1 })
                };
                if let Some((x, y)) = position
                    && y == prompt_y
                {
                    let current = prompt
                        .upgrade()
                        .expect("current tree prompt is owned");
                    prompt_mouse(core, &mut current.borrow_mut(), x, 0, width, &mut redraw)
                } else {
                    PromptKeyResult::PROMPT_KEY_NOT_HANDLED
                }
            } else {
                PromptInput::new(core, |edit: &mut dyn FnMut(&mut Prompt)| {
                    let prompt = self
                        .tree
                        .0
                        .borrow()
                        .prompt
                        .clone();
                    if let Some(prompt) = prompt {
                        edit(&mut prompt.borrow_mut());
                    }
                })
                .handle_key(*key, &mut redraw)
            };
            let closed = self
                .tree
                .same_prompt(&prompt)
                && prompt
                    .upgrade()
                    .is_some_and(|current| {
                        current
                            .borrow()
                            .is_closed()
                    });
            if let Some(prompt_client) = &self
                .tree
                .0
                .borrow()
                .prompt_client
            {
                prompt_client.set(None);
            }
            let same_prompt = self
                .tree
                .same_prompt(&prompt);
            if same_prompt && (result == PromptKeyResult::PROMPT_KEY_CLOSE || closed) {
                self.tree
                    .clear_prompt();
            }
            if redraw != 0
                || !self
                    .tree
                    .same_prompt(&prompt)
            {
                self.tree
                    .draw(core);
                self.tree
                    .mark_redraw(core);
            }
            if result != PromptKeyResult::PROMPT_KEY_NOT_HANDLED {
                *key = Key::NONE;
                return false;
            }
        }
        if self
            .tree
            .0
            .borrow()
            .help
            != 0
        {
            if (*key).is_mouse() {
                *key = Key::NONE;
                return false;
            }
            if *key == Key::FOCUS_IN || *key == Key::FOCUS_OUT {
                *key = Key::NONE;
                return false;
            }
            self.tree
                .0
                .borrow_mut()
                .help = 0;
            self.tree
                .draw(core);
            *key = Key::NONE;
            return false;
        }
        if key.is_mouse()
            && let Some(mouse) = mouse.as_deref()
        {
            let position = core.with_registry(|registry| {
                registry
                    .pane(pane_key?)
                    .and_then(|pane| pane.mouse_position(mouse, false))
            });
            let Some((x, y)) = position else {
                *key = Key::NONE;
                return false;
            };
            if let Some(x_out) = x_out {
                *x_out = x;
            }
            if let Some(y_out) = y_out {
                *y_out = y;
            }
            let (width, height, preview) = {
                let state = self
                    .tree
                    .0
                    .borrow();
                (state.width, state.height, state.preview)
            };
            if x > width || y > height {
                if *key == Key::MOUSEDOWN3_PANE {
                    self.display_menu(core, client_key, x, y, true);
                }
                if preview == ModeTreePreviewMode::Off {
                    *key = Key::NONE;
                }
                return false;
            }
            let row = self
                .tree
                .0
                .borrow()
                .cursor
                .offset()
                + y;
            if row
                < self
                    .tree
                    .0
                    .borrow()
                    .items
                    .lines()
                    .len() as u32
            {
                if *key == Key::MOUSEDOWN1_PANE || *key == Key::MOUSEDOWN3_PANE || *key == Key::DOUBLECLICK1_PANE
                {
                    self.tree
                        .0
                        .borrow_mut()
                        .cursor
                        .select_row(row);
                }
                if *key == Key::DOUBLECLICK1_PANE {
                    *key = Key::from_char('\r');
                } else {
                    if *key == Key::MOUSEDOWN3_PANE {
                        self.display_menu(core, client_key, x, y, false);
                    }
                    *key = Key::NONE;
                }
            } else {
                if *key == Key::MOUSEDOWN3_PANE {
                    self.display_menu(core, client_key, x, y, false);
                }
                *key = Key::NONE;
            }
            return false;
        }
        let (line, choice) = {
            let state = self
                .tree
                .0
                .borrow();
            let choice = state
                .items
                .lines()
                .iter()
                .position(|line| {
                    state
                        .item(line.item)
                        .key
                        == *key
                });
            (
                *state.line(
                    state
                        .cursor
                        .current(),
                ),
                choice,
            )
        };
        let current = line.item;
        if let Some(choice) = choice {
            self.tree
                .0
                .borrow_mut()
                .cursor
                .select_row(choice as u32);
            *key = Key::from_char('\r');
            return false;
        }
        match u64::from(*key) {
            113 | 27 | 35184372088923 | 35184372088935 => return true,
            8589934600 | 35184372088936 => {
                TreeHelp::new(self.tree).display_help(core);
            }
            8589934619 | 107 | 38654705664 | 35184372088944 => {
                self.tree
                    .up(true);
            }
            8589934620 | 106 | 34359738368 | 35184372088942 => {
                self.tree
                    .down(true);
            }
            70377334112283 | 75 => {
                self.tree
                    .swap(core, SwapDirection::Up);
            }
            70377334112284 | 74 => {
                self.tree
                    .swap(core, SwapDirection::Down);
            }
            8589934617 | 35184372088930 => {
                let height = self
                    .tree
                    .0
                    .borrow()
                    .height;
                for _ in 0..height {
                    if self
                        .tree
                        .0
                        .borrow()
                        .cursor
                        .current()
                        == 0
                    {
                        break;
                    }
                    self.tree
                        .up(true);
                }
            }
            8589934616 | 35184372088934 => {
                let (height, last) = {
                    let state = self
                        .tree
                        .0
                        .borrow();
                    (
                        state.height,
                        state
                            .items
                            .lines()
                            .len() as u32
                            - 1,
                    )
                };
                for _ in 0..height {
                    if self
                        .tree
                        .0
                        .borrow()
                        .cursor
                        .current()
                        == last
                    {
                        break;
                    }
                    self.tree
                        .down(true);
                }
            }
            103 | 8589934614 => {
                self.tree
                    .select_top();
            }
            71 | 8589934615 => {
                let mut state = self
                    .tree
                    .0
                    .borrow_mut();
                let count = state
                    .items
                    .lines()
                    .len() as u32;
                let height = state.height;
                state
                    .cursor
                    .select_last(count, height);
            }
            116 => {
                let mut state = self
                    .tree
                    .0
                    .borrow_mut();
                let item = state.item(current);
                if item.no_tag {
                    return false;
                }
                if item.tagged {
                    state
                        .item_mut(current)
                        .tagged = false;
                } else {
                    let mut parent = item.parent;
                    let children = item
                        .children
                        .clone();
                    while let Some(id) = parent {
                        let node = state.item_mut(id);
                        node.tagged = false;
                        parent = node.parent;
                    }
                    state.clear_tagged(&children);
                    state
                        .item_mut(current)
                        .tagged = true;
                }
                drop(state);
                if mouse.is_some() {
                    self.tree
                        .down(false);
                }
            }
            84 => {
                let mut state = self
                    .tree
                    .0
                    .borrow_mut();
                for row in 0..state
                    .items
                    .lines()
                    .len()
                {
                    let id = state
                        .items
                        .lines()[row]
                        .item;
                    state
                        .item_mut(id)
                        .tagged = false;
                }
            }
            35184372088948 => {
                let mut state = self
                    .tree
                    .0
                    .borrow_mut();
                for row in 0..state
                    .items
                    .lines()
                    .len()
                {
                    let id = state
                        .items
                        .lines()[row]
                        .item;
                    let item = state.item(id);
                    let should_tag = if let Some(parent) = item.parent {
                        state
                            .item(parent)
                            .no_tag
                    } else {
                        !item.no_tag
                    };
                    state
                        .item_mut(id)
                        .tagged = should_tag;
                }
            }
            79 => {
                {
                    let mut state = self
                        .tree
                        .0
                        .borrow_mut();
                    state
                        .sort_crit
                        .next_order();
                }
                self.tree
                    .rebuild(core);
            }
            114 => {
                {
                    let mut state = self
                        .tree
                        .0
                        .borrow_mut();
                    state
                        .sort_crit
                        .reversed = i32::from(
                        state
                            .sort_crit
                            .reversed
                            == 0,
                    );
                }
                self.tree
                    .rebuild(core);
            }
            8589934621 | 104 | 45 => {
                let target = {
                    let state = self
                        .tree
                        .0
                        .borrow();
                    let item = state.item(current);
                    if line.flat != 0 || !item.expanded {
                        item.parent
                    } else {
                        Some(current)
                    }
                };
                if let Some(target) = target {
                    {
                        let mut state = self
                            .tree
                            .0
                            .borrow_mut();
                        let item = state.item_mut(target);
                        item.expanded = false;
                        let row = item.line;
                        state
                            .cursor
                            .select_row(row);
                    }
                    self.tree
                        .rebuild(core);
                } else {
                    self.tree
                        .up(false);
                }
            }
            8589934622 | 108 | 43 => {
                if line.flat != 0
                    || self
                        .tree
                        .0
                        .borrow()
                        .item(current)
                        .expanded
                {
                    self.tree
                        .down(false);
                } else {
                    self.tree
                        .0
                        .borrow_mut()
                        .item_mut(current)
                        .expanded = true;
                    self.tree
                        .rebuild(core);
                }
            }
            17592186044461 => {
                {
                    let mut state = self
                        .tree
                        .0
                        .borrow_mut();
                    for row in 0..state
                        .items
                        .roots()
                        .len()
                    {
                        let id = state
                            .items
                            .roots()[row];
                        state
                            .item_mut(id)
                            .expanded = false;
                    }
                }
                self.tree
                    .rebuild(core);
            }
            17592186044459 => {
                {
                    let mut state = self
                        .tree
                        .0
                        .borrow_mut();
                    for row in 0..state
                        .items
                        .roots()
                        .len()
                    {
                        let id = state
                            .items
                            .roots()[row];
                        state
                            .item_mut(id)
                            .expanded = true;
                    }
                }
                self.tree
                    .rebuild(core);
            }
            63 | 47 | 35184372088947 => {
                self.tree
                    .0
                    .borrow_mut()
                    .search
                    .set_direction(ModeTreeSearchDirection::Forward);
                self.tree
                    .set_prompt(
                        core,
                        client_key,
                        TreePromptSpec {
                            message: b"(search) ",
                            input: b"",
                            kind: PromptKind::PROMPT_TYPE_SEARCH,
                            flags: PromptFlags::NO_FORMAT,
                        },
                        Box::new(|context, tree, _client, input, key| {
                            TreeSearch::search_callback(context, tree, input, key)
                        }),
                    );
            }
            110 => {
                self.tree
                    .0
                    .borrow_mut()
                    .search
                    .set_direction(ModeTreeSearchDirection::Forward);
                TreeSearch::set_result(core, self.tree);
            }
            78 => {
                self.tree
                    .0
                    .borrow_mut()
                    .search
                    .set_direction(ModeTreeSearchDirection::Backward);
                TreeSearch::set_result(core, self.tree);
            }
            102 => {
                let input = match self
                    .tree
                    .0
                    .borrow()
                    .search
                    .filter()
                {
                    Some(filter) => BString::from(filter),
                    None => BString::default(),
                };
                self.tree
                    .set_prompt(
                        core,
                        client_key,
                        TreePromptSpec {
                            message: b"(filter) ",
                            input: &input,
                            kind: PromptKind::PROMPT_TYPE_SEARCH,
                            flags: PromptFlags::NO_FORMAT,
                        },
                        Box::new(|context, tree, _client, input, key| {
                            TreeSearch::filter_callback(context, tree, input, key)
                        }),
                    );
            }
            99 => {
                self.tree
                    .clear_prompt();
                TreeSearch::clear_filter(core, self.tree);
            }
            118 => {
                {
                    let mut state = self
                        .tree
                        .0
                        .borrow_mut();
                    state.preview = match state.preview {
                        ModeTreePreviewMode::Off => ModeTreePreviewMode::Big,
                        ModeTreePreviewMode::Normal => ModeTreePreviewMode::Off,
                        ModeTreePreviewMode::Big => ModeTreePreviewMode::Normal,
                    };
                }
                self.tree
                    .rebuild(core);
                let mut state = self
                    .tree
                    .0
                    .borrow_mut();
                if state.preview != ModeTreePreviewMode::Off {
                    let height = state.height;
                    state
                        .cursor
                        .scroll_into_view(height);
                }
            }
            _ => {}
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    mod dispatch {
        use super::*;

        /// Given a disabled row, when toggling tags individually or in bulk, then only eligible rows are tagged.
        #[test]
        fn disabled_rows_reject_tagging_and_eligible_rows_toggle() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tree = test_support::tree();
            let disabled = tree.add(None, TreeItem::None, 1, b"disabled", None, true);
            let eligible = tree.add(None, TreeItem::None, 2, b"eligible", None, true);
            tree.build_lines(&core, &[disabled, eligible], 0);
            tree.disable_tag(disabled);
            // When / Then
            for (key, count) in [(Key::from_char('t'), 0), (Key::from_char('t') | KeyModifiers::CTRL, 1)] {
                let mut key = key;
                tree.handle_key(&core, None, &mut key, None, None, None);
                assert_eq!(tree.tagged_count(), count, "key={key:?}");
            }
            tree.set_current(2);
            for count in [0, 1] {
                let mut key = Key::from_char('t');
                tree.handle_key(&core, None, &mut key, None, None, None);
                assert_eq!(tree.tagged_count(), count, "eligible row toggle");
            }
        }

        /// A standalone tree with two visible rows, one of which has a shortcut.
        fn two_rows(core: &CoreState) -> ModeTree {
            let tree = test_support::tree();
            let first = tree.add(None, TreeItem::None, 1, b"first", None, true);
            let second = tree.add(None, TreeItem::None, 2, b"second", None, true);
            tree.build_lines(core, &[first, second], 0);
            let mut state = tree
                .0
                .borrow_mut();
            state.width = 20;
            state
                .item_mut(second)
                .key = Key::from_char('2');
            drop(state);
            tree
        }

        /// Given no rows, when any key arrives, then the mode finishes and consumes the key.
        #[test]
        fn empty_lists_finish_and_consume_input() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tree = test_support::tree();
            let mut key = Key::from_char('j');
            // When
            let finished = tree.handle_key(&core, None, &mut key, None, None, None);
            // Then
            assert!(finished, "empty mode must finish");
            assert_eq!(key, Key::NONE, "empty mode must consume the key");
        }

        /// Given two rows, when navigation reaches either edge, then it wraps without exiting.
        #[test]
        fn navigation_wraps_at_both_edges() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tree = two_rows(&core);
            // When / Then
            for (input, expected) in [('k', "second"), ('j', "first"), ('j', "second"), ('j', "first")] {
                let mut key = Key::from_char(input);
                assert!(!tree.handle_key(&core, None, &mut key, None, None, None), "input {input}");
                assert_eq!(tree.current_name(), BString::from(expected), "input {input}");
            }
        }

        /// Given row shortcuts, when a shortcut is pressed, then its row is selected and Enter is forwarded.
        #[test]
        fn row_shortcuts_select_and_forward_enter() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tree = two_rows(&core);
            let mut key = Key::from_char('2');
            // When
            let finished = tree.handle_key(&core, None, &mut key, None, None, None);
            // Then
            assert!(!finished, "a shortcut must not exit the mode");
            assert_eq!(tree.current_name(), BString::from("second"), "shortcut row");
            assert_eq!(key, Key::from_char('\r'), "shortcut must become Enter");
        }

        /// Given two rows, when moving and tagging, then only the selected row is tagged and T clears it.
        #[test]
        fn navigation_and_tagging_preserve_the_selected_row() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tree = two_rows(&core);
            // When
            for input in ['j', 't'] {
                let mut key = Key::from_char(input);
                assert!(!tree.handle_key(&core, None, &mut key, None, None, None));
            }
            // Then
            assert_eq!(tree.current_name(), BString::from("second"), "selected row");
            assert_eq!(tree.tagged_count(), 1, "exactly the selected row must be tagged");
            let mut key = Key::from_char('T');
            assert!(!tree.handle_key(&core, None, &mut key, None, None, None));
            assert_eq!(tree.tagged_count(), 0, "T must clear all tags");
        }
    }

    #[test]
    fn negative_pane_offset_does_not_wrap() {
        assert_eq!(add_pane_offset(5, -2), 3);
        assert_eq!(add_pane_offset(1, -4), 0);
        assert_eq!(add_pane_offset(3, 2), 5);
    }
}

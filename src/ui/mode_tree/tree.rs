use super::*;

#[path = "draw.rs"]
mod draw;
#[path = "help.rs"]
mod help;
#[path = "items.rs"]
mod items;
#[path = "keys.rs"]
mod keys;
#[path = "navigation.rs"]
mod navigation;
#[path = "prompt.rs"]
mod prompt;
#[path = "search.rs"]
mod search;

pub(crate) use draw::TreeDraw;
use help::TreeHelp;
pub(super) use items::TreeItems;
pub(crate) use items::object_tag;
use keys::TreeKeys;
pub(super) use navigation::TreeCursor;
use prompt::TreePrompt;
pub(super) use search::TreeSearch;
pub(crate) use search::literal_matches;

/// Shared tree storage; delayed completions retain storage, not the live mode.
#[derive(Clone)]
pub struct ModeTree(Rc<RefCell<ModeTreeState>>, Rc<StdCell<Option<ModeId>>>, TreeModeCallbacks);

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// An empty standalone tree with a two-row viewport and no live mode.
    pub(crate) fn tree() -> ModeTree {
        ModeTree(
            Rc::new(RefCell::new(ModeTreeState {
                zoomed: 0,
                pane: ModePane::default(),
                menu: &[],
                sort_crit: SortCriteria {
                    order: crate::ui::sort::SortOrder::SORT_END,
                    reversed: 0,
                    order_seq: &[],
                },
                view_name: None,
                items: TreeItems::default(),
                cursor: TreeCursor::default(),
                width: 0,
                height: 2,
                screen: Rc::default(),
                prompt: None,
                prompt_client: None,
                prompt_cx: 0,
                prompt_top: 0,
                preview: ModeTreePreviewMode::Off,
                search: TreeSearch::new(None),
                help: 0,
            })),
            Rc::new(StdCell::new(None)),
            TreeModeCallbacks::new::<crate::ui::window_customize::CustomizeModeState>(),
        )
    }

    pub(crate) fn row_names(tree: &ModeTree) -> Vec<BString> {
        let state = tree
            .0
            .borrow();
        state
            .items
            .snapshot_nodes()
            .into_iter()
            .map(|id| {
                state
                    .item(id)
                    .name
                    .clone()
            })
            .collect()
    }
}

#[derive(Clone)]
struct WeakModeTree(Weak<RefCell<ModeTreeState>>, Weak<StdCell<Option<ModeId>>>, TreeModeCallbacks);

impl WeakModeTree {
    fn upgrade(&self) -> Option<ModeTree> {
        Some(ModeTree(
            self.0
                .upgrade()?,
            self.1
                .upgrade()?,
            self.2,
        ))
    }
}

impl ModeTree {
    pub(crate) fn for_mode<T: TreeMode>(
        context: &ModeCtx<'_>,
        arguments: Option<&Args>,
        menu: &'static [(&'static [u8], Key)],
    ) -> Self {
        context
            .core()
            .with_registry(|registry| {
                let pane = registry
                    .pane(context.pane_key())
                    .expect("initializing mode pane");
                Self::new::<T>(context.core(), context.id(), pane, arguments, menu)
            })
    }

    pub(crate) fn pane_handle(&self) -> ModePane {
        self.0
            .borrow()
            .pane
    }

    pub fn new<T: TreeMode>(
        core: &CoreState,
        mode: ModeId,
        pane: &Pane,
        arguments: Option<&Args>,
        menu: &'static [(&'static [u8], Key)],
    ) -> Self {
        let callbacks = TreeModeCallbacks::new::<T>();
        let preview = if !callbacks.has_preview {
            ModeTreePreviewMode::Off
        } else if arguments.is_some_and(|arguments| arguments.flag_count(b'N') > 1) {
            ModeTreePreviewMode::Big
        } else if arguments.is_some_and(|arguments| arguments.flag_count(b'N') != 0) {
            ModeTreePreviewMode::Off
        } else {
            ModeTreePreviewMode::Normal
        };
        let order = {
            if let Some(order) = arguments.and_then(|arguments| arguments.get(b'O')) {
                sort_order_from_string(order)
            } else {
                sort_order_from_string(b"")
            }
        };
        let state = ModeTreeState {
            zoomed: 0,
            pane: ModePane::new(pane),
            menu,
            sort_crit: SortCriteria {
                order,
                reversed: arguments.is_some_and(|arguments| arguments.flag_count(b'r') != 0) as i32,
                order_seq: &[],
            },
            view_name: None,
            items: TreeItems::default(),
            cursor: TreeCursor::default(),
            width: 0,
            height: 0,
            screen: Rc::default(),
            prompt: None,
            prompt_client: None,
            prompt_cx: 0,
            prompt_top: 0,
            preview,
            search: TreeSearch::new(arguments.and_then(|arguments| arguments.get(b'f'))),
            help: 0,
        };
        {
            let mut screen = state
                .screen
                .borrow_mut();
            let grid = pane
                .base()
                .grid();
            screen.init(core, grid.width, grid.height, 0);
            screen
                .mode
                .remove(ScreenMode::CURSOR);
        }
        Self(Rc::new(RefCell::new(state)), Rc::new(StdCell::new(Some(mode))), callbacks)
    }
}
impl ModeTree {
    pub fn zoom(&self, core: &CoreState, arguments: Option<&Args>) {
        if !arguments.is_some_and(|arguments| arguments.flag_count(b'Z') != 0) {
            self.0
                .borrow_mut()
                .zoomed = -1;
            return;
        }
        let pane_key = self
            .pane_handle()
            .key()
            .expect("mode pane key");
        let (window_key, zoomed) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("mode pane");
            let window_key = pane
                .window_key()
                .expect("mode window key");
            let window = registry
                .window(window_key)
                .expect("mode window");
            (window_key, window.flags & WINDOW_ZOOMED)
        });
        self.0
            .borrow_mut()
            .zoomed = zoomed;
        if zoomed == 0 && window_zoom(core, pane_key) {
            crate::app::server_actions::ServerActions::new(core).redraw_window(window_key);
        }
    }
    pub fn close(&self, core: &CoreState) {
        let (pane, unzoom) = {
            let state = self
                .0
                .borrow_mut();
            self.1
                .set(None);
            (state.pane, state.zoomed == 0)
        };
        if unzoom {
            let window = core.with_registry(|registry| {
                registry
                    .pane(
                        pane.key()
                            .expect("mode tree pane key"),
                    )
                    .expect("mode tree pane disappeared")
                    .window_key()
                    .expect("mode tree window key")
            });
            crate::app::server_actions::ServerActions::new(core).unzoom_window(window);
        }
        self.clear_prompt();
        // Releasing items can return client pins to the registry.
        let items = mem::take(
            &mut self
                .0
                .borrow_mut()
                .items,
        );
        drop(items);
        self.screen()
            .borrow_mut()
            .free();
    }

    pub fn resize(&self, core: &CoreState, width: u32, height: u32) {
        self.screen()
            .borrow_mut()
            .resize(width, height, false);
        self.rebuild(core);
        self.draw(core);
        self.mark_redraw(core);
    }

    /// Rebuilds a delayed completion only while its exact mode instance still exists.
    pub fn refresh_if_live(&self, core: &CoreState) -> bool {
        if !self.is_live(core) {
            return false;
        }
        self.rebuild(core);
        self.draw(core);
        self.mark_redraw(core);
        true
    }

    pub fn is_live(&self, core: &CoreState) -> bool {
        self.with_mode(core, |_, _| ())
            .is_some()
    }

    pub(crate) fn mark_redraw(&self, core: &CoreState) {
        let pane = {
            let state = self
                .0
                .borrow();
            if self
                .1
                .get()
                .is_none()
            {
                return;
            }
            state.pane
        };
        let key = pane
            .key
            .expect("mode tree pane key");
        self.with_mode(core, |context, _| {
            context
                .core()
                .with_registry_mut(|registry| {
                    if let Some(pane) = registry.pane_mut(key) {
                        pane.flags
                            .insert(crate::mux::window::PaneFlags::REDRAW);
                    }
                });
        });
    }

    /// The callback must not re-enter the registry, options, modes, formatting or I/O.
    pub(crate) fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        let screen = self.screen();
        read(&screen.borrow())
    }

    /// Mutably lends the screen under the same callback contract as `with_screen`.
    pub(crate) fn with_screen_mut<R>(&self, write: impl FnOnce(&mut Screen) -> R) -> R {
        let screen = self.screen();
        write(&mut screen.borrow_mut())
    }

    /// The screen has its own borrow so preview callbacks can read the tree's state.
    pub(super) fn screen(&self) -> Rc<RefCell<Screen>> {
        Rc::clone(
            &self
                .0
                .borrow()
                .screen,
        )
    }

    fn downgrade(&self) -> WeakModeTree {
        WeakModeTree(Rc::downgrade(&self.0), Rc::downgrade(&self.1), self.2)
    }

    fn with_mode<R>(
        &self,
        core: &CoreState,
        callback: impl FnOnce(&mut ModeCtx<'_>, TreeModeCallbacks) -> R,
    ) -> Option<R> {
        // Routing is separate from the screen that a reentrant draw may already borrow.
        let mode = self
            .1
            .get()?;
        core.modes()
            .with_mode(mode, |context| callback(context, self.2))
    }

    pub fn add(
        &self,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        tag: u64,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: i32,
    ) -> TreeNodeId {
        self.0
            .borrow_mut()
            .items
            .add(parent, itemdata, tag, name, text, expanded)
    }

    pub fn set_view_name(&self, name: &[u8]) {
        self.0
            .borrow_mut()
            .view_name = Some(BString::from(name));
    }

    pub fn draw_as_parent(&self, item: TreeNodeId) {
        self.0
            .borrow_mut()
            .item_mut(item)
            .draw_as_parent = 1;
    }

    pub fn disable_tag(&self, item: TreeNodeId) {
        self.0
            .borrow_mut()
            .item_mut(item)
            .no_tag = 1;
    }

    pub fn align(&self, item: TreeNodeId, align: i32) {
        self.0
            .borrow_mut()
            .item_mut(item)
            .align = align;
    }

    pub fn remove(&self, item: TreeNodeId) {
        self.0
            .borrow_mut()
            .items
            .remove(item);
    }

    pub fn up(&self, wrap: bool) {
        let mut state = self
            .0
            .borrow_mut();
        let count = state
            .items
            .lines()
            .len() as u32;
        let height = state.height;
        state
            .cursor
            .up(count, height, wrap);
    }

    pub fn down(&self, wrap: bool) -> bool {
        let mut state = self
            .0
            .borrow_mut();
        let count = state
            .items
            .lines()
            .len() as u32;
        let height = state.height;
        state
            .cursor
            .down(count, height, wrap)
    }

    fn swap(&self, core: &CoreState, direction: i32) {
        let (swap_with, current, other, mut sort) = {
            let state = self
                .0
                .borrow();
            if !self
                .2
                .has_swap
            {
                return;
            }
            let current_depth = state
                .line(
                    state
                        .cursor
                        .current(),
                )
                .depth;
            let mut swap_with = state
                .cursor
                .current();
            let swap_depth = loop {
                if direction < 0 && swap_with < (-direction) as u32 {
                    return;
                }
                if direction > 0
                    && swap_with + direction as u32
                        >= state
                            .items
                            .lines()
                            .len() as u32
                {
                    return;
                }
                swap_with = if direction >= 0 {
                    swap_with + direction as u32
                } else {
                    swap_with - (-direction) as u32
                };
                let depth = state
                    .line(swap_with)
                    .depth;
                if depth <= current_depth {
                    break depth;
                }
            };
            if swap_depth != current_depth {
                return;
            }
            let current = state
                .item(
                    state
                        .line(
                            state
                                .cursor
                                .current(),
                        )
                        .item,
                )
                .itemdata
                .clone();
            let other = state
                .item(
                    state
                        .line(swap_with)
                        .item,
                )
                .itemdata
                .clone();
            (swap_with, current, other, state.sort_crit)
        };
        let result = self
            .with_mode(core, |context, callbacks| (callbacks.swap)(context, self, current, other, &mut sort))
            .flatten();
        let swapped = result.is_some_and(|result| result != 0);
        {
            let mut state = self
                .0
                .borrow_mut();
            state.sort_crit = sort;
            if swapped {
                state
                    .cursor
                    .select_row(swap_with);
            }
        }
        if swapped {
            self.rebuild(core);
        }
    }

    pub fn current_item(&self) -> TreeItem {
        let state = self
            .0
            .borrow();
        if state
            .items
            .lines()
            .is_empty()
        {
            return TreeItem::None;
        }
        state
            .item(
                state
                    .line(
                        state
                            .cursor
                            .current(),
                    )
                    .item,
            )
            .itemdata
            .clone()
    }

    pub fn current_name(&self) -> BString {
        let state = self
            .0
            .borrow();
        state
            .item(
                state
                    .line(
                        state
                            .cursor
                            .current(),
                    )
                    .item,
            )
            .name
            .clone()
    }

    pub fn select_top(&self) {
        self.0
            .borrow_mut()
            .cursor
            .select_top();
    }

    pub fn expand_current(&self, core: &CoreState) {
        let changed = {
            let mut state = self
                .0
                .borrow_mut();
            let id = state
                .line(
                    state
                        .cursor
                        .current(),
                )
                .item;
            let node = state.item_mut(id);
            let changed = node.expanded == 0;
            node.expanded = 1;
            changed
        };
        if changed {
            self.rebuild(core);
        }
    }

    fn line_for_tag(&self, tag: u64) -> Option<u32> {
        self.0
            .borrow()
            .items
            .line_for_tag(tag)
    }

    pub fn expand(&self, core: &CoreState, tag: u64) {
        let Some(line) = self.line_for_tag(tag) else {
            return;
        };
        let changed = {
            let mut state = self
                .0
                .borrow_mut();
            let id = state
                .line(line)
                .item;
            let node = state.item_mut(id);
            let changed = node.expanded == 0;
            node.expanded = 1;
            changed
        };
        if changed {
            self.rebuild(core);
        }
    }

    pub fn set_current(&self, tag: u64) -> bool {
        let found = self.line_for_tag(tag);
        let mut state = self
            .0
            .borrow_mut();
        let count = state
            .items
            .lines()
            .len() as u32;
        let height = state.height;
        state
            .cursor
            .select_tag(found, count, height)
    }

    pub fn tagged_count(&self) -> u32 {
        self.0
            .borrow()
            .items
            .tagged_count()
    }

    pub fn each_tagged(&self, mut callback: impl FnMut(TreeItem), include_current: bool) {
        let tagged = self
            .0
            .borrow()
            .items
            .tagged_snapshot();
        // A callback may rebuild or close the tree; never borrow while visiting it.
        if !tagged.is_empty() {
            for item in tagged {
                callback(item);
            }
        } else if include_current {
            callback(self.current_item());
        }
    }

    fn build_lines(&self, core: &CoreState, items: &[TreeNodeId], depth: u32) {
        let flat = self
            .0
            .borrow_mut()
            .items
            .enter_depth(items, depth);
        for (index, id) in items
            .iter()
            .copied()
            .enumerate()
        {
            let (line, expanded, children, item) = self
                .0
                .borrow_mut()
                .items
                .push_line(id, depth, index + 1 == items.len(), flat);
            if expanded {
                self.build_lines(core, &children, depth + 1);
            }
            let key = self
                .with_mode(core, |context, callbacks| (callbacks.key)(context, self, item, line))
                .flatten();
            self.0
                .borrow_mut()
                .items
                .assign_key(core.utf8(), id, line, key);
        }
    }

    fn set_height(&self, core: &CoreState) {
        let screen = self.screen();
        let screen_y = screen
            .borrow()
            .grid()
            .height;
        let height = self
            .with_mode(core, |context, callbacks| (callbacks.height)(context, self, screen_y))
            .flatten();
        let mut state = self
            .0
            .borrow_mut();
        if let Some(height) = height {
            if height < screen_y {
                state.height = screen_y - height;
            }
        } else if state.preview == ModeTreePreviewMode::Normal {
            state.height = (screen_y / 3) * 2;
            if state.height
                > state
                    .items
                    .lines()
                    .len() as u32
            {
                state.height = screen_y / 2;
            }
            if state.height < 10 {
                state.height = screen_y;
            }
        } else if state.preview == ModeTreePreviewMode::Big {
            state.height = (screen_y / 4)
                .min(
                    state
                        .items
                        .lines()
                        .len() as u32,
                )
                .max(2);
        } else {
            state.height = screen_y;
        }
        // BIG preview can be two rows tall in a one-row pane.
        if screen_y.wrapping_sub(state.height) < 2 {
            state.height = screen_y;
        }
    }

    pub fn rebuild(&self, core: &CoreState) {
        let (mut tag, mut sort, filter) = {
            let mut state = self
                .0
                .borrow_mut();
            let tag = if state
                .items
                .lines()
                .is_empty()
            {
                u64::MAX
            } else {
                state
                    .item(
                        state
                            .line(
                                state
                                    .cursor
                                    .current(),
                            )
                            .item,
                    )
                    .tag
            };
            state
                .items
                .begin_rebuild();
            (
                tag,
                state.sort_crit,
                state
                    .search
                    .filter()
                    .map(BString::from),
            )
        };
        self.with_mode(core, |context, callbacks| (callbacks.sort)(context, self, &mut sort));
        self.0
            .borrow_mut()
            .sort_crit = sort;
        let filter = filter
            .as_ref()
            .map(|filter| filter.as_bstr());
        self.with_mode(core, |context, callbacks| (callbacks.build)(context, self, &mut sort, &mut tag, filter));
        let no_matches = {
            let mut state = self
                .0
                .borrow_mut();
            state.sort_crit = sort;
            let no_matches = state
                .items
                .roots()
                .is_empty();
            state
                .search
                .set_no_matches(no_matches);
            if no_matches {
                state
                    .items
                    .clear_nodes();
            }
            no_matches
        };
        if no_matches {
            self.with_mode(core, |context, callbacks| {
                (callbacks.build)(context, self, &mut sort, &mut tag, None)
            });
            self.0
                .borrow_mut()
                .sort_crit = sort;
        }
        let roots = self
            .0
            .borrow_mut()
            .items
            .finish_rebuild();
        self.build_lines(core, &roots, 0);
        {
            let state = self
                .0
                .borrow();
            if !state
                .items
                .lines()
                .is_empty()
                && tag == u64::MAX
            {
                tag = state
                    .item(
                        state
                            .line(
                                state
                                    .cursor
                                    .current(),
                            )
                            .item,
                    )
                    .tag;
            }
        }
        self.set_current(tag);
        let has_preview = {
            let mut state = self
                .0
                .borrow_mut();
            let (width, height) = {
                let screen = state
                    .screen
                    .borrow();
                let grid = screen.grid();
                (grid.width, grid.height)
            };
            state.width = width;
            if state.preview == ModeTreePreviewMode::Off {
                state.height = height;
            }
            state.preview != ModeTreePreviewMode::Off
        };
        if has_preview {
            self.set_height(core);
        }
        let mut state = self
            .0
            .borrow_mut();
        let height = state.height;
        state
            .cursor
            .scroll_into_view(height);
    }

    pub fn draw(&self, core: &CoreState) {
        self.with_mode(core, |context, _| {
            TreeDraw::new(self).draw(context.core(), context.pane_key(), context.window_owner());
        });
    }

    pub(crate) fn draw_waiting(&self, core: &CoreState, editor_pid: Option<i32>) {
        let Some(pid) = editor_pid else { return };
        let waiting;
        let text: &[u8] = if pid == -1 {
            b"WAITING FOR EDITOR"
        } else {
            waiting = format!("WAITING FOR EDITOR (PID {pid})");
            waiting.as_bytes()
        };
        let box_width = (text.len() + 4) as u32;
        let box_height = 3;
        // This writer has no pane target or callbacks, so screen mutation cannot re-enter the tree.
        let screen = self.screen();
        let mut screen = screen.borrow_mut();
        let grid = screen.grid();
        let (width, height) = (grid.width, grid.height);
        if width < box_width || height < box_height {
            return;
        }
        let x = (width - box_width) / 2;
        let y = (height - box_height) / 2;
        let text_x = x + (box_width - text.len() as u32) / 2;
        let cell = grid_default_cell;
        let mut writer = ScreenWriter::start(core, &mut screen);
        writer.cursor_move(Some(x), Some(y), false);
        screen_write_box(&mut writer, box_width, box_height, BoxLines::BOX_LINES_DEFAULT, Some(&cell), None);
        writer.cursor_move(Some(x + 1), Some(y + 1), false);
        writer.clear_character(box_width - 2, cell.background);
        writer.cursor_move(Some(text_x), Some(y + 1), false);
        writer.nputs_bytes((box_width - 2) as isize, &cell, text);
        writer.finish();
    }

    pub(crate) fn handle_key(
        &self,
        core: &CoreState,
        client: Option<crate::mux::model::ClientKey>,
        key: &mut Key,
        mouse: Option<&mut MouseEvent>,
        x_out: Option<&mut u32>,
        y_out: Option<&mut u32>,
    ) -> bool {
        TreeKeys::new(self).key(core, client, key, mouse, x_out, y_out)
    }

    pub fn clear_prompt(&self) {
        TreePrompt::new(self).clear_prompt();
    }

    pub fn has_prompt(&self) -> bool {
        self.0
            .borrow()
            .prompt
            .is_some()
    }

    /// Checks prompt identity without delaying its release callbacks.
    pub(super) fn same_prompt(&self, prompt: &Weak<RefCell<Prompt>>) -> bool {
        self.0
            .borrow()
            .prompt
            .as_ref()
            .is_some_and(|current| prompt.ptr_eq(&Rc::downgrade(current)))
    }

    pub fn set_prompt(
        &self,
        core: &CoreState,
        client: Option<crate::mux::model::ClientKey>,
        prompt: &[u8],
        input: &[u8],
        prompt_type: PromptKind,
        flags: i32,
        input_callback: ModeTreePromptCallback,
    ) {
        self.with_mode(core, |context, _| {
            TreePrompt::new(self).set_prompt(
                context.core(),
                client,
                prompt,
                input,
                prompt_type,
                flags,
                input_callback,
            );
        });
    }

    pub fn run_command(
        core: &CoreState,
        client: Option<crate::mux::model::ClientKey>,
        target: Option<&FindState>,
        template: &[u8],
        name: &[u8],
    ) {
        let command = template_replace(c_string_bytes(template), c_string_bytes(name), 1);
        if !command.is_empty() {
            let state = Rc::new(QueueState::new(core, target, None, QueueStateFlags::empty()));
            if let Err(error) = cmd_parse_and_append(core, &command, None, client, Some(state))
                && client.is_some()
            {
                let mut error = std::ffi::CString::from(error).into_bytes();
                if let Some(first) = error.first_mut() {
                    first.make_ascii_uppercase();
                }
                status_message_set(core, client, -1, 1, 0, 0, |message| message.bytes(&error));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod routing {
        use super::*;
        use crate::runtime::deadline::ModeInstance;
        use crate::runtime::slots::GenerationalKey;

        /// Given an expired mode identity and borrowed screen storage, when routing a callback,
        /// then dispatch does not borrow the storage or invoke the callback.
        #[test]
        fn expired_modes_do_not_borrow_screen_storage() {
            // Given
            let core = crate::app::core::test_core();
            let tree = test_support::tree();
            tree.1
                .set(Some(ModeId {
                    pane: PaneKey::from_parts(1, 1).unwrap(),
                    instance: ModeInstance::new(1).unwrap(),
                }));
            let _screen_storage = tree
                .0
                .borrow_mut();
            let mut invoked = false;

            // When
            let result = tree.with_mode(&core, |_, _| invoked = true);

            // Then
            assert_eq!(result, None, "an expired mode must not dispatch");
            assert!(!invoked, "the callback must remain untouched");
        }

        /// Given shared delayed-completion handles, when the mode closes, then every handle sees it closed.
        #[test]
        fn closing_invalidates_all_completion_handles() {
            // Given
            let core = crate::app::core::test_core();
            let tree = test_support::tree();
            tree.1
                .set(Some(ModeId {
                    pane: PaneKey::from_parts(1, 1).unwrap(),
                    instance: ModeInstance::new(1).unwrap(),
                }));
            tree.0
                .borrow_mut()
                .zoomed = -1;
            let completion = tree.downgrade();

            // When
            tree.close(&core);

            // Then
            let completion = completion
                .upgrade()
                .expect("tree storage is retained");
            assert!(
                completion
                    .1
                    .get()
                    .is_none(),
                "closing must clear the shared routing identity"
            );
            assert!(!completion.is_live(&core), "a retained completion must not revive the mode");
        }
    }
}

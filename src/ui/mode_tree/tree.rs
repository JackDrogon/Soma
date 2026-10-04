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

    pub(crate) fn new<T: TreeMode>(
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
            zoomed: Some(false),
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
            screen: Rc::new(RefCell::new(Some(Box::default()))),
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
            let screen = screen
                .as_deref_mut()
                .expect("mode screen is with its writer");
            let grid = pane
                .base()
                .grid();
            screen.init(core, grid.width(), grid.height(), 0);
            screen.remove_mode(ScreenMode::CURSOR);
        }
        Self(Rc::new(RefCell::new(state)), Rc::new(StdCell::new(Some(mode))), callbacks)
    }
}
impl ModeTree {
    pub(crate) fn zoom(&self, core: &CoreState, arguments: Option<&Args>) {
        if !arguments.is_some_and(|arguments| arguments.flag_count(b'Z') != 0) {
            self.0
                .borrow_mut()
                .zoomed = None;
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
            (
                window_key,
                window
                    .flags()
                    .contains(crate::mux::window::WindowFlags::ZOOMED),
            )
        });
        self.0
            .borrow_mut()
            .zoomed = Some(zoomed);
        if !zoomed
            && core
                .windows()
                .zoom(pane_key)
        {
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
            (state.pane, state.zoomed == Some(false))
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
        self.with_screen_mut(Screen::free);
    }

    pub fn resize(&self, core: &CoreState, width: u32, height: u32) {
        self.with_screen_mut(|screen| screen.resize(width, height, false));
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
                        pane.insert_flags(crate::mux::window::PaneFlags::REDRAW);
                    }
                });
        });
    }

    /// The callback must not re-enter the registry, options, modes, formatting or I/O.
    pub(crate) fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        let screen = self.screen();
        read(
            screen
                .borrow()
                .as_deref()
                .expect("mode screen is with its writer"),
        )
    }

    /// Mutably lends the screen under the same callback contract as `with_screen`.
    pub(crate) fn with_screen_mut<R>(&self, write: impl FnOnce(&mut Screen) -> R) -> R {
        let screen = self.screen();
        write(
            screen
                .borrow_mut()
                .as_deref_mut()
                .expect("mode screen is with its writer"),
        )
    }

    pub(crate) fn with_screen_slot<R>(&self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        let screen = self.screen();
        access(&mut screen.borrow_mut())
    }

    /// The screen has its own borrow so preview callbacks can read the tree's state.
    pub(super) fn screen(&self) -> Rc<RefCell<Option<Box<Screen>>>> {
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

    pub(crate) fn add(
        &self,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        tag: u64,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: bool,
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
            .draw_as_parent = true;
    }

    pub fn disable_tag(&self, item: TreeNodeId) {
        self.0
            .borrow_mut()
            .item_mut(item)
            .no_tag = true;
    }

    pub(crate) fn align(&self, item: TreeNodeId, align: Align) {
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

    fn swap(&self, core: &CoreState, direction: SwapDirection) {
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
                swap_with = match direction {
                    SwapDirection::Up if swap_with == 0 => return,
                    SwapDirection::Up => swap_with - 1,
                    SwapDirection::Down
                        if swap_with + 1
                            >= state
                                .items
                                .lines()
                                .len() as u32 =>
                    {
                        return;
                    }
                    SwapDirection::Down => swap_with + 1,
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
            let changed = !node.expanded;
            node.expanded = true;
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
            let changed = !node.expanded;
            node.expanded = true;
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
        let screen_y = self.with_screen(|screen| {
            screen
                .grid()
                .height()
        });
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
                let screen = screen
                    .as_deref()
                    .expect("mode screen is with its writer");
                let grid = screen.grid();
                (grid.width(), grid.height())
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

    /// Draws the waiting box while an editor runs. An editor handle exists only after its pane has spawned, so
    /// C's pid-less "WAITING FOR EDITOR" variant is never shown.
    pub(crate) fn draw_waiting(&self, core: &CoreState, editor_pid: Option<i32>) {
        let Some(pid) = editor_pid else { return };
        let waiting = format!("WAITING FOR EDITOR (PID {pid})");
        let text = waiting.as_bytes();
        let box_width = (text.len() + 4) as u32;
        let box_height = 3;
        // This writer has no pane target or callbacks, so screen mutation cannot re-enter the tree.
        let screen = self.screen();
        let mut screen = screen.borrow_mut();
        let screen = screen
            .as_deref_mut()
            .expect("mode screen is with its writer");
        let grid = screen.grid();
        let (width, height) = (grid.width(), grid.height());
        if width < box_width || height < box_height {
            return;
        }
        let x = (width - box_width) / 2;
        let y = (height - box_height) / 2;
        let text_x = x + (box_width - text.len() as u32) / 2;
        let cell = GRID_DEFAULT_CELL;
        let mut writer = ScreenWriter::start(core, screen);
        writer.cursor_move(Some(x), Some(y), false);
        writer.draw_box(box_width, box_height, BoxLines::BOX_LINES_DEFAULT, Some(&cell), None);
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

    pub(crate) fn set_prompt(
        &self,
        core: &CoreState,
        client: Option<crate::mux::model::ClientKey>,
        spec: TreePromptSpec<'_>,
        input_callback: ModeTreePromptCallback,
    ) {
        self.with_mode(core, |context, _| {
            TreePrompt::new(self).set_prompt(context.core(), client, spec, input_callback);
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
                status_message_plain(core, client, |message| message.bytes(&error));
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// An empty standalone tree with a two-row viewport and no live mode.
    pub(crate) fn tree() -> ModeTree {
        ModeTree(
            Rc::new(RefCell::new(ModeTreeState {
                zoomed: Some(false),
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
                screen: Rc::new(RefCell::new(Some(Box::default()))),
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

#[cfg(test)]
mod tests {
    use super::*;

    mod rendering_state {
        use super::*;
        use crate::runtime::slots::GenerationalKey;
        use crate::terminal::grid::GridStringFlags;

        /// Given open and closed parents, when rendered, then numeric expansion formats keep the +/- glyphs.
        #[test]
        fn expansion_formats_keep_their_branch_glyphs_and_visible_children() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            for expanded in [false, true] {
                let tree = test_support::tree();
                let parent = tree.add(None, TreeItem::None, 1, b"root", None, expanded);
                tree.add(Some(parent), TreeItem::None, 2, b"child", None, true);
                tree.build_lines(core, &[parent], 0);
                tree.with_screen_mut(|screen| screen.init(core, 30, 2, 0));
                tree.0
                    .borrow_mut()
                    .width = 30;
                // When
                TreeDraw::new(&tree).draw(core, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow);
                // Then
                let row = tree.with_screen_mut(|screen| {
                    screen
                        .grid()
                        .string_cells(0, 0, 30, None, GridStringFlags::empty(), None)
                });
                let branch = if expanded { b"- root" } else { b"+ root" };
                assert!(
                    row.windows(6)
                        .any(|bytes| bytes == branch),
                    "expanded={expanded}, row={row:?}"
                );
                assert_eq!(tree.set_current(2), expanded, "hidden children must not be selectable");
            }
        }

        /// Given unequal window names, when aligned or left unaligned, then their ending columns match only when aligned.
        #[test]
        fn aligned_names_share_the_same_ending_column() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            for align in [Align::Default, Align::Right] {
                let tree = test_support::tree();
                let short = tree.add(None, TreeItem::None, 1, b"a", None, true);
                let long = tree.add(None, TreeItem::None, 2, b"longer", None, true);
                tree.align(short, align);
                tree.align(long, align);
                tree.build_lines(core, &[short, long], 0);
                tree.with_screen_mut(|screen| screen.init(core, 30, 2, 0));
                tree.0
                    .borrow_mut()
                    .width = 30;
                // When
                TreeDraw::new(&tree).draw(core, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow);
                // Then
                let rows = tree.with_screen_mut(|screen| {
                    [0, 1].map(|row| {
                        screen
                            .grid()
                            .string_cells(0, row, 30, None, GridStringFlags::empty(), None)
                    })
                });
                let short_end = rows[0]
                    .iter()
                    .position(|byte| *byte == b'a')
                    .unwrap()
                    + 1;
                let long_end = rows[1]
                    .windows(6)
                    .position(|bytes| bytes == b"longer")
                    .unwrap()
                    + 6;
                assert_eq!(long_end - short_end, if align == Align::Default { 5 } else { 0 }, "rows={rows:?}");
            }
        }

        /// Given a child preview row, when marked to draw as its parent, then the preview title uses the parent's name.
        #[test]
        fn child_preview_uses_its_parent_title() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            let tree = test_support::tree();
            let parent = tree.add(None, TreeItem::None, 1, b"parent", None, true);
            let child = tree.add(Some(parent), TreeItem::None, 2, b"child", None, true);
            tree.draw_as_parent(child);
            tree.build_lines(core, &[parent], 0);
            tree.set_current(2);
            tree.with_screen_mut(|screen| screen.init(core, 40, 12, 0));
            {
                let mut state = tree
                    .0
                    .borrow_mut();
                state.width = 40;
                state.preview = ModeTreePreviewMode::Normal;
            }
            // When
            TreeDraw::new(&tree).draw(core, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow);
            // Then
            let title = tree.with_screen_mut(|screen| {
                screen
                    .grid()
                    .string_cells(0, 2, 40, None, GridStringFlags::empty(), None)
            });
            assert!(
                title
                    .windows(8)
                    .any(|bytes| bytes == b" parent "),
                "title={title:?}"
            );
            assert!(
                !title
                    .windows(5)
                    .any(|bytes| bytes == b"child"),
                "title={title:?}"
            );
        }
    }

    mod zoom_lifecycle {
        use super::*;
        use crate::mux::window::WindowFlags;

        /// Given requested or pre-existing zoom, when the tree exits, then only tree-owned zoom is undone.
        #[test]
        fn exiting_preserves_only_preexisting_zoom() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            for (requested, already_zoomed) in [(false, false), (false, true), (true, false), (true, true)] {
                // Given
                let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
                let core = fixture.core();
                let pane = fixture.pane();
                let window = core.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
                core.panes()
                    .add(window, Some(pane), 0, Default::default());
                if already_zoomed {
                    assert!(
                        core.windows()
                            .zoom(pane)
                    );
                }
                let mode = ModeId {
                    pane,
                    instance: core.new_mode_instance(),
                };
                let tree = core.with_registry(|registry| {
                    ModeTree::new::<crate::ui::window_customize::CustomizeModeState>(
                        core,
                        mode,
                        registry
                            .pane(pane)
                            .unwrap(),
                        None,
                        &[],
                    )
                });
                let mut arguments = Args::default();
                if requested {
                    arguments.set(b'Z', None, false);
                }
                // When
                tree.zoom(core, Some(&arguments));
                assert_eq!(
                    core.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                    }),
                    requested || already_zoomed
                );
                tree.close(core);
                // Then
                assert_eq!(
                    core.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                    }),
                    already_zoomed,
                    "requested={requested}, already={already_zoomed}"
                );
            }
        }
    }

    mod routing {
        use super::*;
        use crate::runtime::deadline::ModeInstance;
        use crate::runtime::slots::GenerationalKey;

        /// Given an expired mode identity and borrowed screen storage, when routing a callback,
        /// then dispatch does not borrow the storage or invoke the callback.
        #[test]
        fn expired_modes_do_not_borrow_screen_storage() {
            // Given
            let core = crate::app::core::test_support::test_core();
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
            let core = crate::app::core::test_support::test_core();
            let tree = test_support::tree();
            tree.1
                .set(Some(ModeId {
                    pane: PaneKey::from_parts(1, 1).unwrap(),
                    instance: ModeInstance::new(1).unwrap(),
                }));
            tree.0
                .borrow_mut()
                .zoomed = None;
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

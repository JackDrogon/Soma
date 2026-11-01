use std::cell::{Cell as StdCell, RefCell};
use std::rc::{Rc, Weak};

use bstr::{BStr, BString, ByteSlice};
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen::screen::{Screen, ScreenMode};
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_emulator::writer_borrow;
use soma_format::draw::drawing::FormatDrawInputs;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::style_options::apply_style;
use soma_kernel::border::BoxLines;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::colour::colour::Colour;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::sort::SortCriteria;
use soma_kernel::style::Align;
use soma_language::args::Args;
use soma_mux::window::pane::Pane;

use super::nodes::{ObjectTag, TreeNodeId};
use super::pane_identity::ModePane;
use super::preview::ModeTreePreviewMode;
use super::tree_draw::TreeDraw;
use super::tree_help::TreeHelp;
use super::tree_item::TreeItem;
use super::tree_mode::{LinkSwap, ModeTreeHelp, TreeMode};
use super::tree_model::{ModeTreeLine, ModeTreeState, SwapDirection, TreeModel, TreeSearch, WeakTreeModel};
use crate::box_drawing::BoxDrawing;
use crate::mode::id::ModeId;
use crate::mode::mode_borrow::ModeBorrow;
use crate::mode::mode_ctx::ModeCtx;
use crate::mode::modes::{ModeFreed, UnzoomRequest};
use crate::prompt::prompt::Prompt;
use crate::prompt::prompt_drawing::PromptDrawing;
use crate::prompt::prompt_flags::PromptFlags;
use crate::prompt::prompt_kind::PromptKind;
use crate::sort::sort_order_from_string;
use crate::ui_borrow::UiBorrow;

/// Copyable dispatch table for one `TreeMode`, replacing tmux's mode-tree callback pointers.
/// Contains no mode-state references; callbacks reacquire state through their context.
#[derive(Clone, Copy)]
pub struct TreeModeCallbacks {
    /// Populates rows for the current filter and sort order, optionally choosing a selection tag.
    pub build: fn(&mut ModeCtx<'_>, &ModeTree, &mut SortCriteria, &mut ObjectTag, Option<&BStr>),
    /// Renders a selected payload's preview within the supplied width and height in cells.
    pub draw: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, &mut TreeDraw<'_>, u32, u32),
    /// Whether preview layout and toggling are supported by this mode.
    pub has_preview: bool,
    /// Matches mode-specific row content, returning `None` to fall back to the row name.
    pub search: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, &BStr, i32) -> Option<i32>,
    /// Reserves rows below the list, returning `None` to use the standard preview sizing policy.
    pub height: fn(&mut ModeCtx<'_>, &ModeTree, u32) -> Option<u32>,
    /// Chooses a row accelerator; `None` uses the default sequence and `Key::UNKNOWN` suppresses it.
    pub key: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, u32) -> Option<Key>,
    /// Whether same-depth neighboring rows may be offered for swapping.
    pub has_swap: bool,
    /// Validates a pair of row payloads and returns the window-link exchange for the controller to execute.
    pub swap: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, TreeItem, &mut SortCriteria) -> Option<LinkSwap>,
    /// Installs the mode's sort cycle and resolves an unspecified order before rows are built.
    pub sort: fn(&mut ModeCtx<'_>, &ModeTree, &mut SortCriteria),
    /// Supplies mode-specific help, or `None` to display only shared navigation help.
    pub help: fn(&mut ModeCtx<'_>, &ModeTree) -> Option<ModeTreeHelp>,
}

impl TreeModeCallbacks {
    /// Captures one mode's callbacks and immutable preview/swap capabilities.
    pub(super) fn new<T: TreeMode>() -> Self {
        Self {
            build: T::build,
            draw: T::draw,
            has_preview: T::has_preview(),
            search: T::search,
            height: T::height,
            key: T::key,
            has_swap: T::has_swap(),
            swap: T::swap,
            sort: T::sort,
            help: T::help,
        }
    }
}

/// Shared tree storage; delayed completions retain storage, not the live mode.
/// Mirrors the lifetime role of `struct mode_tree_data`. Closing clears the separate
/// mode identity before releasing payloads, so retained clones cannot route to a replacement mode.
#[derive(Clone)]
pub struct ModeTree(TreeModel, TreeModeCallbacks, Rc<RefCell<TreeInteractionState>>);

/// Interaction-owned policy and prompt callbacks, kept outside the presentation model.
pub struct TreeInteractionState {
    /// Original zoom state when zoom restoration is enabled; `None` leaves zoom untouched.
    zoomed: Option<bool>,
    menu: &'static [(&'static [u8], Key)],
    prompt: Option<Rc<RefCell<Prompt>>>,
    prompt_client: Option<Rc<StdCell<Option<ClientKey>>>>,
}

impl TreeInteractionState {
    /// Creates the interaction state from its zoom, menu and prompt ownership.
    #[cfg(test)]
    pub(crate) fn new(
        zoomed: Option<bool>,
        menu: &'static [(&'static [u8], Key)],
        prompt: Option<Rc<RefCell<Prompt>>>,
        prompt_client: Option<Rc<StdCell<Option<ClientKey>>>>,
    ) -> Self {
        Self {
            zoomed,
            menu,
            prompt,
            prompt_client,
        }
    }

    /// Returns the static menu entries for this tree.
    pub fn menu(&self) -> &'static [(&'static [u8], Key)] {
        self.menu
    }

    /// Replaces the static menu entries for this tree.
    #[cfg(test)]
    pub fn set_menu(&mut self, menu: &'static [(&'static [u8], Key)]) {
        self.menu = menu;
    }

    /// Borrows the currently owned prompt handle.
    pub fn prompt(&self) -> &Option<Rc<RefCell<Prompt>>> {
        &self.prompt
    }

    /// Replaces the currently owned prompt handle.
    pub fn set_prompt(&mut self, prompt: Option<Rc<RefCell<Prompt>>>) {
        self.prompt = prompt;
    }

    /// Borrows the client slot shared with the prompt callback.
    pub fn prompt_client(&self) -> &Option<Rc<StdCell<Option<ClientKey>>>> {
        &self.prompt_client
    }

    /// Replaces the client slot shared with the prompt callback.
    pub fn set_prompt_client(&mut self, prompt_client: Option<Rc<StdCell<Option<ClientKey>>>>) {
        self.prompt_client = prompt_client;
    }
}

/// Weak tree storage and routing identity for prompt/menu callbacks, avoiding ownership cycles.
#[derive(Clone)]
pub struct WeakModeTree(WeakTreeModel, TreeModeCallbacks, Weak<RefCell<TreeInteractionState>>);

impl WeakModeTree {
    /// Reconstitutes the facade if both storage and routing cells still exist.
    /// `None` means either allocation was dropped; success alone does not imply a live mode.
    pub fn upgrade(&self) -> Option<ModeTree> {
        Some(ModeTree(
            self.0
                .upgrade()?,
            self.1,
            self.2
                .upgrade()?,
        ))
    }
}

/// A swap the mode callback approved, pending execution by the input controller.
/// `ModeTree::finish_swap` then selects `row`, the neighbour the current row was swapped with.
#[must_use]
pub struct TreeSwap {
    links: LinkSwap,
    row: u32,
}

impl TreeSwap {
    /// Returns the approved link exchange without consuming the pending selection.
    pub fn links(&self) -> LinkSwap {
        self.links
    }
}

/// Borrowed text and input mode for a tree-owned prompt.
pub struct TreePromptSpec<'a> {
    /// Prompt label bytes, copied through the first NUL when the prompt is installed.
    pub message: &'a [u8],
    /// Initial editable bytes, copied through the first NUL when the prompt is installed.
    pub input: &'a [u8],
    /// Prompt category used for input handling and completion.
    pub kind: PromptKind,
    /// Editing and acceptance policies, augmented with mode ownership at installation.
    pub flags: PromptFlags,
}

/// Translates a menu coordinate by the pane's signed `xoff`/`yoff`.
///
/// Port of the offset adjustment in `mode_tree_display_menu()`: a negative
/// offset that does not fit is clamped to zero instead of wrapping through `u32`.
pub fn add_pane_offset(origin: u32, offset: i32) -> u32 {
    if offset >= 0 {
        origin + (offset as u32)
    } else {
        origin.saturating_sub(offset.unsigned_abs())
    }
}

/// Borrows presentation operations used by tree input without interpreting command or prompt policy.
pub struct TreeKeys<'a> {
    tree: &'a ModeTree,
}

impl<'a> TreeKeys<'a> {
    /// Creates an input view tied to the borrowed tree's lifetime.
    pub fn new(tree: &'a ModeTree) -> Self {
        Self {
            tree,
        }
    }

    /// Resolves row accelerators before `mode_tree_key()` navigation, preserving Enter forwarding.
    /// Returns the original current row when no shortcut matches; the tree must be nonempty.
    pub fn row_key(&self, key: &mut Key) -> Option<ModeTreeLine> {
        let tree = self.tree;
        let (line, choice) = {
            let state = tree
                .0
                .borrow();
            let choice = state
                .items()
                .lines()
                .iter()
                .position(|line| {
                    state
                        .item(line.item)
                        .key()
                        == *key
                });
            (
                *state.line(
                    state
                        .cursor()
                        .current(),
                ),
                choice,
            )
        };
        if let Some(choice) = choice {
            tree.0
                .borrow_mut()
                .cursor_mut()
                .select_row(choice as u32);
            *key = Key::from_char('\r');
            return None;
        }
        Some(line)
    }

    /// Moves up one viewport without wrapping past the first row.
    /// Page-up branch of `mode_tree_key()`; snapshots height before stepping.
    pub fn page_up(&self) {
        self.tree
            .0
            .page_up();
    }

    /// Moves down one viewport without wrapping past the last row.
    /// Page-down branch of `mode_tree_key()`; requires a nonempty list and
    /// snapshots height and last row before stepping.
    pub fn page_down(&self) {
        self.tree
            .0
            .page_down();
    }

    /// Toggles an eligible node, excluding simultaneous ancestor/descendant tags.
    /// Tag branch of `mode_tree_key()`. Requires a current node; disabled nodes
    /// do nothing. Releases state before moving down for mouse-associated input.
    pub fn toggle_tag(&self, current: TreeNodeId, has_mouse: bool) {
        let tree = self.tree;
        if tree
            .0
            .toggle_tag(current)
            && has_mouse
        {
            tree.down(false);
        }
    }

    /// Clears visible tags, or tags eligible roots and children of disabled parents.
    /// Bulk-tag branches of `mode_tree_key()`; updates rows in visible order and
    /// leaves hidden nodes alone. No callbacks run while state is borrowed.
    pub fn tag_visible_rows(&self, tag: bool) {
        self.tree
            .0
            .tag_visible_rows(tag);
    }

    /// Collapses the current branch or its parent, selecting it before rebuild.
    /// Left branch of `mode_tree_key()`; requires the snapshotted current row.
    /// A flat or collapsed root instead moves up without wrapping.
    pub fn collapse_current(&self, ui: UiBorrow<'_>, line: ModeTreeLine) {
        let tree = self.tree;
        if tree
            .0
            .collapse_current(line)
        {
            tree.rebuild(ui);
        }
    }

    /// Expands a collapsed branch before rebuild, otherwise moves down.
    /// Right branch of `mode_tree_key()`; requires the snapshotted current row,
    /// does not wrap, and ends the state borrow before rebuilding callbacks.
    pub fn expand_current(&self, ui: UiBorrow<'_>, line: ModeTreeLine) {
        let tree = self.tree;
        if tree
            .0
            .expand_branch(line)
        {
            tree.rebuild(ui);
        }
    }

    /// Sets root expansion in root order, then releases state and rebuilds once.
    /// Meta +/- branches of `mode_tree_key()`; descendants retain their flags.
    pub fn set_roots_expanded(&self, ui: UiBorrow<'_>, expanded: bool) {
        let tree = self.tree;
        tree.0
            .set_roots_expanded(expanded);
        tree.rebuild(ui);
    }

    /// Cycles preview Off → Big → Normal → Off and rebuilds before scrolling.
    /// Preview branch of `mode_tree_key()`; rechecks preview and viewport height
    /// after callbacks, scrolling only when the rebuilt preview remains enabled.
    pub fn cycle_preview(&self, ui: UiBorrow<'_>) {
        let tree = self.tree;
        tree.0
            .cycle_preview();
        tree.rebuild(ui);
        if tree
            .0
            .borrow()
            .preview()
            != ModeTreePreviewMode::Off
        {
            tree.0
                .scroll_into_view();
        }
    }
}

impl ModeTree {
    /// Borrows the shared presentation model without borrowing its state.
    pub fn model(&self) -> &TreeModel {
        &self.0
    }

    /// Mutably borrows the callback table used by this facade.
    #[cfg(test)]
    pub fn callbacks_mut(&mut self) -> &mut TreeModeCallbacks {
        &mut self.1
    }

    /// Borrows the interaction storage shared with retained tree handles.
    pub fn interaction(&self) -> &Rc<RefCell<TreeInteractionState>> {
        &self.2
    }

    /// Assembles a standalone tree from its parts for fixtures that have no live pane.
    #[cfg(test)]
    pub(crate) fn from_parts(
        model: TreeModel,
        callbacks: TreeModeCallbacks,
        interaction: Rc<RefCell<TreeInteractionState>>,
    ) -> Self {
        Self(model, callbacks, interaction)
    }

    /// Starts a tree for the context's registered pane and exact mode identity.
    /// Adapts `mode_tree_start()`; does not build rows or install mode-specific state.
    pub fn for_mode<T: TreeMode>(
        context: &ModeCtx<'_>,
        arguments: Option<&Args>,
        menu: &'static [(&'static [u8], Key)],
    ) -> Self {
        context
            .ui()
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(context.pane_key())
                    .expect("initializing mode pane");
                Self::new::<T>(context.ui(), context.id(), pane, arguments, menu)
            })
    }

    /// Copies the non-owning hosting-pane identity without holding the state borrow.
    pub fn pane_handle(&self) -> ModePane {
        self.0
            .pane_handle()
    }

    /// Initializes callbacks, sort/filter/preview options and a cursorless pane-sized screen.
    /// Port of `mode_tree_start()`; the supplied pane and mode must identify the same entry.
    pub(crate) fn new<T: TreeMode>(
        ui: UiBorrow<'_>,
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
        let state = ModeTreeState::new(
            ModePane::new(pane),
            SortCriteria::new(
                order,
                arguments.is_some_and(|arguments| arguments.flag_count(b'r') != 0) as i32,
                &[],
            ),
            0,
            preview,
            TreeSearch::new(arguments.and_then(|arguments| arguments.get(b'f'))),
        );
        {
            let mut screen = state
                .screen()
                .borrow_mut();
            let screen = screen
                .as_deref_mut()
                .expect("mode screen is with its writer");
            let screens = ui
                .mux()
                .screens()
                .borrow();
            let grid = screens
                .get(pane.model_key())
                .expect("mode tree pane screens are registered")
                .base()
                .grid();
            screen.init(ui.screen_resources(), grid.width(), grid.height(), 0);
            screen.remove_mode(ScreenMode::CURSOR);
        }
        Self(
            TreeModel::new(state, Some(mode)),
            callbacks,
            Rc::new(RefCell::new(TreeInteractionState {
                zoomed: Some(false),
                menu,
                prompt: None,
                prompt_client: None,
            })),
        )
    }
    /// Records the window zoom sampled when `-Z` was handled; `None` leaves zoom untouched on close,
    /// `Some(false)` makes close undo the zoom this mode applied.
    pub fn set_zoomed(&self, zoomed: Option<bool>) {
        self.2
            .borrow_mut()
            .zoomed = zoomed;
    }

    /// Invalidates routing, then releases prompt, nodes and screen.
    /// Port of `mode_tree_free()`; must run once during teardown of the registered pane.
    /// Payload drops occur without the state borrow because client-pin release may re-enter the registry.
    /// Returns the zoom this mode applied, which the caller undoes in place of `server_unzoom_window()`.
    pub(crate) fn close(&self, ui: UiBorrow<'_>) -> ModeFreed {
        let (pane, restore_zoom) = {
            let state = self
                .0
                .borrow_mut();
            self.0
                .mode()
                .set(None);
            (
                state.pane(),
                self.2
                    .borrow()
                    .zoomed
                    == Some(false),
            )
        };
        let unzoom = if restore_zoom {
            let window = ui
                .mux()
                .with_registry(|registry| {
                    registry
                        .pane(
                            pane.key()
                                .expect("mode tree pane key"),
                        )
                        .expect("mode tree pane disappeared")
                        .window_key()
                        .expect("mode tree window key")
                });
            Some(UnzoomRequest {
                window,
            })
        } else {
            None
        };
        self.clear_prompt();
        // Releasing items can return client pins to the registry.
        let items = self
            .0
            .borrow_mut()
            .take_items();
        drop(items);
        self.with_screen_mut(Screen::free);
        ModeFreed {
            unzoom,
            redraw_window: None,
            released_pin: None,
        }
    }

    /// Resizes the owned screen, rebuilds rows, draws, then schedules pane redraw.
    /// Port of `mode_tree_resize()`.
    pub(crate) fn resize(&self, ui: UiBorrow<'_>, width: u32, height: u32) {
        self.with_screen_mut(|screen| screen.resize(width, height, false));
        self.rebuild(ui);
        self.draw(ui);
        self.mark_redraw(ui);
    }

    /// Rebuilds a delayed completion only while its exact mode instance still exists.
    pub fn refresh_if_live(&self, ui: UiBorrow<'_>) -> bool {
        if !ui.with_mode(|input| self.is_live(input)) {
            return false;
        }
        self.rebuild(ui);
        self.draw(ui);
        self.mark_redraw(ui);
        true
    }

    /// Checks that the saved mode identity still resolves, not merely that storage is retained.
    pub fn is_live(&self, input: ModeBorrow<'_>) -> bool {
        let Some(mode) = self
            .0
            .mode()
            .get()
        else {
            return false;
        };
        let panes = input
            .panes()
            .records()
            .borrow();
        panes
            .get(mode.pane())
            .is_some_and(|pane| {
                pane.find_mode_entry(mode)
                    .is_some()
            })
    }

    /// Marks the hosting pane for redraw only while this exact mode can still be routed.
    /// Does nothing after close or mode removal, even if completion callbacks retain the tree.
    pub fn mark_redraw(&self, ui: UiBorrow<'_>) {
        let pane = {
            let state = self
                .0
                .borrow();
            if self
                .0
                .mode()
                .get()
                .is_none()
            {
                return;
            }
            state.pane()
        };
        let key = pane
            .key()
            .expect("mode tree pane key");
        self.with_mode(ui, |context, _| {
            context
                .ui()
                .mux()
                .with_registry_mut(|registry| {
                    if let Some(pane) = registry.pane_mut(key) {
                        ui.mux()
                            .screens()
                            .mark_redraw(pane.model_key());
                    }
                });
        });
    }

    /// The callback must not re-enter the registry, options, modes, formatting or I/O.
    pub(crate) fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        self.0
            .with_screen(read)
    }

    /// Mutably lends the screen under the same callback contract as `with_screen`.
    pub(crate) fn with_screen_mut<R>(&self, write: impl FnOnce(&mut Screen) -> R) -> R {
        self.0
            .with_screen_mut(write)
    }

    /// Lends the screen slot for transfer to/from a writer under the `with_screen` re-entry restriction.
    /// `None` denotes a screen temporarily owned by its writer, not an uninitialized mode.
    pub(crate) fn with_screen_slot<R>(&self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        self.0
            .with_screen_slot(access)
    }

    /// The screen has its own borrow so preview callbacks can read the tree's state.
    pub(super) fn screen(&self) -> Rc<RefCell<Option<Box<Screen>>>> {
        self.0
            .screen()
    }

    /// Captures weak storage/routing identities for callbacks that must not keep the tree alive.
    pub fn downgrade(&self) -> WeakModeTree {
        WeakModeTree(
            self.0
                .downgrade(),
            self.1,
            Rc::downgrade(&self.2),
        )
    }

    /// Runs a callback through this exact mode without retaining a tree-state or screen borrow.
    /// Returns `None` when routing was cleared or the mode no longer exists.
    pub fn with_mode<R>(
        &self,
        ui: UiBorrow<'_>,
        callback: impl FnOnce(&mut ModeCtx<'_>, TreeModeCallbacks) -> R,
    ) -> Option<R> {
        // Routing is separate from the screen that a reentrant draw may already borrow.
        let mode = self
            .0
            .mode()
            .get()?;
        crate::mode::modes::Modes::new(ui).with_mode(mode, |context| callback(context, self.1))
    }

    /// Adds a row with owned text/payload under an existing parent, restoring saved state by tag.
    /// Port of `mode_tree_add()`; returns a fresh node ID and leaves line rebuilding to the caller.
    pub(crate) fn add(
        &self,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        tag: ObjectTag,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: bool,
    ) -> TreeNodeId {
        self.0
            .add(parent, itemdata, tag, name, text, expanded)
    }

    /// Copies the label displayed for the preview view on the next draw.
    /// Port of `mode_tree_view_name()`.
    pub fn set_view_name(&self, name: &[u8]) {
        self.0
            .set_view_name(name);
    }

    /// Makes an existing row use parent presentation even when it has no children.
    /// Port of `mode_tree_draw_as_parent()`; takes effect on subsequent drawing.
    pub fn draw_as_parent(&self, item: TreeNodeId) {
        self.0
            .draw_as_parent(item);
    }

    /// Prevents an existing row from being tagged by subsequent input.
    /// Port of `mode_tree_no_tag()`; does not clear an already stored tag.
    pub fn disable_tag(&self, item: TreeNodeId) {
        self.0
            .disable_tag(item);
    }

    /// Sets name alignment for an existing row without drawing it.
    /// Port of `mode_tree_align()`.
    pub(crate) fn align(&self, item: TreeNodeId, align: Align) {
        self.0
            .align(item, align);
    }

    /// Unlinks and releases an existing subtree; visible lines must subsequently be rebuilt.
    /// Port of `mode_tree_remove()`.
    pub fn remove(&self, item: TreeNodeId) {
        self.0
            .remove(item);
    }

    /// Moves selection up within visible rows, optionally wrapping, without drawing.
    /// Port of `mode_tree_up()`; an empty list is unchanged.
    pub fn up(&self, wrap: bool) {
        self.0
            .up(wrap);
    }

    /// Moves selection down and scrolls without drawing; false means empty or blocked at the end.
    /// Port of `mode_tree_down()`; wrapping selects the top row.
    pub fn down(&self, wrap: bool) -> bool {
        self.0
            .down(wrap)
    }

    /// Offers the nearest same-depth row to the mode swap callback, skipping descendants.
    /// First half of `mode_tree_swap()`; requires a selected row when swapping is enabled.
    /// Keeps callback sort changes; an approved swap is returned for the caller to execute
    /// before `finish_swap` moves selection and rebuilds.
    pub fn swap(&self, ui: UiBorrow<'_>, direction: SwapDirection) -> Option<TreeSwap> {
        // Step 1: find a same-depth neighbour while the selected rows share one state borrow.
        let (swap_with, current, other, mut sort) = {
            let state = self
                .0
                .borrow();
            if !self
                .1
                .has_swap
            {
                return None;
            }
            let swap_with = state.swap_neighbour(direction)?;
            let current = state
                .item(
                    state
                        .line(
                            state
                                .cursor()
                                .current(),
                        )
                        .item,
                )
                .itemdata()
                .clone();
            let other = state
                .item(
                    state
                        .line(swap_with)
                        .item,
                )
                .itemdata()
                .clone();
            (swap_with, current, other, state.sort_crit())
        };
        // Step 2: the callback may reenter; retain payload snapshots and commit its sort changes afterward.
        let links = self
            .with_mode(ui, |context, callbacks| (callbacks.swap)(context, self, current, other, &mut sort))
            .flatten();
        self.0
            .borrow_mut()
            .set_sort_crit(sort);
        Some(TreeSwap {
            links: links?,
            row: swap_with,
        })
    }

    /// Second half of `mode_tree_swap()`: once the caller has executed the approved swap,
    /// selects the swapped neighbour and rebuilds.
    pub fn finish_swap(&self, ui: UiBorrow<'_>, swap: TreeSwap) {
        self.0
            .borrow_mut()
            .cursor_mut()
            .select_row(swap.row);
        self.rebuild(ui);
    }

    /// Clones the selected visible payload, or yields `TreeItem::None` for an empty list.
    /// Port of `mode_tree_get_current()`; the clone may outlive a rebuild or close.
    pub fn current_item(&self) -> TreeItem {
        self.0
            .current_item()
    }

    /// Copies the selected row's name; requires a nonempty visible line list.
    /// Port of `mode_tree_get_current_name()`.
    pub fn current_name(&self) -> BString {
        self.0
            .current_name()
    }

    /// Resets selection and scrolling to row zero without drawing.
    /// Port of `mode_tree_select_top()`.
    pub fn select_top(&self) {
        self.0
            .select_top();
    }

    /// Expands the selected row and rebuilds only if it was collapsed.
    /// Port of `mode_tree_expand_current()`; requires a nonempty visible line list.
    pub fn expand_current(&self, ui: UiBorrow<'_>) {
        if self
            .0
            .expand_current()
        {
            self.rebuild(ui);
        }
    }

    /// Expands a visible tagged row and rebuilds if its expansion changed.
    /// Port of `mode_tree_expand()`; absent or hidden tags leave the tree unchanged.
    pub fn expand(&self, ui: UiBorrow<'_>, tag: ObjectTag) {
        if self
            .0
            .expand(tag)
        {
            self.rebuild(ui);
        }
    }

    /// Selects a visible tag and scrolls to it, returning whether it was found.
    /// Port of `mode_tree_set_current()`; a missing tag clamps selection only if rows remain.
    pub fn set_current(&self, tag: ObjectTag) -> bool {
        self.0
            .set_current(tag)
    }

    /// Counts tagged visible rows, excluding collapsed descendants.
    /// Port of `mode_tree_count_tagged()`.
    pub fn tagged_count(&self) -> u32 {
        self.0
            .tagged_count()
    }

    /// Visits a snapshot of tagged visible payloads in row order without holding state borrows.
    /// Port of `mode_tree_each_tagged()`; with no tags, optionally visits the current
    /// payload (which may be `TreeItem::None`). Callbacks may rebuild or close the tree.
    pub fn each_tagged(&self, mut callback: impl FnMut(TreeItem), include_current: bool) {
        let tagged = self
            .0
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

    /// Flattens existing expanded subtrees in preorder and assigns row shortcut keys.
    /// Port of `mode_tree_build_lines()`; child traversal precedes each parent's key
    /// callback, and no state borrow survives that callback.
    pub(crate) fn build_lines(&self, ui: UiBorrow<'_>, items: &[TreeNodeId], depth: u32) {
        let flat = self
            .0
            .borrow_mut()
            .items_mut()
            .enter_depth(items, depth);
        for (index, id) in items
            .iter()
            .copied()
            .enumerate()
        {
            let (line, expanded, children, item) = self
                .0
                .borrow_mut()
                .items_mut()
                .push_line(id, depth, index + 1 == items.len(), flat);
            if expanded {
                self.build_lines(ui, &children, depth + 1);
            }
            let key = self
                .with_mode(ui, |context, callbacks| (callbacks.key)(context, self, item, line))
                .flatten();
            self.0
                .borrow_mut()
                .items_mut()
                .assign_key(
                    ui.formats()
                        .characters(),
                    id,
                    line,
                    key,
                );
        }
    }

    /// Resolves list height from the optional reservation callback or preview policy.
    /// Port of `mode_tree_set_height()`; falls back to full screen height when the
    /// remaining preview area is too short. Callback dispatch does not borrow tree state.
    pub(super) fn set_height(&self, ui: UiBorrow<'_>) {
        let screen_y = self.with_screen(|screen| {
            screen
                .grid()
                .height()
        });
        let height = self
            .with_mode(ui, |context, callbacks| (callbacks.height)(context, self, screen_y))
            .flatten();
        self.0
            .set_height(screen_y, height);
    }

    /// Saves old node state, resolves sort, rebuilds rows, flattens and restores selection/scrolling.
    /// Port of `mode_tree_build()`. If a build yields no roots, rebuilds without the
    /// filter while recording no matches. Mode callbacks run without state borrows;
    /// old payloads are released after building and before line/key assignment. Does not draw.
    pub fn rebuild(&self, ui: UiBorrow<'_>) {
        // Step 1: save selection and old nodes before callbacks populate the new tree.
        let (mut tag, mut sort, filter) = self
            .0
            .begin_rebuild();
        // Step 2: build with the filter first, retaining the unfiltered fallback's no-match marker.
        self.with_mode(ui, |context, callbacks| (callbacks.sort)(context, self, &mut sort));
        self.0
            .borrow_mut()
            .set_sort_crit(sort);
        let filter = filter
            .as_ref()
            .map(|filter| filter.as_bstr());
        self.with_mode(ui, |context, callbacks| (callbacks.build)(context, self, &mut sort, &mut tag, filter));
        let no_matches = {
            let mut state = self
                .0
                .borrow_mut();
            state.set_sort_crit(sort);
            let no_matches = state
                .items()
                .roots()
                .is_empty();
            state
                .search_mut()
                .set_no_matches(no_matches);
            if no_matches {
                state
                    .items_mut()
                    .clear_nodes();
            }
            no_matches
        };
        if no_matches {
            self.with_mode(ui, |context, callbacks| (callbacks.build)(context, self, &mut sort, &mut tag, None));
            self.0
                .borrow_mut()
                .set_sort_crit(sort);
        }
        let roots = self
            .0
            .borrow_mut()
            .items_mut()
            .finish_rebuild();
        // Step 3: old payloads have been released; assign lines/keys, then restore viewport selection.
        self.finish_rebuild(ui, &roots, tag);
    }

    /// Completes `mode_tree_build()` after old payload release, assigning visible rows before layout callbacks.
    /// Callbacks run outside state borrows; selection restoration follows preview height resolution.
    fn finish_rebuild(&self, ui: UiBorrow<'_>, roots: &[TreeNodeId], mut selected_object: ObjectTag) {
        self.build_lines(ui, roots, 0);
        let has_preview = self
            .0
            .prepare_rebuilt_geometry(&mut selected_object);
        if has_preview {
            self.set_height(ui);
        }
        self.set_current(selected_object);
        self.0
            .scroll_into_view();
    }

    /// Renders the list, preview and overlays only through this tree's live mode context.
    /// Port of `mode_tree_draw()`; does not itself schedule pane redraw.
    pub fn draw(&self, ui: UiBorrow<'_>) {
        self.with_mode(ui, |context, _| {
            self.draw_frame(context.ui(), context.pane_key(), context.window_owner());
        });
    }

    /// Prepares concrete row inputs and consumes preview requests between released screen leases.
    pub(super) fn draw_frame(&self, ui: UiBorrow<'_>, pane_key: PaneKey, owner: OptionOwner) {
        let mut draw = TreeDraw::new(&self.0);
        let Some(layout) = draw.prepare_layout() else { return };
        let selected = Self::draw_style(ui, owner, b"tree-mode-selection-style");
        let border = Self::draw_style(ui, owner, b"tree-mode-border-style");
        ui.with_writer(|borrow| draw.write(borrow, |writer| writer.clear_screen(Colour::Default)));
        let mut formats = FormatTree::new_with_defaults(ui.formats(), None, None, None, None, Some(pane_key));
        let mut text = Vec::new();
        for row in layout.rows() {
            // Expansion may re-enter the mode; sample only this row and prepare resources afterwards.
            let contents = draw.row_contents(&mut formats, row, &layout, &mut text);
            ui.with_writer(|borrow| {
                draw.draw_row(
                    borrow,
                    &FormatDrawInputs {
                        style_links: ui
                            .formats()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    &layout,
                    selected,
                    contents,
                )
            });
        }
        if let Some(request) = ui.with_writer(|borrow| {
            draw.draw_preview(
                borrow,
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                layout.width(),
                layout.height(),
                &border,
            )
        }) {
            self.with_mode(ui, |context, callbacks| {
                (callbacks.draw)(
                    context,
                    self,
                    request.item,
                    &mut draw,
                    request
                        .size
                        .width,
                    request
                        .size
                        .height,
                )
            });
        }
        self.draw_overlays(ui, pane_key, owner, &mut draw);
        ui.with_writer(|borrow| draw.finish(borrow));
    }

    /// Resolves one style without a tree or screen borrow, at its original drawing phase.
    fn draw_style(ui: UiBorrow<'_>, owner: OptionOwner, name: &[u8]) -> Cell {
        let mut cell = GRID_DEFAULT_CELL;
        apply_style(
            &mut cell,
            ui.formats()
                .options(owner),
            name,
            None,
            || FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
        );
        cell
    }

    /// Re-reads help and then prompt after preview dispatch, preserving callback-visible changes.
    fn draw_overlays(&self, ui: UiBorrow<'_>, pane_key: PaneKey, owner: OptionOwner, draw: &mut TreeDraw<'_>) {
        if self
            .0
            .borrow()
            .help()
            != 0
        {
            self.draw_help(ui, pane_key, owner, draw);
        }
        let (prompt, top, cursor_y) = {
            let state = self
                .0
                .borrow();
            let cursor = state.cursor();
            (
                self.2
                    .borrow()
                    .prompt
                    .clone(),
                state.prompt_top() != 0,
                cursor.current() - cursor.offset(),
            )
        };
        if let Some(prompt) = prompt {
            let prompt: PromptDrawing<'_> = prompt
                .borrow()
                .drawing(
                    ui.formats()
                        .widths(),
                );
            if let Some(mut layout) = ui.with_writer(|borrow| draw.prepare_prompt(borrow, top)) {
                let prepared = prompt.prepare(
                    ui.formats(),
                    ui.formats()
                        .widths(),
                    &layout,
                );
                let write_prompt = |writer: &mut ScreenWriter<'_>| {
                    prompt.draw(
                        &FormatDrawInputs {
                            style_links: ui
                                .formats()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        writer,
                        &mut layout,
                        prepared,
                    );
                    writer.cursor_move(Some(layout.cursor_x), Some(layout.prompt_line), false);
                };
                ui.with_writer(|borrow| draw.write(borrow, write_prompt));
                self.0
                    .borrow_mut()
                    .set_prompt_cx(layout.cursor_x);
            }
        } else {
            ui.with_writer(|borrow| {
                draw.write(borrow, |writer| {
                    writer
                        .screen_mut()
                        .remove_mode(ScreenMode::CURSOR);
                    writer.cursor_move(Some(0), Some(cursor_y), false);
                })
            });
        }
    }

    /// Resolves mode help before geometry, then prepares each line outside its write lease.
    pub(super) fn draw_help(
        &self,
        ui: UiBorrow<'_>,
        pane_key: PaneKey,
        owner: OptionOwner,
        draw: &mut TreeDraw<'_>,
    ) {
        let help = self
            .with_mode(ui, |context, callbacks| (callbacks.help)(context, self))
            .flatten();
        let Some(layout) = TreeHelp::new(&self.0).prepare_layout(help) else {
            return;
        };
        let border = Self::draw_style(ui, owner, b"tree-mode-border-style");
        let mut formats = FormatTree::new_with_defaults(ui.formats(), None, None, None, None, Some(pane_key));
        ui.with_writer(|borrow| {
            layout.draw_border(
                borrow,
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                draw,
                &border,
            )
        });
        for (position, line) in layout.lines() {
            let expanded = formats.expand(&line);
            ui.with_writer(|borrow| {
                layout.draw_line(
                    borrow,
                    &FormatDrawInputs {
                        style_links: ui
                            .formats()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    draw,
                    &expanded,
                    position,
                )
            });
        }
    }

    /// Draws the waiting box while an editor runs. An editor handle exists only after its pane has spawned, so
    /// C's pid-less "WAITING FOR EDITOR" variant is never shown.
    pub fn draw_waiting(&self, ui: UiBorrow<'_>, editor_pid: Option<u32>) {
        ui.with_writer(|borrow| {
            self.draw_waiting_with_inputs(
                borrow,
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                editor_pid,
            )
        });
    }

    /// Draws the shared waiting screen from concrete resources, without mode callbacks or a pane target.
    /// Missing editor PIDs and undersized screens leave both the screen and its writer lease untouched.
    pub(crate) fn draw_waiting_with_inputs(
        &self,
        writer: writer_borrow::WriterBorrow<'_>,
        inputs: &FormatDrawInputs<'_>,
        editor_pid: Option<u32>,
    ) {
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
        let mut writer = ScreenWriter::start(writer, screen);
        writer.cursor_move(Some(x), Some(y), false);
        BoxDrawing::draw_box(
            inputs,
            &mut writer,
            box_width,
            box_height,
            BoxLines::BOX_LINES_DEFAULT,
            Some(&cell),
            None,
        );
        writer.cursor_move(Some(x + 1), Some(y + 1), false);
        writer.clear_character(box_width - 2, cell.background);
        writer.cursor_move(Some(text_x), Some(y + 1), false);
        writer.nputs_bytes((box_width - 2) as isize, &cell, text);
        writer.finish();
    }

    /// Detaches the tree prompt before releasing callbacks and hides its cursor.
    /// Port of `mode_tree_clear_prompt()`; safe to call when no prompt exists.
    pub fn clear_prompt(&self) {
        let prompt = {
            let mut state = self
                .2
                .borrow_mut();
            if state
                .prompt
                .is_none()
            {
                return;
            }
            state.prompt_client = None;
            state
                .prompt
                .take()
        };
        drop(prompt);
        self.with_screen_mut(|screen| screen.remove_mode(ScreenMode::CURSOR));
    }

    /// Tests whether this retained tree storage currently owns a prompt.
    /// Port of `mode_tree_has_prompt()`; does not test mode liveness.
    pub fn has_prompt(&self) -> bool {
        self.2
            .borrow()
            .prompt
            .is_some()
    }

    /// Checks prompt identity without delaying its release callbacks.
    pub fn same_prompt(&self, prompt: &Weak<RefCell<Prompt>>) -> bool {
        self.2
            .borrow()
            .prompt
            .as_ref()
            .is_some_and(|current| prompt.ptr_eq(&Rc::downgrade(current)))
    }
}

/// Test access to tree construction, row building, screen borrows and lifecycle operations.
#[cfg(test)]
pub mod test_hooks {
    use super::{
        Args, Key, ModeFreed, ModeId, ModeTree, ObjectTag, Pane, Screen, TreeItem, TreeMode, TreeNodeId,
        UiBorrow,
    };

    /// Adds an owned row beneath an optional parent without rebuilding visible lines.
    pub fn add(
        tree: &ModeTree,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        tag: ObjectTag,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: bool,
    ) -> TreeNodeId {
        tree.add(parent, itemdata, tag, name, text, expanded)
    }

    /// Builds visible preorder lines and their shortcut keys.
    pub fn build_lines(tree: &ModeTree, ui: UiBorrow<'_>, items: &[TreeNodeId], depth: u32) {
        tree.build_lines(ui, items, depth);
    }

    /// Borrows the tree's screen without allowing reentrant UI operations.
    pub fn with_screen<R>(tree: &ModeTree, read: impl FnOnce(&Screen) -> R) -> R {
        tree.with_screen(read)
    }

    /// Mutably borrows the tree's screen without allowing reentrant UI operations.
    pub fn with_screen_mut<R>(tree: &ModeTree, write: impl FnOnce(&mut Screen) -> R) -> R {
        tree.with_screen_mut(write)
    }

    /// Resizes, rebuilds and redraws the tree for its hosting pane.
    pub fn resize(tree: &ModeTree, ui: UiBorrow<'_>, width: u32, height: u32) {
        tree.resize(ui, width, height);
    }

    /// Creates a tree for a registered pane and its exact mode instance.
    pub fn new<T: TreeMode>(
        ui: UiBorrow<'_>,
        mode: ModeId,
        pane: &Pane,
        arguments: Option<&Args>,
        menu: &'static [(&'static [u8], Key)],
    ) -> ModeTree {
        ModeTree::new::<T>(ui, mode, pane, arguments, menu)
    }

    /// Invalidates tree routing and releases its prompt, rows and screen.
    pub fn close(tree: &ModeTree, ui: UiBorrow<'_>) -> ModeFreed {
        tree.close(ui)
    }
}

#[cfg(test)]
mod tests {
    mod tree_search {
        use crate::mode::list::tree_model::is_lowercase;

        mod smart_case {
            use super::*;
            /// Given byte patterns, when smart case is chosen, then only ASCII uppercase disables folding.
            #[test]
            fn non_utf8_bytes_do_not_disable_ascii_case_folding() {
                // Given
                let cases: [(&[u8], bool); 4] =
                    [(b"", true), (b"ab\xff", true), (b"aB\xff", false), (b"123", true)];
                for (pattern, expected) in cases {
                    // When
                    let actual = is_lowercase(pattern);
                    // Then
                    assert_eq!(actual, expected, "pattern {pattern:?}");
                }
            }
        }
    }

    mod tree_keys {
        use super::super::add_pane_offset;

        #[test]
        fn negative_pane_offset_does_not_wrap() {
            assert_eq!(add_pane_offset(5, -2), 3);
            assert_eq!(add_pane_offset(1, -4), 0);
            assert_eq!(add_pane_offset(3, 2), 5);
        }
    }

    mod tree_items {
        use super::super::{ModeTree, ObjectTag, TreeItem};
        use crate::mode::list::test_fixtures;
        use crate::mode::list::tree_model::TreeItems;

        mod rebuild_state {
            use super::*;

            /// Given an initial expansion request, when a row is rebuilt, then saved state overrides every request.
            #[test]
            fn saved_expansion_overrides_both_open_requests_and_closed_requests() {
                for requested in [true, false, true] {
                    for saved in [None, Some(false), Some(true)] {
                        // Given
                        let mut items = TreeItems::default();
                        if let Some(expanded) = saved {
                            items.add(None, TreeItem::None, ObjectTag::Value(7), b"row", None, expanded);
                            items.begin_rebuild();
                        }
                        // When
                        let row = items.add(None, TreeItem::None, ObjectTag::Value(7), b"row", None, requested);
                        let (_, expanded, _, _) = items.push_line(row, 0, true, 1);
                        // Then
                        assert_eq!(expanded, saved.unwrap_or(requested), "saved={saved:?}, request={requested}");
                    }
                }
            }
        }

        mod callbacks {
            use super::*;

            /// A standalone three-row tree with a two-row viewport and no live mode.
            fn tree() -> ModeTree {
                let tree = test_fixtures::tree();
                for tag in 0..3 {
                    let node = tree.add(None, TreeItem::None, ObjectTag::Value(tag), b"node", None, false);
                    tree.0
                        .borrow_mut()
                        .items_mut()
                        .push_line(node, 0, false, 1);
                }
                tree
            }

            /// Given tagged rows, when a callback clears visible rows, then the snapshot is still fully visited.
            #[test]
            fn tagged_callbacks_can_mutate_the_tree_without_borrowing_the_iteration() {
                // Given
                let tree = tree();
                super::super::super::TreeKeys::new(&tree).tag_visible_rows(true);
                let mut called = 0;
                // When
                tree.each_tagged(
                    |_| {
                        called += 1;
                        tree.0
                            .borrow_mut()
                            .items_mut()
                            .finish_rebuild();
                        tree.select_top();
                    },
                    false,
                );
                // Then
                assert_eq!(called, 3, "every tagged row was snapshotted");
            }

            /// Given no tags, when iteration includes the current row, then precisely one callback runs.
            #[test]
            fn untagged_iteration_only_includes_current_when_requested() {
                // Given
                let tree = tree();
                let mut called = 0;
                // When / Then
                tree.each_tagged(|_| called += 1, false);
                assert_eq!(called, 0);
                tree.each_tagged(|_| called += 1, true);
                assert_eq!(called, 1);
            }

            /// Given tagged rows, when a callback removes all nodes, then every snapshotted row is still visited.
            #[test]
            fn tagged_snapshot_survives_removal_during_callbacks() {
                // Given
                let tree = tree();
                super::super::super::TreeKeys::new(&tree).tag_visible_rows(true);
                let mut visits = 0;
                // When
                tree.each_tagged(
                    |_| {
                        visits += 1;
                        let mut state = tree
                            .0
                            .borrow_mut();
                        state
                            .items_mut()
                            .clear_nodes();
                        state
                            .items_mut()
                            .finish_rebuild();
                    },
                    false,
                );
                // Then
                assert_eq!(visits, 3, "all rows were snapshotted before the first callback");
            }
        }
    }

    mod tree_cursor {
        use crate::mode::list::tree_model::{TreeCursor, offset_if_past_window};

        mod navigation {
            use super::*;

            /// Given a selection beyond the viewport, when selecting a tag or the final row,
            /// then its offset follows the same boundary and a missing tag clamps the selection.
            #[test]
            fn tag_and_last_selection_keep_the_row_visible() {
                // Given
                let mut cursor = TreeCursor::default();
                cursor.select_row(7);

                // When / Then
                cursor.scroll_into_view(8, 3);
                assert_eq!((cursor.current(), cursor.offset()), (7, 5));
                assert!(cursor.select_tag(Some(4), 8, 3));
                assert_eq!((cursor.current(), cursor.offset()), (4, 4));
                assert!(!cursor.select_tag(None, 2, 3));
                assert_eq!((cursor.current(), cursor.offset()), (1, 0));
                cursor.select_last(8, 3);
                assert_eq!((cursor.current(), cursor.offset()), (7, 5));
                assert!(cursor.select_tag(Some(2), 8, 0));
                assert_eq!((cursor.current(), cursor.offset()), (2, 5));
            }

            /// Given three rows in a two-row viewport, when navigating its edges, then wrap and scroll agree.
            #[test]
            fn navigation_wraps_and_scrolls_at_the_visible_edges() {
                // Given
                let mut cursor = TreeCursor::default();
                // When / Then
                cursor.up(3, 2, false);
                assert_eq!(cursor.current(), 0);
                cursor.up(3, 2, true);
                assert_eq!((cursor.current(), cursor.offset()), (2, 1));
                assert!(!cursor.down(3, 2, false));
                assert!(cursor.down(3, 2, true));
                assert_eq!((cursor.current(), cursor.offset()), (0, 0));
                assert!(cursor.down(3, 2, true));
                assert!(cursor.down(3, 2, true));
                assert_eq!((cursor.current(), cursor.offset()), (2, 1));
                assert!(cursor.select_tag(Some(1), 3, 2));
                assert_eq!((cursor.current(), cursor.offset()), (1, 1));
            }

            /// Given zero list height, when selecting a row, then the wrapped C boundary does not scroll it.
            #[test]
            fn zero_height_does_not_scroll_the_current_line() {
                // When / Then
                assert_eq!(offset_if_past_window(3, 0), None);
                assert_eq!(offset_if_past_window(0, 5), None);
                assert_eq!(offset_if_past_window(5, 5), Some(1));
            }
        }
    }

    mod tree_prompt {
        use super::super::{Prompt, Rc, RefCell, ScreenMode};
        use crate::mode::list::test_fixtures;
        use crate::prompt::options::PromptOptions;

        mod clearing {
            use super::*;

            /// Given an owned tree prompt, when cleared, then its captures are released after the slot empties.
            /// Mode-local prompts are dropped bare, so they never run `on_free`.
            #[test]
            fn release_callbacks_can_reenter_the_cleared_tree() {
                use crate::test_fixtures as ui_test_support;
                // Given
                let fixture = ui_test_support::UiFixture::new();
                let tree = test_fixtures::tree();
                let client = fixture.client(b"tree-prompt");
                let (callbacks, captured) =
                    ui_test_support::pinned_prompt_continuation(fixture.borrow(), client);
                let prompt = Prompt::new(
                    fixture
                        .borrow()
                        .prompt(),
                    PromptOptions {
                        continuation: Some(callbacks),
                        ..PromptOptions::default()
                    },
                );
                {
                    let mut state = tree
                        .2
                        .borrow_mut();
                    state.prompt = Some(Rc::new(RefCell::new(*prompt)));
                    tree.0
                        .borrow()
                        .screen()
                        .borrow_mut()
                        .as_deref_mut()
                        .unwrap()
                        .insert_mode(ScreenMode::CURSOR);
                }
                assert!(
                    captured
                        .upgrade()
                        .is_some()
                );
                // When
                tree.clear_prompt();
                // Then
                assert!(!tree.has_prompt(), "prompt slot must be cleared");
                assert!(
                    captured
                        .upgrade()
                        .is_none(),
                    "prompt captures were not released"
                );
                assert_eq!(
                    ui_test_support::client_pins(fixture.borrow(), client),
                    2,
                    "a bare mode-local drop must not run the explicit pin release"
                );
                assert!(!tree.with_screen(|screen| {
                    screen
                        .mode()
                        .contains(ScreenMode::CURSOR)
                }));
                tree.clear_prompt();
            }
        }
    }

    use soma_config::options::option_owner::OptionOwner;
    use soma_kernel::style::Align;

    use super::super::test_fixtures;
    use super::{ModeId, ObjectTag, TreeItem};
    use crate::test_fixtures::issued_pane;

    mod rendering_state {
        use soma_emulator::grid::grid::GridStringFlags;

        use super::*;
        use crate::test_fixtures::PaneFixture;

        /// Given open and closed parents, when rendered, then numeric expansion formats keep the +/- glyphs.
        #[test]
        fn expansion_formats_keep_their_branch_glyphs_and_visible_children() {
            use tokio::runtime;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            for expanded in [false, true] {
                let tree = test_fixtures::tree();
                let parent = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"root", None, expanded);
                tree.add(Some(parent), TreeItem::None, ObjectTag::Value(2), b"child", None, true);
                tree.build_lines(ui, &[parent], 0);
                tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 30, 2, 0));
                tree.0
                    .prepare_rebuilt_geometry(&mut ObjectTag::Value(0));
                // When
                tree.draw_frame(ui, fixture.pane(), OptionOwner::GlobalWindow);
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
                assert_eq!(
                    tree.set_current(ObjectTag::Value(2)),
                    expanded,
                    "hidden children must not be selectable"
                );
            }
        }

        /// Given unequal window names, when aligned or left unaligned, then their ending columns match only when aligned.
        #[test]
        fn aligned_names_share_the_same_ending_column() {
            use tokio::runtime;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            for align in [Align::Default, Align::Right] {
                let tree = test_fixtures::tree();
                let short = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"a", None, true);
                let long = tree.add(None, TreeItem::None, ObjectTag::Value(2), b"longer", None, true);
                tree.align(short, align);
                tree.align(long, align);
                tree.build_lines(ui, &[short, long], 0);
                tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 30, 2, 0));
                tree.0
                    .prepare_rebuilt_geometry(&mut ObjectTag::Value(0));
                // When
                tree.draw_frame(ui, fixture.pane(), OptionOwner::GlobalWindow);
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
            use tokio::runtime;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let tree = test_fixtures::tree();
            let parent = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"parent", None, true);
            let child = tree.add(Some(parent), TreeItem::None, ObjectTag::Value(2), b"child", None, true);
            tree.draw_as_parent(child);
            tree.build_lines(ui, &[parent], 0);
            tree.set_current(ObjectTag::Value(2));
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 40, 12, 0));
            tree.0
                .cycle_preview();
            tree.0
                .cycle_preview();
            tree.0
                .prepare_rebuilt_geometry(&mut ObjectTag::Value(0));
            // When
            tree.draw_frame(ui, fixture.pane(), OptionOwner::GlobalWindow);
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

    mod routing {
        use soma_deadline::deadline_owner::ModeInstance;

        use super::*;

        /// Given an expired mode identity and borrowed screen storage, when routing a callback,
        /// then dispatch does not borrow the storage or invoke the callback.
        #[test]
        fn expired_modes_do_not_borrow_screen_storage() {
            use crate::test_fixtures as ui_test_support;
            // Given
            let fixture = ui_test_support::UiFixture::new();
            let tree = test_fixtures::tree();
            tree.0
                .mode()
                .set(Some(ModeId::new(issued_pane(), ModeInstance::new(1).unwrap())));
            let _screen_storage = tree
                .0
                .borrow_mut();
            let mut invoked = false;

            // When
            let result = tree.with_mode(fixture.borrow(), |_, _| invoked = true);

            // Then
            assert_eq!(result, None, "an expired mode must not dispatch");
            assert!(!invoked, "the callback must remain untouched");
        }

        /// Given shared delayed-completion handles, when the mode closes, then every handle sees it closed.
        #[test]
        fn closing_invalidates_all_completion_handles() {
            use crate::test_fixtures as ui_test_support;
            // Given
            let fixture = ui_test_support::UiFixture::new();
            let tree = test_fixtures::tree();
            tree.0
                .mode()
                .set(Some(ModeId::new(issued_pane(), ModeInstance::new(1).unwrap())));
            tree.2
                .borrow_mut()
                .zoomed = None;
            let completion = tree.downgrade();

            // When
            let freed = tree.close(fixture.borrow());
            assert!(
                freed
                    .unzoom
                    .is_none(),
                "a tree that never zoomed leaves zoom alone"
            );
            assert!(
                freed
                    .redraw_window
                    .is_none()
            );

            // Then
            let completion = completion
                .upgrade()
                .expect("tree storage is retained");
            assert!(
                completion
                    .0
                    .mode()
                    .get()
                    .is_none(),
                "closing must clear the shared routing identity"
            );
            assert!(
                !fixture
                    .borrow()
                    .with_mode(|input| completion.is_live(input)),
                "a retained completion must not revive the mode"
            );
        }
    }
}

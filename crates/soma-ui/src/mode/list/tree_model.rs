use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::BTreeMap;
use std::mem;
use std::rc::{Rc, Weak};

use bstr::{BStr, BString, ByteSlice};
use soma_emulator::screen::screen::Screen;
use soma_kernel::key::key::{Key, KeyModifiers};
use soma_kernel::sort::SortCriteria;
use soma_kernel::style::Align;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::c_string::c_string_bytes;

use super::nodes::{ObjectTag, TreeNodeId};
use super::pane_identity::ModePane;
use super::preview::ModeTreePreviewMode;
use super::tree_item::TreeItem;
use crate::mode::id::ModeId;

/// Shared presentation storage and exact/dead identity, with no mode behaviour.
/// The screen keeps its own borrow so writers and row-state reads remain independent.
#[derive(Clone)]
pub struct TreeModel {
    state: Rc<RefCell<ModeTreeState>>,
    mode: Rc<Cell<Option<ModeId>>>,
}

/// Weak presentation storage and identity, independent of any controller lifetime.
#[derive(Clone)]
pub(super) struct WeakTreeModel(Weak<RefCell<ModeTreeState>>, Weak<Cell<Option<ModeId>>>);

impl WeakTreeModel {
    /// Reconstitutes retained storage without implying that its mode is still live.
    pub(super) fn upgrade(&self) -> Option<TreeModel> {
        Some(TreeModel {
            state: self
                .0
                .upgrade()?,
            mode: self
                .1
                .upgrade()?,
        })
    }
}

impl TreeModel {
    /// Owns prepared presentation state and a separately borrowed exact/dead identity.
    pub(super) fn new(state: ModeTreeState, mode: Option<ModeId>) -> Self {
        Self {
            state: Rc::new(RefCell::new(state)),
            mode: Rc::new(Cell::new(mode)),
        }
    }

    /// Borrows the shared presentation storage for borrow-state checks.
    #[cfg(test)]
    pub(crate) fn state(&self) -> &Rc<RefCell<ModeTreeState>> {
        &self.state
    }

    /// Borrows the shared routing identity without retaining presentation state.
    pub(crate) fn mode(&self) -> &Rc<Cell<Option<ModeId>>> {
        &self.mode
    }

    /// Borrows presentation state only; callers release it before invoking behaviour.
    pub fn borrow(&self) -> Ref<'_, ModeTreeState> {
        self.state
            .borrow()
    }

    /// Mutably borrows presentation state only, never its separate screen or identity.
    pub fn borrow_mut(&self) -> RefMut<'_, ModeTreeState> {
        self.state
            .borrow_mut()
    }

    /// Captures weak data identities without extending storage lifetime.
    pub(super) fn downgrade(&self) -> WeakTreeModel {
        WeakTreeModel(Rc::downgrade(&self.state), Rc::downgrade(&self.mode))
    }

    /// Copies the non-owning hosting-pane identity without retaining a state borrow.
    pub(crate) fn pane_handle(&self) -> ModePane {
        self.borrow()
            .pane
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

    /// Lends the screen slot for transfer to/from a writer under the `with_screen` re-entry restriction.
    /// `None` denotes a screen temporarily owned by its writer, not an uninitialized mode.
    pub(crate) fn with_screen_slot<R>(&self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        let screen = self.screen();
        access(&mut screen.borrow_mut())
    }

    /// The screen has its own borrow so preview preparation can read the tree's state.
    pub(super) fn screen(&self) -> Rc<RefCell<Option<Box<Screen>>>> {
        Rc::clone(
            &self
                .borrow()
                .screen,
        )
    }

    /// Adds an owned row, restoring saved expansion/tag state without rebuilding lines.
    pub(crate) fn add(
        &self,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        object_id: ObjectTag,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: bool,
    ) -> TreeNodeId {
        self.borrow_mut()
            .items
            .add(parent, itemdata, object_id, name, text, expanded)
    }

    /// Copies the preview view label for the next draw.
    pub(super) fn set_view_name(&self, name: &[u8]) {
        self.borrow_mut()
            .view_name = Some(BString::from(name));
    }

    /// Makes a row use parent presentation even when it has no children.
    pub(super) fn draw_as_parent(&self, item: TreeNodeId) {
        self.borrow_mut()
            .item_mut(item)
            .draw_as_parent = true;
    }

    /// Prevents future tagging without clearing an already stored tag.
    pub(super) fn disable_tag(&self, item: TreeNodeId) {
        self.borrow_mut()
            .item_mut(item)
            .no_tag = true;
    }

    /// Sets name alignment for an existing row without drawing it.
    pub(super) fn align(&self, item: TreeNodeId, align: Align) {
        self.borrow_mut()
            .item_mut(item)
            .align = align;
    }

    /// Unlinks and releases a subtree; visible lines must subsequently be rebuilt.
    pub(super) fn remove(&self, item: TreeNodeId) {
        self.borrow_mut()
            .items
            .remove(item);
    }

    /// Moves up within visible rows, optionally wrapping, without drawing.
    pub(super) fn up(&self, wrap: bool) {
        let mut state = self.borrow_mut();
        let count = state
            .items
            .lines()
            .len() as u32;
        let height = state.height;
        state
            .cursor
            .up(count, height, wrap);
    }

    /// Moves down and scrolls without drawing; false means empty or blocked at the end.
    pub(super) fn down(&self, wrap: bool) -> bool {
        let mut state = self.borrow_mut();
        let count = state
            .items
            .lines()
            .len() as u32;
        let height = state.height;
        state
            .cursor
            .down(count, height, wrap)
    }

    /// Clones the selected payload, or yields `TreeItem::None` for an empty list.
    pub(super) fn current_item(&self) -> TreeItem {
        let state = self.borrow();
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

    /// Copies the selected row name; requires a nonempty visible list.
    pub(super) fn current_name(&self) -> BString {
        let state = self.borrow();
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

    /// Resets selection and scrolling to row zero without drawing.
    pub(super) fn select_top(&self) {
        self.borrow_mut()
            .cursor
            .select_top();
    }

    /// Finds a visible object tag, excluding hidden descendants.
    pub(super) fn line_for_tag(&self, object_id: ObjectTag) -> Option<u32> {
        self.borrow()
            .items
            .line_for_tag(object_id)
    }

    /// Selects a visible tag, or clamps a missing selection if rows remain.
    pub(super) fn set_current(&self, object_id: ObjectTag) -> bool {
        let found = self.line_for_tag(object_id);
        let mut state = self.borrow_mut();
        let count = state
            .items
            .lines()
            .len() as u32;
        let height = state.height;
        state
            .cursor
            .select_tag(found, count, height)
    }

    /// Counts tagged visible rows, excluding collapsed descendants.
    pub(super) fn tagged_count(&self) -> u32 {
        self.borrow()
            .items
            .tagged_count()
    }

    /// Copies tagged payloads before the caller can mutate or close the tree.
    pub(super) fn tagged_snapshot(&self) -> Vec<TreeItem> {
        self.borrow()
            .items
            .tagged_snapshot()
    }

    /// Expands ancestors of a matched node and returns its stable object tag.
    pub fn reveal_search_result(&self, item: TreeNodeId) -> ObjectTag {
        let mut state = self.borrow_mut();
        let tag = state
            .item(item)
            .object_id;
        let mut parent = state
            .item(item)
            .parent;
        while let Some(id) = parent {
            let node = state.item_mut(id);
            node.expanded = true;
            parent = node.parent;
        }
        tag
    }

    /// Resolves list height from a prepared reservation or current preview policy.
    pub(super) fn set_height(&self, screen_y: u32, height: Option<u32>) {
        let mut state = self.borrow_mut();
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

    /// Moves up one snapshotted viewport without wrapping past the first row.
    pub(super) fn page_up(&self) {
        let height = self
            .borrow()
            .height;
        for _ in 0..height {
            if self
                .borrow()
                .cursor
                .current()
                == 0
            {
                break;
            }
            self.up(true);
        }
    }

    /// Moves down one snapshotted viewport without wrapping; requires a nonempty list.
    pub(super) fn page_down(&self) {
        let (height, last) = {
            let state = self.borrow();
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
                .borrow()
                .cursor
                .current()
                == last
            {
                break;
            }
            self.down(true);
        }
    }

    /// Toggles an eligible node, excluding simultaneous ancestor/descendant tags.
    /// Returns whether a toggle occurred so the caller can apply post-tag movement.
    pub(super) fn toggle_tag(&self, current: TreeNodeId) -> bool {
        let mut state = self.borrow_mut();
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
        true
    }

    /// Clears visible tags, or tags eligible roots and children of disabled parents.
    pub(super) fn tag_visible_rows(&self, tag: bool) {
        let mut state = self.borrow_mut();
        for row in 0..state
            .items
            .lines()
            .len()
        {
            let id = state
                .items
                .lines()[row]
                .item;
            let should_tag = if !tag {
                false
            } else {
                let item = state.item(id);
                if let Some(parent) = item.parent {
                    state
                        .item(parent)
                        .no_tag
                } else {
                    !item.no_tag
                }
            };
            state
                .item_mut(id)
                .tagged = should_tag;
        }
    }

    /// Collapses the current branch or its parent, selecting it before a rebuild.
    /// A flat/collapsed root instead moves up; true requests a rebuild.
    pub(super) fn collapse_current(&self, line: ModeTreeLine) -> bool {
        let target = {
            let state = self.borrow();
            let item = state.item(line.item);
            if line.flat != 0 || !item.expanded {
                item.parent
            } else {
                Some(line.item)
            }
        };
        let Some(target) = target else {
            self.up(false);
            return false;
        };
        let mut state = self.borrow_mut();
        let item = state.item_mut(target);
        item.expanded = false;
        let row = item.line;
        state
            .cursor
            .select_row(row);
        true
    }

    /// Expands a collapsed branch, otherwise moves down; true requests a rebuild.
    pub(super) fn expand_branch(&self, line: ModeTreeLine) -> bool {
        if line.flat != 0
            || self
                .borrow()
                .item(line.item)
                .expanded
        {
            self.down(false);
            return false;
        }
        self.borrow_mut()
            .item_mut(line.item)
            .expanded = true;
        true
    }

    /// Sets root expansion in root order; descendants retain their flags.
    pub(super) fn set_roots_expanded(&self, expanded: bool) {
        let mut state = self.borrow_mut();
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
                .expanded = expanded;
        }
    }

    /// Expands the selected row, returning whether its expansion changed.
    pub(super) fn expand_current(&self) -> bool {
        let mut state = self.borrow_mut();
        let row = state
            .cursor
            .current();
        state.expand_row(row)
    }

    /// Expands a visible tagged row, leaving absent/hidden tags unchanged.
    pub(super) fn expand(&self, object_id: ObjectTag) -> bool {
        let Some(row) = self.line_for_tag(object_id) else {
            return false;
        };
        self.borrow_mut()
            .expand_row(row)
    }

    /// Cycles preview Off → Big → Normal → Off without rebuilding.
    pub(super) fn cycle_preview(&self) {
        let mut state = self.borrow_mut();
        state.preview = match state.preview {
            ModeTreePreviewMode::Off => ModeTreePreviewMode::Big,
            ModeTreePreviewMode::Normal => ModeTreePreviewMode::Off,
            ModeTreePreviewMode::Big => ModeTreePreviewMode::Normal,
        };
    }

    /// Keeps the selection visible using current, not pre-rebuild, geometry.
    pub(super) fn scroll_into_view(&self) {
        let mut state = self.borrow_mut();
        let height = state.height;
        let count = state
            .items
            .lines()
            .len() as u32;
        state
            .cursor
            .scroll_into_view(count, height);
    }

    /// Saves selection and nodes before the caller resolves sorting and rebuilds rows.
    pub(super) fn begin_rebuild(&self) -> (ObjectTag, SortCriteria, Option<BString>) {
        let mut state = self.borrow_mut();
        let tag = if state
            .items
            .lines()
            .is_empty()
        {
            ObjectTag::None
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
                .object_id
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
    }

    /// Restores an unspecified selection and reads geometry after line/key preparation.
    /// Returns whether the caller must resolve preview height before selecting the saved tag.
    pub(super) fn prepare_rebuilt_geometry(&self, selected_object: &mut ObjectTag) -> bool {
        let mut state = self.borrow_mut();
        if !state
            .items
            .lines()
            .is_empty()
            && *selected_object == ObjectTag::None
        {
            *selected_object = state
                .item(
                    state
                        .line(
                            state
                                .cursor
                                .current(),
                        )
                        .item,
                )
                .object_id;
        }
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
    }
}

/// Owned list presentation and node/cursor/search state, without prompt or mode callbacks.
pub struct ModeTreeState {
    pane: ModePane,
    sort_crit: SortCriteria,
    view_name: Option<BString>,
    items: TreeItems,
    cursor: TreeCursor,
    width: u32,
    height: u32,
    screen: Rc<RefCell<Option<Box<Screen>>>>,
    prompt_cx: u32,
    prompt_top: i32,
    preview: ModeTreePreviewMode,
    search: TreeSearch,
    help: i32,
}

impl ModeTreeState {
    /// Starts empty tree storage with an independent screen slot and the supplied presentation policy.
    pub(crate) fn new(
        pane: ModePane,
        sort_crit: SortCriteria,
        height: u32,
        preview: ModeTreePreviewMode,
        search: TreeSearch,
    ) -> Self {
        Self {
            pane,
            sort_crit,
            view_name: None,
            items: TreeItems::default(),
            cursor: TreeCursor::default(),
            width: 0,
            height,
            screen: Rc::new(RefCell::new(Some(Box::default()))),
            prompt_cx: 0,
            prompt_top: 0,
            preview,
            search,
            help: 0,
        }
    }

    /// Copies the non-owning hosting-pane identity.
    pub fn pane(&self) -> ModePane {
        self.pane
    }

    /// Replaces the non-owning hosting-pane identity.
    #[cfg(test)]
    pub fn set_pane(&mut self, pane: ModePane) {
        self.pane = pane;
    }

    /// Copies the current sort policy without changing its cycle.
    pub fn sort_crit(&self) -> SortCriteria {
        self.sort_crit
    }

    /// Mutably borrows the current sort policy for input-driven changes.
    pub fn sort_crit_mut(&mut self) -> &mut SortCriteria {
        &mut self.sort_crit
    }

    /// Replaces the sort policy after a mode callback completes.
    pub(crate) fn set_sort_crit(&mut self, sort_crit: SortCriteria) {
        self.sort_crit = sort_crit;
    }

    /// Borrows the optional preview view label.
    pub fn view_name(&self) -> &Option<BString> {
        &self.view_name
    }

    /// Borrows current and saved tree rows without changing their ownership.
    pub fn items(&self) -> &TreeItems {
        &self.items
    }

    /// Mutably borrows tree rows for rebuilding their presentation.
    pub(crate) fn items_mut(&mut self) -> &mut TreeItems {
        &mut self.items
    }

    /// Takes all tree rows, leaving empty storage before their payloads are released.
    pub(crate) fn take_items(&mut self) -> TreeItems {
        mem::take(&mut self.items)
    }

    /// Copies the selection and viewport offset together.
    pub fn cursor(&self) -> TreeCursor {
        self.cursor
    }

    /// Mutably borrows the selection and viewport for navigation.
    pub fn cursor_mut(&mut self) -> &mut TreeCursor {
        &mut self.cursor
    }

    /// Returns the current list width in columns.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Replaces the current list width in columns.
    #[cfg(test)]
    pub fn set_width(&mut self, width: u32) {
        self.width = width;
    }

    /// Returns the current list height in rows.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Borrows the separately shared screen slot without borrowing its contents.
    pub fn screen(&self) -> &Rc<RefCell<Option<Box<Screen>>>> {
        &self.screen
    }

    /// Returns the last drawn prompt cursor column.
    #[cfg(test)]
    pub(crate) fn prompt_cx(&self) -> u32 {
        self.prompt_cx
    }

    /// Records the prompt cursor column after drawing.
    pub(crate) fn set_prompt_cx(&mut self, prompt_cx: u32) {
        self.prompt_cx = prompt_cx;
    }

    /// Returns the zero/nonzero flag placing the prompt at the top.
    pub fn prompt_top(&self) -> i32 {
        self.prompt_top
    }

    /// Replaces the zero/nonzero prompt placement flag.
    pub fn set_prompt_top(&mut self, prompt_top: i32) {
        self.prompt_top = prompt_top;
    }

    /// Copies the current preview space policy.
    pub fn preview(&self) -> ModeTreePreviewMode {
        self.preview
    }

    /// Replaces the preview space policy without rebuilding rows.
    #[cfg(test)]
    pub fn set_preview(&mut self, preview: ModeTreePreviewMode) {
        self.preview = preview;
    }

    /// Borrows the current search and filter choices.
    pub fn search(&self) -> &TreeSearch {
        &self.search
    }

    /// Mutably borrows search and filter choices for input handling.
    pub fn search_mut(&mut self) -> &mut TreeSearch {
        &mut self.search
    }

    /// Returns the zero/nonzero help visibility flag.
    pub fn help(&self) -> i32 {
        self.help
    }

    /// Replaces the help visibility flag without drawing.
    pub fn set_help(&mut self, help: i32) {
        self.help = help;
    }

    /// Expands one existing visible row and reports whether its flag changed.
    fn expand_row(&mut self, row: u32) -> bool {
        let id = self
            .line(row)
            .item;
        let node = self.item_mut(id);
        let changed = !node.expanded;
        node.expanded = true;
        changed
    }
    /// Borrows a current node whose ID must still belong to this tree.
    pub fn item(&self, id: TreeNodeId) -> &ModeTreeItem {
        self.items
            .item(id)
    }
    /// Mutably borrows a current node whose ID must still belong to this tree.
    pub(crate) fn item_mut(&mut self, id: TreeNodeId) -> &mut ModeTreeItem {
        self.items
            .item_mut(id)
    }
    /// Borrows a flattened visible row; its index must be within the current line list.
    pub fn line(&self, index: u32) -> &ModeTreeLine {
        &self
            .items
            .lines()[index as usize]
    }
    /// Clears tags in existing subtrees, including hidden descendants.
    pub(super) fn clear_tagged(&mut self, items: &[TreeNodeId]) {
        self.items
            .clear_tagged(items);
    }

    /// Finds the adjacent same-depth row without crossing an ancestor.
    pub(super) fn swap_neighbour(&self, direction: SwapDirection) -> Option<u32> {
        let current = self
            .cursor
            .current();
        let current_depth = self
            .line(current)
            .depth;
        let mut candidate = current;
        loop {
            candidate = match direction {
                SwapDirection::Up if candidate == 0 => return None,
                SwapDirection::Up => candidate - 1,
                SwapDirection::Down
                    if candidate + 1
                        >= self
                            .items
                            .lines()
                            .len() as u32 =>
                {
                    return None;
                }
                SwapDirection::Down => candidate + 1,
            };
            let depth = self
                .line(candidate)
                .depth;
            if depth <= current_depth {
                return (depth == current_depth).then_some(candidate);
            }
        }
    }
}

/// Direction in which a swap searches for the next same-depth visible row.
#[derive(Clone, Copy)]
pub enum SwapDirection {
    /// Searches preceding visible rows, skipping deeper descendants.
    Up,
    /// Searches following visible rows, skipping deeper descendants.
    Down,
}

/// Copyable visible-row projection of an owned node, mirroring `struct mode_tree_line`.
#[derive(Copy, Clone)]
pub struct ModeTreeLine {
    /// Node represented by this visible row in the current tree arena.
    pub item: TreeNodeId,
    /// Nesting level used for row indentation, with zero for root nodes.
    pub depth: u32,
    /// Nonzero for the last visible sibling at this level.
    pub last: i32,
    /// Nonzero when all siblings at this level have no children.
    pub flat: i32,
}

/// Owned row text/payload and child identities, mirroring `struct mode_tree_item`.
/// The object tag restores expansion and tagging across rebuilds.
pub struct ModeTreeItem {
    parent: Option<TreeNodeId>,
    itemdata: TreeItem,
    line: u32,
    key: Key,
    keystr: BString,
    keylen: usize,
    /// Stable model-object identity, distinct from the arena node ID and the tagging flag.
    object_id: ObjectTag,
    name: BString,
    text: Option<BString>,
    expanded: bool,
    tagged: bool,
    draw_as_parent: bool,
    no_tag: bool,
    align: Align,
    children: Vec<TreeNodeId>,
}

impl ModeTreeItem {
    /// Copies the parent node identity, if this row is not a root.
    pub(crate) fn parent(&self) -> Option<TreeNodeId> {
        self.parent
    }

    /// Borrows the mode-specific payload without extending its lifetime.
    pub fn itemdata(&self) -> &TreeItem {
        &self.itemdata
    }

    /// Returns the row's current visible line index.
    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// Copies the row accelerator key.
    pub fn key(&self) -> Key {
        self.key
    }

    /// Replaces the row accelerator key.
    #[cfg(test)]
    pub fn set_key(&mut self, key: Key) {
        self.key = key;
    }

    /// Borrows the prepared accelerator label.
    pub(crate) fn keystr(&self) -> &BString {
        &self.keystr
    }

    /// Returns the prepared accelerator label length in bytes.
    pub(crate) fn keylen(&self) -> usize {
        self.keylen
    }

    /// Borrows the owned row name for rendering or matching.
    pub fn name(&self) -> &BString {
        &self.name
    }

    /// Replaces the owned row name without rebuilding visible lines.
    #[cfg(test)]
    pub fn set_name(&mut self, name: BString) {
        self.name = name;
    }

    /// Borrows the optional row detail text.
    pub(crate) fn text(&self) -> Option<&BString> {
        self.text
            .as_ref()
    }

    /// Returns whether this row's children are expanded.
    pub(crate) fn expanded(&self) -> bool {
        self.expanded
    }

    /// Returns whether this row is tagged.
    pub fn tagged(&self) -> bool {
        self.tagged
    }

    /// Returns whether the preview should use this row's parent.
    pub(crate) fn draw_as_parent(&self) -> bool {
        self.draw_as_parent
    }

    /// Copies the row name alignment policy.
    pub(crate) fn align(&self) -> Align {
        self.align
    }

    /// Borrows child identities in sibling order.
    pub(crate) fn children(&self) -> &Vec<TreeNodeId> {
        &self.children
    }
}

/// Traversal direction for wrapped preorder search, mirroring `enum mode_tree_search_dir`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeTreeSearchDirection {
    /// Visits later preorder nodes first, wrapping to the start of the tree.
    Forward,
    /// Visits earlier preorder nodes first, wrapping to the end of the tree.
    Backward,
}

/// Literal byte matching with the ASCII folding used by mode searches.
pub(crate) fn literal_matches(data: &[u8], pattern: &[u8], ignore_case: bool) -> bool {
    if pattern.is_empty() {
        return true;
    }
    data.windows(pattern.len())
        .any(|candidate| {
            if ignore_case {
                candidate.eq_ignore_ascii_case(pattern)
            } else {
                candidate == pattern
            }
        })
}

/// Chooses smart-case folding unless the pattern contains an ASCII uppercase byte.
pub(super) fn is_lowercase(value: &[u8]) -> bool {
    !value
        .iter()
        .any(u8::is_ascii_uppercase)
}

/// Search/filter bytes and their smart-case/direction choices; no matching callbacks.
#[derive(Clone)]
pub struct TreeSearch {
    pattern: Option<BString>,
    filter: Option<BString>,
    direction: ModeTreeSearchDirection,
    ignore_case: i32,
    no_matches: bool,
}

impl TreeSearch {
    /// Copies an optional initial filter with no search pattern and forward direction.
    pub(crate) fn new(filter: Option<&BStr>) -> Self {
        Self {
            pattern: None,
            filter: filter.map(BString::from),
            direction: ModeTreeSearchDirection::Forward,
            ignore_case: 0,
            no_matches: false,
        }
    }
    /// Borrows the stored format filter, or `None` when filtering is disabled.
    pub fn filter(&self) -> Option<&BStr> {
        self.filter
            .as_ref()
            .map(|filter| filter.as_bstr())
    }
    /// Whether filtering produced no rows before the unfiltered fallback rebuild.
    pub(super) fn no_matches(&self) -> bool {
        self.no_matches
    }
    /// Records the filtered build outcome independently of its unfiltered fallback.
    pub(super) fn set_no_matches(&mut self, no_matches: bool) {
        self.no_matches = no_matches;
    }
    /// Chooses traversal direction without changing the stored pattern.
    pub fn set_direction(&mut self, direction: ModeTreeSearchDirection) {
        self.direction = direction;
    }
    /// Replaces the literal pattern and smart case; empty/cancelled input clears only the pattern.
    pub fn set_pattern(&mut self, input: Option<&[u8]>) {
        if input.is_none_or(<[u8]>::is_empty) {
            self.pattern = None;
        } else {
            let pattern = input.expect("nonempty search input");
            self.pattern = Some(BString::from(pattern));
            self.ignore_case = i32::from(is_lowercase(pattern));
        }
    }
    /// Replaces the format filter; empty/cancelled input disables filtering.
    pub fn set_filter(&mut self, input: Option<&[u8]>) {
        self.filter = if input.is_none_or(<[u8]>::is_empty) {
            None
        } else {
            input.map(BString::from)
        };
    }
    /// Borrows the literal pattern retained for one synchronous search.
    pub fn pattern(&self) -> Option<&BStr> {
        self.pattern
            .as_ref()
            .map(|pattern| pattern.as_bstr())
    }
    /// Supplies the existing zero/nonzero folding flag to a row matcher.
    pub fn ignore_case(&self) -> i32 {
        self.ignore_case
    }
    /// Matches the row's C-string name when the controller has no specialized match result.
    pub fn matches_name(&self, name: &[u8], pattern: &BStr) -> bool {
        literal_matches(c_string_bytes(name), c_string_bytes(pattern), self.ignore_case != 0)
    }
    /// Begins wrapped preorder traversal, including hidden children but excluding the current row.
    pub fn walk(&self, state: &ModeTreeState) -> TreeSearchWalk {
        let nodes = state
            .items
            .snapshot_nodes();
        let current = state
            .line(
                state
                    .cursor
                    .current(),
            )
            .item;
        let current_index = nodes
            .iter()
            .position(|item| *item == current)
            .expect("current mode tree line must belong to the item tree");
        TreeSearchWalk {
            nodes,
            current_index,
            distance: 1,
            direction: self.direction,
            found: None,
        }
    }
}

/// One synchronous row-matching outcome, supplied only after the controller has run that row's matcher.
pub enum TreeSearchResult {
    /// The offered node matched, ending traversal with that node selected as the result.
    Match,
    /// The offered node did not match, allowing traversal to the next candidate.
    NoMatch,
}

/// A preorder ID snapshot, not a snapshot of row values or pre-collected matches.
/// Each candidate's current payload/name is read by the caller immediately before matching.
pub struct TreeSearchWalk {
    nodes: Vec<TreeNodeId>,
    current_index: usize,
    distance: usize,
    direction: ModeTreeSearchDirection,
    found: Option<TreeNodeId>,
}

impl TreeSearchWalk {
    /// Offers the next node after the preceding result, stopping at the first match.
    pub fn next_candidate(&mut self) -> Option<TreeNodeId> {
        if self
            .found
            .is_some()
            || self.distance
                >= self
                    .nodes
                    .len()
        {
            return None;
        }
        let index = if self.direction == ModeTreeSearchDirection::Forward {
            (self.current_index + self.distance)
                % self
                    .nodes
                    .len()
        } else {
            (self.current_index
                + self
                    .nodes
                    .len()
                - self.distance)
                % self
                    .nodes
                    .len()
        };
        self.distance += 1;
        Some(self.nodes[index])
    }
    /// Commits the outcome for the node just offered, without invoking any behaviour.
    pub fn record_result(&mut self, node: TreeNodeId, result: TreeSearchResult) {
        if matches!(result, TreeSearchResult::Match) {
            self.found = Some(node);
        }
    }
    /// Returns the first accepted node, or `None` after an unsuccessful traversal.
    pub fn found(&self) -> Option<TreeNodeId> {
        self.found
    }
}

/// Node ownership, saved expansion/tag state, and the flattened visible rows.
/// IDs are never reused; rebuilds restore state by object tag.
#[derive(Default)]
pub struct TreeItems {
    roots: Vec<TreeNodeId>,
    nodes: BTreeMap<TreeNodeId, ModeTreeItem>,
    saved_roots: Vec<TreeNodeId>,
    saved_nodes: BTreeMap<TreeNodeId, ModeTreeItem>,
    next_node_id: u64,
    lines: Vec<ModeTreeLine>,
    depth: u32,
    max_depth: u32,
}

impl TreeItems {
    /// Finds the first saved node with this tag in preorder, including collapsed children.
    pub(super) fn find_saved_item(&self, roots: &[TreeNodeId], object_id: ObjectTag) -> Option<&ModeTreeItem> {
        for id in roots {
            let item = &self.saved_nodes[id];
            if item.object_id == object_id {
                return Some(item);
            }
            if let Some(found) = self.find_saved_item(&item.children, object_id) {
                return Some(found);
            }
        }
        None
    }
    /// Drops a registered subtree after its caller unlinks it from its siblings.
    pub(super) fn remove_subtree(&mut self, target: TreeNodeId) {
        let item = self
            .nodes
            .remove(&target)
            .expect("mode tree item must belong to the tree");
        for child in item.children {
            self.remove_subtree(child);
        }
    }
    /// Appends subtree IDs in preorder, regardless of expansion state.
    pub(super) fn collect_nodes(&self, roots: &[TreeNodeId], collected: &mut Vec<TreeNodeId>) {
        for id in roots {
            collected.push(*id);
            self.collect_nodes(
                &self
                    .item(*id)
                    .children,
                collected,
            );
        }
    }
    /// Borrows an existing node in the current, not saved, tree.
    pub(super) fn item(&self, id: TreeNodeId) -> &ModeTreeItem {
        self.nodes
            .get(&id)
            .expect("mode tree node is absent")
    }
    /// Mutably borrows an existing node in the current tree.
    pub(super) fn item_mut(&mut self, id: TreeNodeId) -> &mut ModeTreeItem {
        self.nodes
            .get_mut(&id)
            .expect("mode tree node is absent")
    }
    /// Borrows current root IDs in row order.
    pub(super) fn roots(&self) -> &[TreeNodeId] {
        &self.roots
    }
    /// Visible preorder rows; indices and IDs expire when the tree is rebuilt.
    pub fn lines(&self) -> &[ModeTreeLine] {
        &self.lines
    }
    /// Deepest visible row's zero-based nesting depth, used for alignment storage.
    pub(super) fn max_depth(&self) -> u32 {
        self.max_depth
    }
    /// Copies preorder IDs, including hidden children, before search callbacks run.
    pub(crate) fn snapshot_nodes(&self) -> Vec<TreeNodeId> {
        let mut nodes = Vec::with_capacity(
            self.nodes
                .len(),
        );
        self.collect_nodes(&self.roots, &mut nodes);
        nodes
    }
    /// Clears tags recursively, including collapsed descendants.
    pub(super) fn clear_tagged(&mut self, items: &[TreeNodeId]) {
        for id in items {
            let children = self
                .item(*id)
                .children
                .clone();
            self.item_mut(*id)
                .tagged = false;
            self.clear_tagged(&children);
        }
    }
    /// Inserts an owned row and restores saved expansion/tagging by object tag.
    /// Only roots or children of expanded parents retain their saved tags.
    pub(super) fn add(
        &mut self,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        object_id: ObjectTag,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: bool,
    ) -> TreeNodeId {
        let text_log = match text {
            Some(text) => c_string_bytes(text),
            None => b"",
        };
        soma_platform::log_debug!(
            "mode_tree_add: {object_id:?}, {} {}",
            LogBytes::new(c_string_bytes(name)),
            LogBytes::new(text_log)
        );
        let saved = self.find_saved_item(&self.saved_roots, object_id);
        let preserve_tagged = parent.is_none_or(|parent| {
            self.item(parent)
                .expanded
        });
        let (item_expanded, item_tagged) = match saved {
            Some(saved) if preserve_tagged => (saved.expanded, saved.tagged),
            Some(saved) => (saved.expanded, false),
            None => (expanded, false),
        };
        let id = TreeNodeId::new(self.next_node_id);
        self.next_node_id += 1;
        let item = ModeTreeItem {
            parent,
            itemdata,
            line: 0,
            key: Key::default(),
            keystr: BString::default(),
            keylen: 0,
            object_id,
            name: BString::from(name),
            text: text.map(BString::from),
            expanded: item_expanded,
            tagged: item_tagged,
            draw_as_parent: false,
            no_tag: false,
            align: Align::Default,
            children: Vec::new(),
        };
        self.nodes
            .insert(id, item);
        if let Some(parent) = parent {
            self.item_mut(parent)
                .children
                .push(id);
        } else {
            self.roots
                .push(id);
        }
        id
    }
    /// Unlinks and drops a subtree without updating flattened lines.
    pub(super) fn remove(&mut self, item: TreeNodeId) {
        let parent = self
            .item(item)
            .parent;
        if let Some(parent) = parent {
            self.item_mut(parent)
                .children
                .retain(|id| *id != item);
        } else {
            self.roots
                .retain(|id| *id != item);
        }
        self.remove_subtree(item);
    }
    /// Drops current roots and payloads, leaving saved state and lines untouched.
    pub(super) fn clear_nodes(&mut self) {
        self.roots
            .clear();
        self.nodes
            .clear();
    }
    /// Moves current nodes into saved storage for restoration by tag.
    pub(super) fn begin_rebuild(&mut self) {
        self.saved_roots = mem::take(&mut self.roots);
        self.saved_nodes = mem::take(&mut self.nodes);
    }
    /// Releases saved payloads before clearing line metadata and returning roots for flattening.
    pub(super) fn finish_rebuild(&mut self) -> Vec<TreeNodeId> {
        self.saved_roots
            .clear();
        self.saved_nodes
            .clear();
        self.lines
            .clear();
        self.max_depth = 0;
        self.roots
            .clone()
    }
    /// Records traversal depth; returns 1 if every sibling is a leaf, otherwise 0.
    pub(super) fn enter_depth(&mut self, roots: &[TreeNodeId], depth: u32) -> i32 {
        self.depth = depth;
        self.max_depth = self
            .max_depth
            .max(depth);
        roots
            .iter()
            .all(|id| {
                self.item(*id)
                    .children
                    .is_empty()
            }) as i32
    }
    /// Appends a visible row, returning expansion/children/payload for borrow-free orchestration.
    pub(super) fn push_line(
        &mut self,
        id: TreeNodeId,
        depth: u32,
        last: bool,
        flat: i32,
    ) -> (u32, bool, Vec<TreeNodeId>, TreeItem) {
        let line = self
            .lines
            .len() as u32;
        self.lines
            .push(ModeTreeLine {
                item: id,
                depth,
                last: last as i32,
                flat,
            });
        let node = self.item_mut(id);
        node.line = line;
        (
            line,
            node.expanded,
            node.children
                .clone(),
            node.itemdata
                .clone(),
        )
    }
    /// Stores a prepared key or numeric/Meta-letter default; `UNKNOWN` disables shortcuts.
    /// A node removed while preparing its key is left untouched.
    pub(super) fn assign_key(
        &mut self,
        characters: &LoggedCharacterTable,
        id: TreeNodeId,
        line: u32,
        key: Option<Key>,
    ) {
        let Some(node) = self
            .nodes
            .get_mut(&id)
        else {
            return;
        };
        node.key = match key {
            Some(Key::UNKNOWN) => Key::NONE,
            Some(key) => key,
            None if line < 10 => Key::from((u32::from(b'0') + line) as u64),
            None if line < 36 => Key::from((u32::from(b'a') + line - 10) as u64) | KeyModifiers::META,
            None => Key::NONE,
        };
        if node.key == Key::NONE {
            node.keystr
                .clear();
            node.keylen = 0;
        } else {
            node.keystr = node
                .key
                .name(characters, false);
            node.keylen = node
                .keystr
                .len();
        }
    }
    /// Finds the first visible row with this object tag, excluding hidden nodes.
    pub(super) fn line_for_tag(&self, object_id: ObjectTag) -> Option<u32> {
        self.lines
            .iter()
            .position(|line| {
                self.item(line.item)
                    .object_id
                    == object_id
            })
            .map(|index| index as u32)
    }
    /// Counts tagged visible rows; collapsed descendants do not contribute.
    pub(super) fn tagged_count(&self) -> u32 {
        self.lines
            .iter()
            .filter(|line| {
                self.item(line.item)
                    .tagged
            })
            .count() as u32
    }
    /// Clones tagged visible payloads in row order before callbacks can mutate the tree.
    pub(super) fn tagged_snapshot(&self) -> Vec<TreeItem> {
        self.lines
            .iter()
            .filter_map(|line| {
                let item = self.item(line.item);
                item.tagged
                    .then(|| {
                        item.itemdata
                            .clone()
                    })
            })
            .collect()
    }
}

/// Selected row and scroll position, both zero-based with zero retained for an empty list.
#[derive(Clone, Copy, Debug, Default)]
pub struct TreeCursor {
    current: u32,
    offset: u32,
}

/// Computes the top row needed to expose a selection below a viewport starting at zero.
pub(super) fn offset_if_past_window(current: u32, height: u32) -> Option<u32> {
    // A height callback can leave the list at zero rows; C then never scrolls.
    if height != 0 && current >= height {
        Some(current - height + 1)
    } else {
        None
    }
}

impl TreeCursor {
    /// Zero-based selected row; an empty tree retains zero without a selectable row.
    pub fn current(&self) -> u32 {
        self.current
    }
    /// Zero-based visible row at the viewport top.
    pub fn offset(&self) -> u32 {
        self.offset
    }
    /// Selects an existing visible row without scrolling.
    pub fn select_row(&mut self, row: u32) {
        self.current = row;
    }
    /// Resets selection and viewport to the first row.
    pub(super) fn select_top(&mut self) {
        self.current = 0;
        self.offset = 0;
    }
    /// Keeps the viewport unless the list shrank or the selection is no longer visible.
    pub(super) fn scroll_into_view(&mut self, count: u32, height: u32) {
        if height == 0 {
            return;
        }
        self.offset = self
            .offset
            .min(count.saturating_sub(height));
        if self.current < self.offset {
            self.offset = self.current;
        } else if self.current >= self.offset + height {
            self.offset = self.current - height + 1;
        }
    }
    /// Selects a resolved visible tag, or clamps a missing selection to the last row.
    pub(super) fn select_tag(&mut self, found: Option<u32>, count: u32, height: u32) -> bool {
        if let Some(found) = found {
            self.current = found;
            self.scroll_into_view(count, height);
            return true;
        }
        if self.current >= count {
            if count == 0 {
                return false;
            }
            self.current = count - 1;
            self.scroll_into_view(count, height);
        }
        false
    }
    /// Selects the final row of a nonempty list and positions its viewport.
    pub fn select_last(&mut self, count: u32, height: u32) {
        self.current = count - 1;
        self.offset = offset_if_past_window(self.current, height).unwrap_or(0);
    }
    /// Moves up one row, scrolling or optionally wrapping; empty lists are unchanged.
    pub(super) fn up(&mut self, count: u32, height: u32, wrap: bool) {
        if count == 0 {
            return;
        }
        if self.current == 0 {
            if wrap {
                self.current = count - 1;
                if count >= height {
                    self.offset = count - height;
                }
            }
        } else {
            self.current -= 1;
            if self.current < self.offset {
                self.offset -= 1;
            }
        }
    }
    /// Moves down one row and scrolls, optionally wrapping; returns false if empty or blocked.
    pub(super) fn down(&mut self, count: u32, height: u32, wrap: bool) -> bool {
        if count == 0 {
            return false;
        }
        if self.current == count - 1 {
            if !wrap {
                return false;
            }
            self.select_top();
        } else {
            self.current += 1;
            // A zero-row list can scroll once its offset is nonzero.
            let window_end = self.offset + height;
            if window_end != 0 && self.current >= window_end {
                self.offset += 1;
            }
        }
        true
    }
}

/// Test access to node traversal, mutable rows, expansion state and initial search state.
#[cfg(test)]
pub mod test_hooks {
    use super::{BStr, ModeTreeItem, ModeTreeState, TreeItems, TreeNodeId, TreeSearch};

    /// Snapshots preorder node identities, including collapsed descendants.
    pub fn snapshot_nodes(items: &TreeItems) -> Vec<TreeNodeId> {
        items.snapshot_nodes()
    }

    /// Mutably borrows an existing node from the tree's current state.
    pub fn item_mut(tree: &mut ModeTreeState, id: TreeNodeId) -> &mut ModeTreeItem {
        tree.item_mut(id)
    }

    /// Whether a row's children are expanded.
    pub fn expanded(item: &ModeTreeItem) -> bool {
        item.expanded()
    }

    /// Creates search state with an optional initial format filter.
    pub fn new_search(filter: Option<&BStr>) -> TreeSearch {
        TreeSearch::new(filter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode::list::test_fixtures;

    /// Saved row state follows model identities while each owner table grows.
    #[test]
    fn expanded_and_tagged_rows_survive_owner_table_growth() {
        use soma_kernel::geometry::Size;
        use soma_kernel::target::ResolvedTarget;
        use soma_mux::session::sessions::Sessions;

        use crate::mode::list::mode_tree::{ModeTree, TreeKeys};
        use crate::mode::mode_ctx::ModeCtx;
        use crate::mode::modes::Modes;
        use crate::mode::tree::window_tree_item::{WindowTreeItem, WindowTreeItemKind};
        use crate::mode::tree::window_tree_mode_state::{WINDOW_TREE_MODE, WindowTreeModeState};
        use crate::test_fixtures::{PaneFixture, UiFixture};

        fn hierarchy(fixture: &UiFixture, name: &[u8]) -> ResolvedTarget {
            let session = fixture.session(name);
            let window = fixture.window(Size {
                width: 40,
                height: 12,
            });
            let pane = fixture.add_pane(window, None, Default::default());
            fixture.init_layout(window, pane);
            let mux = fixture.mux();
            let link = Sessions::new(mux)
                .link_window(session, window, 0)
                .unwrap();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link));
            });
            ResolvedTarget {
                session: Some(session),
                winlink: Some(link),
                window: Some(window),
                pane: Some(pane),
                ..ResolvedTarget::ZEROED
            }
        }

        for kind in [WindowTreeItemKind::Session, WindowTreeItemKind::Window, WindowTreeItemKind::Pane] {
            let fixture = PaneFixture::new(0);
            let owner = fixture.ui();
            let ui = owner.borrow();
            let target = hierarchy(owner, b"stable-row");
            let modes = Modes::new(ui);
            let id = modes.insert_entry(fixture.pane(), None, &WINDOW_TREE_MODE);
            let (state, tree) = ui.with_mode(|input| {
                let context = ModeCtx::new(ui, input, id);
                let tree = ui
                    .mux()
                    .with_registry(|registry| {
                        ModeTree::new::<WindowTreeModeState>(
                            ui,
                            id,
                            registry
                                .pane(fixture.pane())
                                .unwrap(),
                            None,
                            &[],
                        )
                    });
                let state = context.install_state(WindowTreeModeState::new(tree.clone(), target), true);
                (state, tree)
            });
            assert_eq!(modes.finish_entry(id, true), Some(id));
            tree.rebuild(ui);
            let row = WindowTreeItem {
                r#type: kind,
                session: target
                    .session
                    .unwrap(),
                winlink: (kind != WindowTreeItemKind::Session).then_some(0),
                pane: (kind == WindowTreeItemKind::Pane).then_some(
                    target
                        .pane
                        .unwrap(),
                ),
            };
            let node = {
                let model = tree
                    .model()
                    .borrow();
                model
                    .items()
                    .snapshot_nodes()
                    .into_iter()
                    .find(|id| {
                        model
                            .item(*id)
                            .itemdata()
                            .tree()
                            == row
                    })
                    .unwrap()
            };
            TreeKeys::new(&tree).toggle_tag(node, false);
            // Rebuilt parents request collapse, so retaining their expansion is observable.
            state
                .borrow_mut()
                .set_type(WindowTreeItemKind::Session);
            for index in 0..64 {
                hierarchy(owner, format!("growth-{index}").as_bytes());
            }
            tree.rebuild(ui);
            let model = tree
                .model()
                .borrow();
            let node = model
                .items()
                .snapshot_nodes()
                .into_iter()
                .find(|id| {
                    model
                        .item(*id)
                        .itemdata()
                        .tree()
                        == row
                })
                .unwrap();
            let item = model.item(node);
            assert!(item.expanded(), "{kind:?} lost its expansion");
            assert!(item.tagged(), "{kind:?} lost its tag");
            drop(model);
            assert!(
                modes
                    .release_current(fixture.pane())
                    .is_some()
            );
        }
    }

    mod tree_items {
        use super::*;

        mod rebuild_state {
            use super::*;

            /// Given a tagged child under an expanded parent, when rebuilt under a collapsed parent,
            /// then expansion survives, the hidden tag clears and removing the parent drops its subtree.
            #[test]
            fn rebuilding_restores_expansion_but_not_hidden_tags() {
                // Given
                let mut items = TreeItems::default();
                let parent = items.add(None, TreeItem::None, ObjectTag::Value(1), b"parent", None, true);
                let child = items.add(Some(parent), TreeItem::None, ObjectTag::Value(2), b"child", None, true);
                items
                    .item_mut(child)
                    .tagged = true;
                let sibling = items.add(None, TreeItem::None, ObjectTag::Value(3), b"sibling", None, false);
                assert_eq!(items.snapshot_nodes(), [parent, child, sibling]);

                // When
                items.begin_rebuild();
                let parent = items.add(None, TreeItem::None, ObjectTag::Value(1), b"parent", None, false);
                items
                    .item_mut(parent)
                    .expanded = false;
                let child = items.add(Some(parent), TreeItem::None, ObjectTag::Value(2), b"child", None, false);
                let sibling = items.add(None, TreeItem::None, ObjectTag::Value(3), b"sibling", None, true);
                items.finish_rebuild();

                // Then
                assert_eq!(
                    (
                        items
                            .item(child)
                            .expanded,
                        items
                            .item(child)
                            .tagged
                    ),
                    (true, false)
                );
                assert!(
                    !items
                        .item(sibling)
                        .expanded
                );
                assert_eq!(items.snapshot_nodes(), [parent, child, sibling]);
                items.remove(parent);
                assert_eq!(items.snapshot_nodes(), [sibling]);
            }
        }

        #[test]
        fn saved_state_preserves_expansion_and_visible_tags() {
            for (has_saved, preserve_tagged, expanded, expected) in [
                (true, true, false, (true, true)),
                (true, false, false, (true, false)),
                (false, true, true, (true, false)),
                (false, true, false, (false, false)),
            ] {
                let mut items = TreeItems::default();
                if has_saved {
                    let saved = items.add(None, TreeItem::None, ObjectTag::Value(9), b"saved", None, true);
                    items
                        .item_mut(saved)
                        .tagged = true;
                    items.begin_rebuild();
                }
                let parent = (!preserve_tagged)
                    .then(|| items.add(None, TreeItem::None, ObjectTag::Value(1), b"parent", None, false));
                let restored = items.add(parent, TreeItem::None, ObjectTag::Value(9), b"saved", None, expanded);
                let restored = items.item(restored);
                assert_eq!((restored.expanded, restored.tagged), expected);
            }
        }

        /// A reused slot issues a key with a newer generation, so its row starts fresh, and a different kind of
        /// object with the same slot and generation is a different row; only the same key gets its state back.
        #[test]
        fn saved_state_follows_the_whole_typed_key() {
            use soma_kernel::model_key::{PaneKey, SessionKey};
            use soma_slots::slot_map::SlotMap;
            let mut panes = SlotMap::<PaneKey, ()>::new();
            let retired = panes.insert(());
            panes.remove(retired);
            let replacement = panes.insert(());
            let session = SlotMap::<SessionKey, ()>::new().insert(());
            for (rebuilt, expected) in [
                (ObjectTag::Pane(retired), (true, true)),
                (ObjectTag::Pane(replacement), (false, false)),
                (ObjectTag::Session(session), (false, false)),
            ] {
                let mut items = TreeItems::default();
                let saved = items.add(None, TreeItem::None, ObjectTag::Pane(retired), b"row", None, true);
                items
                    .item_mut(saved)
                    .tagged = true;
                items.begin_rebuild();
                let restored = items.add(None, TreeItem::None, rebuilt, b"row", None, false);
                let restored = items.item(restored);
                assert_eq!((restored.expanded, restored.tagged), expected, "{rebuilt:?}");
            }
        }

        fn item(tag: u64) -> ModeTreeItem {
            ModeTreeItem {
                parent: None,
                itemdata: TreeItem::None,
                line: 0,
                key: Key::NONE,
                keystr: BString::default(),
                keylen: 0,
                object_id: ObjectTag::Value(tag),
                name: BString::default(),
                text: None,
                expanded: false,
                tagged: false,
                draw_as_parent: false,
                no_tag: false,
                align: Align::Default,
                children: Vec::new(),
            }
        }

        fn add_child(
            items: &mut BTreeMap<TreeNodeId, ModeTreeItem>,
            parent: TreeNodeId,
            child: TreeNodeId,
            tag: u64,
        ) {
            let mut child_item = item(tag);
            child_item.parent = Some(parent);
            items.insert(child, child_item);
            items
                .get_mut(&parent)
                .unwrap()
                .children
                .push(child);
        }

        #[test]
        fn item_lookup_uses_preorder_first_match() {
            use std::ptr;
            let root = TreeNodeId::new(1);
            let child = TreeNodeId::new(2);
            let sibling = TreeNodeId::new(3);
            let mut items = BTreeMap::from([(root, item(1)), (sibling, item(9))]);
            add_child(&mut items, root, child, 9);
            items
                .get_mut(&child)
                .unwrap()
                .expanded = true;
            items
                .get_mut(&child)
                .unwrap()
                .tagged = true;
            let roots = [root, sibling];

            let items = TreeItems {
                saved_nodes: items,
                saved_roots: roots.to_vec(),
                ..TreeItems::default()
            };
            let found = items
                .find_saved_item(&items.saved_roots, ObjectTag::Value(9))
                .unwrap();
            assert!(ptr::eq(found, &items.saved_nodes[&child]));
            assert_eq!((found.expanded, found.tagged), (true, true));
            assert!(
                items
                    .find_saved_item(&items.saved_roots, ObjectTag::Value(99))
                    .is_none()
            );
            assert!(
                items
                    .find_saved_item(&[], ObjectTag::Value(9))
                    .is_none()
            );
        }

        #[test]
        fn item_collection_uses_tree_preorder() {
            let root = TreeNodeId::new(1);
            let child = TreeNodeId::new(2);
            let grandchild = TreeNodeId::new(3);
            let sibling = TreeNodeId::new(4);
            let mut items = BTreeMap::from([(root, item(1)), (sibling, item(4))]);
            add_child(&mut items, root, child, 2);
            add_child(&mut items, child, grandchild, 3);
            let roots = [root, sibling];
            let expected = vec![root, child, grandchild, sibling];
            let mut collected = Vec::new();
            let items = TreeItems {
                nodes: items,
                roots: roots.to_vec(),
                ..TreeItems::default()
            };

            items.collect_nodes(&items.roots, &mut collected);
            assert_eq!(collected, expected);
            collected.clear();
            items.collect_nodes(&[], &mut collected);
            assert!(collected.is_empty());
        }

        #[test]
        fn node_ids_survive_sibling_growth() {
            let first = TreeNodeId::new(1);
            let mut items = BTreeMap::from([(first, item(1))]);
            for tag in 2..100_u64 {
                items.insert(TreeNodeId::new(tag), item(tag));
            }
            assert_eq!(items[&first].object_id, ObjectTag::Value(1));
        }

        #[test]
        fn item_removal_drops_the_subtree_only() {
            let first = TreeNodeId::new(1);
            let target = TreeNodeId::new(2);
            let last = TreeNodeId::new(3);
            let child = TreeNodeId::new(20);
            let mut items = BTreeMap::from([(first, item(1)), (target, item(2)), (last, item(3))]);
            add_child(&mut items, target, child, 20);
            let mut items = TreeItems {
                nodes: items,
                ..TreeItems::default()
            };

            items.remove_subtree(target);

            assert_eq!(
                items
                    .nodes
                    .len(),
                2
            );
            assert_eq!(
                items
                    .item(first)
                    .object_id,
                ObjectTag::Value(1)
            );
            assert_eq!(
                items
                    .item(last)
                    .object_id,
                ObjectTag::Value(3)
            );
            assert!(
                !items
                    .nodes
                    .contains_key(&child)
            );
        }
    }

    mod tree_cursor {
        mod navigation {
            use super::super::super::*;

            #[test]
            fn rebuild_keeps_visible_selection_and_clamps_a_shrunken_list() {
                let mut cursor = TreeCursor {
                    current: 10,
                    offset: 8,
                };
                assert!(cursor.select_tag(Some(10), 24, 6));
                assert_eq!(cursor.offset, 8);
                assert!(cursor.select_tag(Some(10), 12, 6));
                assert_eq!(cursor.offset, 6);
                assert!(cursor.select_tag(Some(3), 12, 6));
                assert_eq!(cursor.offset, 3);
                assert!(!cursor.select_tag(None, 2, 6));
                assert_eq!((cursor.current, cursor.offset), (1, 0));
            }

            /// Given zero list height, when moving down, then only a nonzero offset can scroll.
            #[test]
            fn zero_height_down_does_not_scroll_from_the_top() {
                let mut cursor = TreeCursor::default();
                assert!(cursor.down(3, 0, false));
                assert_eq!((cursor.current, cursor.offset), (1, 0));
                cursor.offset = 1;
                assert!(cursor.down(3, 0, false));
                assert_eq!((cursor.current, cursor.offset), (2, 2));
                cursor.current = 4;
                cursor.offset = 0;
                assert!(cursor.down(7, 4, false));
                assert_eq!((cursor.current, cursor.offset), (5, 1));
            }
        }
    }

    /// Given a selected last row, when that row disappears, then selection falls back to its predecessor.
    #[test]
    fn missing_tag_keeps_selection_within_the_remaining_rows() {
        use soma_kernel::sort;
        let model = TreeModel::new(
            ModeTreeState::new(
                ModePane::default(),
                SortCriteria::new(sort::SortOrder::SORT_END, 0, &[]),
                2,
                ModeTreePreviewMode::Off,
                TreeSearch::new(None),
            ),
            None,
        );
        for tag in 0..3 {
            let node = model.add(None, TreeItem::None, ObjectTag::Value(tag), b"node", None, false);
            model
                .borrow_mut()
                .items
                .push_line(node, 0, false, 1);
        }
        assert!(model.set_current(ObjectTag::Value(2)));
        model
            .borrow_mut()
            .items
            .lines
            .pop();
        let found = model.set_current(ObjectTag::Value(2));
        let state = model.borrow();
        assert!(!found, "removed tag must not be found");
        assert_eq!(
            (
                state
                    .cursor
                    .current,
                state
                    .cursor
                    .offset
            ),
            (1, 0),
            "selection must remain visible"
        );
    }

    /// Search wraps preorder IDs, includes hidden children and excludes the selected row.
    #[test]
    fn search_walk_preserves_order_and_stops_after_a_match() {
        let model = test_fixtures::tree()
            .model()
            .clone();
        let parent = model.add(None, TreeItem::None, ObjectTag::Value(1), b"parent", None, false);
        let child = model.add(Some(parent), TreeItem::None, ObjectTag::Value(2), b"child", None, false);
        let sibling = model.add(None, TreeItem::None, ObjectTag::Value(3), b"sibling", None, false);
        {
            let mut state = model.borrow_mut();
            state
                .items
                .push_line(parent, 0, false, 0);
            state
                .items
                .push_line(sibling, 0, true, 0);
        }
        for (row, direction, expected) in [
            (0, ModeTreeSearchDirection::Forward, [child, sibling]),
            (0, ModeTreeSearchDirection::Backward, [sibling, child]),
            (1, ModeTreeSearchDirection::Forward, [parent, child]),
            (1, ModeTreeSearchDirection::Backward, [child, parent]),
        ] {
            model
                .borrow_mut()
                .cursor
                .select_row(row);
            let mut search = TreeSearch::new(None);
            search.set_direction(direction);
            let mut walk = search.walk(&model.borrow());
            for candidate in expected {
                assert_eq!(walk.next_candidate(), Some(candidate));
                walk.record_result(candidate, TreeSearchResult::NoMatch);
            }
            assert_eq!(walk.next_candidate(), None);
            assert_eq!(walk.found(), None);

            let mut walk = search.walk(&model.borrow());
            let candidate = walk
                .next_candidate()
                .unwrap();
            walk.record_result(candidate, TreeSearchResult::Match);
            assert_eq!(walk.next_candidate(), None);
            assert_eq!(walk.found(), Some(expected[0]));
        }
    }
}

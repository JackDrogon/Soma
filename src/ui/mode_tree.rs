use crate::app::core::CoreHandle;
use crate::app::log::LogBytes;
pub use crate::app::server_client::Client;
use crate::app::server_fn::{server_redraw_window, server_unzoom_window};
use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, cmd_mouse_at, cmd_template_replace};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags, cmdq_get_callback};
use crate::config::options::{OptionOwner, number as option_number};
pub use crate::format::FormatTree;
use crate::format::draw::{format_draw, format_width};
use crate::mux::model::PaneKey;
pub use crate::mux::window::Pane;
use crate::mux::window::{ModeCtx, ModeId, ModeKeyArgs, resolve_mode_pane, window_zoom};
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::terminal::colour::{AnsiColour, Colour, ThemeColour};
use crate::terminal::grid::{Cell, grid_default_cell};
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{CursorStyle, Screen};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_clearendofline, screen_write_clearscreen,
    screen_write_cursormove, screen_write_puts,
};
use crate::terminal::style::style_apply;
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::menu::{BoxLines, Menu, MenuItem};
use crate::ui::menu::{menu_add_items, menu_create, menu_display, menu_free};
pub use crate::ui::prompt::Prompt;
use crate::ui::prompt::PromptCallbacks;
pub use crate::ui::prompt::{PromptCreateOptions, PromptDrawContext, PromptKeyResult, PromptKind, PromptResult};
use crate::ui::prompt::{
    prompt_closed, prompt_create, prompt_draw, prompt_key, prompt_mouse, prompt_set_options,
};
pub use crate::ui::sort::SortCriteria;
use crate::ui::sort::{sort_next_order, sort_order_from_string, sort_order_to_string};
use crate::ui::status::status_message_set;
use bstr::{BStr, BString, ByteSlice};
use std::cell::{Cell as StdCell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::{mem, ptr};

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strlen, strstr, toupper};
use crate::ui::window_buffer::BufferModeItem;
use crate::ui::window_client::ClientModeItem;
use crate::ui::window_customize::CustomizeItem;
use crate::ui::window_tree::WindowTreeItem;
use std::ffi::CStr;

/// Owns the mode-specific value represented by a tree node.
#[derive(Clone)]
pub enum TreeItem {
    None,
    Buffer(Rc<BufferModeItem>),
    Client(Rc<ClientModeItem>),
    Customize(Rc<CustomizeItem>),
    Tree(WindowTreeItem),
}

impl TreeItem {
    pub fn buffer(&self) -> Rc<BufferModeItem> {
        match self {
            Self::Buffer(item) => Rc::clone(item),
            _ => unreachable!("buffer tree item belongs to another mode"),
        }
    }

    pub fn client(&self) -> Rc<ClientModeItem> {
        match self {
            Self::Client(item) => Rc::clone(item),
            _ => unreachable!("client tree item belongs to another mode"),
        }
    }

    pub fn customize(&self) -> Option<Rc<CustomizeItem>> {
        match self {
            Self::Customize(item) => Some(Rc::clone(item)),
            Self::None => None,
            _ => unreachable!("customize tree item belongs to another mode"),
        }
    }

    pub fn tree(&self) -> WindowTreeItem {
        match self {
            Self::Tree(item) => *item,
            _ => unreachable!("tree item belongs to another mode"),
        }
    }
}

/// Tree callbacks reacquire mode state through `ModeCtx`, so no receiver borrow
/// remains live across format expansion, drawing, prompts, or command dispatch.
pub trait TreeMode: Sized + 'static {
    unsafe fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut u64,
        filter: Option<&BStr>,
    );

    unsafe fn draw(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _item: TreeItem,
        _writer: &mut ScreenWriter<'_>,
        _width: u32,
        _height: u32,
    ) {
    }
    fn has_preview() -> bool {
        false
    }
    unsafe fn search(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _item: TreeItem,
        _text: &BStr,
        _icase: i32,
    ) -> Option<i32> {
        None
    }
    fn height(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _screen_height: u32) -> Option<u32> {
        None
    }
    unsafe fn key(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _item: TreeItem, _line: u32) -> Option<Key> {
        None
    }
    fn has_swap() -> bool {
        false
    }
    unsafe fn swap(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _current: TreeItem,
        _other: TreeItem,
        _sort: &mut SortCriteria,
    ) -> Option<i32> {
        None
    }
    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _sort: &mut SortCriteria) {}
    fn help(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _width: &mut u32,
        _item: &mut *const i8,
    ) -> Option<*mut *const i8> {
        None
    }
}

pub type ModeTreePromptCallback =
    Box<dyn FnMut(&mut ModeCtx<'_>, &ModeTree, *mut Client, *const i8, PromptKeyResult) -> PromptResult>;

#[derive(Clone, Copy)]
struct TreeModeCallbacks {
    build: unsafe fn(&mut ModeCtx<'_>, &ModeTree, &mut SortCriteria, &mut u64, Option<&BStr>),
    draw: unsafe fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, &mut ScreenWriter<'_>, u32, u32),
    has_preview: bool,
    search: unsafe fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, &BStr, i32) -> Option<i32>,
    height: fn(&mut ModeCtx<'_>, &ModeTree, u32) -> Option<u32>,
    key: unsafe fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, u32) -> Option<Key>,
    has_swap: bool,
    swap: unsafe fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, TreeItem, &mut SortCriteria) -> Option<i32>,
    sort: fn(&mut ModeCtx<'_>, &ModeTree, &mut SortCriteria),
    help: fn(&mut ModeCtx<'_>, &ModeTree, &mut u32, &mut *const i8) -> Option<*mut *const i8>,
}

impl TreeModeCallbacks {
    fn new<T: TreeMode>() -> Self {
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

#[derive(Clone, Copy, Default)]
pub(crate) struct ModePane {
    model: Option<CoreHandle>,
    key: Option<PaneKey>,
}

impl ModePane {
    pub(crate) fn new(pane: &Pane) -> Self {
        Self {
            model: Some(pane.model()),
            key: Some(pane.model_key()),
        }
    }

    pub(crate) fn set(&mut self, pane: &Pane) {
        *self = Self::new(pane);
    }

    pub(crate) fn resolve(self) -> *mut Pane {
        let Some(model) = self.model else {
            return ptr::null_mut();
        };
        resolve_mode_pane(model, self.key)
    }
}

pub struct ModeTreeState {
    pub zoomed: i32,
    pub(crate) pane: ModePane,
    mode: Option<ModeId>,
    callbacks: TreeModeCallbacks,
    pub menu: *const MenuItem,
    pub sort_crit: SortCriteria,
    pub view_name: Option<BString>,
    pub children: Vec<TreeNodeId>,
    items: BTreeMap<TreeNodeId, ModeTreeItem>,
    pub saved: Vec<TreeNodeId>,
    saved_items: BTreeMap<TreeNodeId, ModeTreeItem>,
    next_node_id: u64,
    pub lines: Vec<ModeTreeLine>,
    pub depth: u32,
    pub maxdepth: u32,
    pub width: u32,
    pub height: u32,
    pub offset: u32,
    pub current: u32,
    pub screen: Screen,
    pub prompt: *mut Prompt,
    prompt_client: Option<Rc<StdCell<*mut Client>>>,
    pub prompt_cx: u32,
    pub prompt_top: i32,
    pub preview: i32,
    pub search: Option<BString>,
    pub filter: Option<BString>,
    pub no_matches: i32,
    pub search_dir: ModeTreeSearchDirection,
    pub search_icase: i32,
    pub help: i32,
}

impl ModeTreeState {
    fn item(&self, id: TreeNodeId) -> &ModeTreeItem {
        self.items
            .get(&id)
            .expect("mode tree node is absent")
    }

    fn item_mut(&mut self, id: TreeNodeId) -> &mut ModeTreeItem {
        self.items
            .get_mut(&id)
            .expect("mode tree node is absent")
    }

    fn screen_pointer(data: *mut Self) -> ptr::NonNull<Screen> {
        let screen_offset = std::mem::offset_of!(Self, screen);
        let screen = data
            .cast::<u8>()
            .map_addr(|address| address + screen_offset)
            .cast();
        ptr::NonNull::new(screen).expect("initialized mode-tree screen is absent")
    }

    fn pane(&self) -> *mut Pane {
        self.pane
            .resolve()
    }

    fn line(&self, index: u32) -> &ModeTreeLine {
        &self.lines[index as usize]
    }
}

/// Shared tree storage; clones keep delayed completions alive without keeping the mode alive.
#[derive(Clone)]
pub struct ModeTree(Rc<RefCell<ModeTreeState>>);

#[derive(Clone)]
struct WeakModeTree(Weak<RefCell<ModeTreeState>>);

impl WeakModeTree {
    fn upgrade(&self) -> Option<ModeTree> {
        self.0
            .upgrade()
            .map(ModeTree)
    }
}

impl ModeTree {
    pub(crate) fn screen_pointer(&self) -> ptr::NonNull<Screen> {
        ModeTreeState::screen_pointer(
            self.0
                .as_ptr(),
        )
    }

    fn downgrade(&self) -> WeakModeTree {
        WeakModeTree(Rc::downgrade(&self.0))
    }

    unsafe fn with_mode<R>(&self, callback: impl FnOnce(&mut ModeCtx<'_>, TreeModeCallbacks) -> R) -> Option<R> {
        let state = &*self
            .0
            .as_ptr();
        let core = state
            .pane
            .model
            .expect("mode tree has no core owner");
        let mode = state.mode?;
        let callbacks = state.callbacks;
        core.state()
            .with_mode(mode, |context| callback(context, callbacks))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct ModeTreeSearchDirection(pub u32);
impl ModeTreeSearchDirection {
    pub const MODE_TREE_SEARCH_FORWARD: Self = Self(0);
    pub const MODE_TREE_SEARCH_BACKWARD: Self = Self(1);
}
/// Stable identity for a node across arena growth and callback re-entry.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct TreeNodeId(u64);

#[derive(Copy, Clone)]
pub struct ModeTreeLine {
    pub item: TreeNodeId,
    pub depth: u32,
    pub last: i32,
    pub flat: i32,
}
pub struct ModeTreeItem {
    pub parent: Option<TreeNodeId>,
    pub itemdata: TreeItem,
    pub line: u32,
    pub key: Key,
    pub keystr: BString,
    pub keylen: usize,
    pub tag: u64,
    pub name: BString,
    pub text: Option<BString>,
    pub expanded: i32,
    pub tagged: i32,
    pub draw_as_parent: i32,
    pub no_tag: i32,
    pub align: i32,
    pub children: Vec<TreeNodeId>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct ModeTreePreviewMode(pub u32);
impl ModeTreePreviewMode {
    pub const MODE_TREE_PREVIEW_OFF: Self = Self(0);
    pub const MODE_TREE_PREVIEW_NORMAL: Self = Self(1);
    pub const MODE_TREE_PREVIEW_BIG: Self = Self(2);
}
pub use crate::platform::libc_bindings::UINT64_MAX;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const MOUSE_MASK_BUTTONS: i32 = 195 as i32;
pub const MOUSE_MASK_DRAG: i32 = 32 as i32;
pub const MOUSE_BUTTON_1: i32 = 0 as i32;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_ACCEPT: i32 = 0x20 as i32;
pub const PROMPT_ISMODE: i32 = 0x800 as i32;
pub const MODE_TREE_PREFIX_FORMAT: &CStr =
    c"#[fg=themelightgrey]#[bg=default]#[noacs]#{p/#{mode_tree_key_width}:#{?#{!=:#{mode_tree_key},},(#{mode_tree_key}),}}#{R:#{?mode_tree_parent_last,    ,#[acs]x#[fg=themelightgrey]#[bg=default]#[noacs]   },#{mode_tree_repeat}}#{?mode_tree_branch,#[acs]#{?mode_tree_last,mq,tq}+#[fg=themelightgrey]#[bg=default]#[noacs] ,}#{?mode_tree_has_children,#{?mode_tree_expanded,#[fg=themered]-#[fg=themelightgrey]#[bg=default]#[noacs] ,#[fg=themegreen]+#[fg=themelightgrey]#[bg=default]#[noacs] },#{?mode_tree_flat,,  }}";
static mode_tree_menu_items: [(&CStr, Key); 4] = [
    (c"Scroll Left", Key::from_char('<')),
    (c"Scroll Right", Key::from_char('>')),
    (c"", Key::NONE),
    (c"Cancel", Key::from_char('q')),
];
static mode_tree_help_start: [&CStr; 20] = [
    c"#[fg=themelightgrey]      Up, k #[#{E:tree-mode-border-style},acs]x#[default] Move cursor up",
    c"#[fg=themelightgrey]    Down, j #[#{E:tree-mode-border-style},acs]x#[default] Move cursor down",
    c"#[fg=themelightgrey]          g #[#{E:tree-mode-border-style},acs]x#[default] Go to top",
    c"#[fg=themelightgrey]          G #[#{E:tree-mode-border-style},acs]x#[default] Go to bottom",
    c"#[fg=themelightgrey] PPage, C-b #[#{E:tree-mode-border-style},acs]x#[default] Page up",
    c"#[fg=themelightgrey] NPage, C-f #[#{E:tree-mode-border-style},acs]x#[default] Page down",
    c"#[fg=themelightgrey]    Left, h #[#{E:tree-mode-border-style},acs]x#[default] Collapse %1",
    c"#[fg=themelightgrey]   Right, l #[#{E:tree-mode-border-style},acs]x#[default] Expand %1",
    c"#[fg=themelightgrey]        M-- #[#{E:tree-mode-border-style},acs]x#[default] Collapse all %1s",
    c"#[fg=themelightgrey]        M-+ #[#{E:tree-mode-border-style},acs]x#[default] Expand all %1s",
    c"#[fg=themelightgrey]          t #[#{E:tree-mode-border-style},acs]x#[default] Toggle %1 tag",
    c"#[fg=themelightgrey]          T #[#{E:tree-mode-border-style},acs]x#[default] Untag all %1s",
    c"#[fg=themelightgrey]        C-t #[#{E:tree-mode-border-style},acs]x#[default] Tag all %1s",
    c"#[fg=themelightgrey]        C-s #[#{E:tree-mode-border-style},acs]x#[default] Search forward",
    c"#[fg=themelightgrey]          n #[#{E:tree-mode-border-style},acs]x#[default] Repeat search forward",
    c"#[fg=themelightgrey]          N #[#{E:tree-mode-border-style},acs]x#[default] Repeat search backward",
    c"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Filter %1s",
    c"#[fg=themelightgrey]          O #[#{E:tree-mode-border-style},acs]x#[default] Change sort order",
    c"#[fg=themelightgrey]          r #[#{E:tree-mode-border-style},acs]x#[default] Reverse sort order",
    c"#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle preview",
];
static mode_tree_help_end: &CStr =
    c"#[fg=themelightgrey]  q, Escape #[#{E:tree-mode-border-style},acs]x#[default] Exit mode";
pub const MODE_TREE_HELP_DEFAULT_WIDTH: i32 = 39 as i32;
fn mode_tree_is_lowercase(value: &[u8]) -> i32 {
    (!value
        .iter()
        .any(u8::is_ascii_uppercase)) as i32
}
fn mode_tree_find_item<'a>(
    items: &'a BTreeMap<TreeNodeId, ModeTreeItem>,
    roots: &[TreeNodeId],
    tag: u64,
) -> Option<&'a ModeTreeItem> {
    for id in roots {
        let item = &items[id];
        if item.tag == tag {
            return Some(item);
        }
        if let Some(found) = mode_tree_find_item(items, &item.children, tag) {
            return Some(found);
        }
    }
    None
}

fn mode_tree_restore_state(
    saved: Option<&ModeTreeItem>,
    preserve_tagged: bool,
    initial_expanded: i32,
) -> (i32, i32) {
    match saved {
        Some(saved) if preserve_tagged => (saved.expanded, saved.tagged),
        Some(saved) => (saved.expanded, 0),
        None if initial_expanded == -1 => (1, 0),
        None => (initial_expanded, 0),
    }
}

fn mode_tree_remove_item(items: &mut BTreeMap<TreeNodeId, ModeTreeItem>, target: TreeNodeId) {
    let item = items
        .remove(&target)
        .expect("mode tree item must belong to the tree");
    for child in item.children {
        mode_tree_remove_item(items, child);
    }
}

fn mode_tree_collect_items(
    items: &BTreeMap<TreeNodeId, ModeTreeItem>,
    roots: &[TreeNodeId],
    collected: &mut Vec<TreeNodeId>,
) {
    for id in roots {
        collected.push(*id);
        mode_tree_collect_items(items, &items[id].children, collected);
    }
}
fn offset_if_past_window(current: u32, height: u32) -> Option<u32> {
    // A height callback can leave the list at zero rows; C then never scrolls.
    if current > height.wrapping_sub(1) {
        Some(current - height + 1)
    } else {
        None
    }
}

fn down_past_window(current: u32, offset: u32, height: u32) -> bool {
    // A zero-row list can scroll once its offset is nonzero.
    current > (offset + height).wrapping_sub(1)
}

/// Pane `xoff`/`yoff` are signed. C adds them through `u32`, which wraps a
/// negative offset. A step that does not fit is clamped to 0.
fn add_pane_offset(origin: u32, offset: i32) -> u32 {
    if offset >= 0 {
        origin + (offset as u32)
    } else {
        origin
            .checked_sub(offset.unsigned_abs())
            .unwrap_or(0)
    }
}

fn mode_tree_clear_tagged(state: &mut ModeTreeState, items: &[TreeNodeId]) {
    for id in items {
        let children = state
            .item(*id)
            .children
            .clone();
        state
            .item_mut(*id)
            .tagged = 0;
        mode_tree_clear_tagged(state, &children);
    }
}

impl ModeTree {
    unsafe fn build_lines(&self, items: &[TreeNodeId], depth: u32) {
        let mtd = self
            .0
            .as_ptr();
        (*mtd).depth = depth;
        (*mtd).maxdepth = (*mtd)
            .maxdepth
            .max(depth);
        let flat = items
            .iter()
            .all(|id| {
                (*mtd)
                    .item(*id)
                    .children
                    .is_empty()
            }) as i32;
        for (index, id) in items
            .iter()
            .copied()
            .enumerate()
        {
            let line = (*mtd)
                .lines
                .len() as u32;
            (*mtd)
                .lines
                .push(ModeTreeLine {
                    item: id,
                    depth,
                    last: (index + 1 == items.len()) as i32,
                    flat,
                });
            let (expanded, children, item) = {
                let node = (*mtd).item_mut(id);
                node.line = line;
                (
                    node.expanded != 0,
                    node.children
                        .clone(),
                    node.itemdata
                        .clone(),
                )
            };
            if expanded {
                self.build_lines(&children, depth + 1);
            }
            let callback_key = self
                .with_mode(|context, callbacks| (callbacks.key)(context, self, item, line))
                .flatten();
            let Some(node) = (*mtd)
                .items
                .get_mut(&id)
            else {
                continue;
            };
            node.key = match callback_key {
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
                    .name(false);
                node.keylen = node
                    .keystr
                    .len();
            }
        }
    }

    pub unsafe fn up(&self, wrap: bool) {
        let mtd = self
            .0
            .as_ptr();
        let line_count = (*mtd)
            .lines
            .len() as u32;
        if line_count == 0 {
            return;
        }
        if (*mtd).current == 0 {
            if wrap {
                (*mtd).current = line_count - 1;
                if line_count >= (*mtd).height {
                    (*mtd).offset = line_count - (*mtd).height;
                }
            }
        } else {
            (*mtd).current -= 1;
            if (*mtd).current < (*mtd).offset {
                (*mtd).offset -= 1;
            }
        }
    }

    pub unsafe fn down(&self, wrap: bool) -> bool {
        let mtd = self
            .0
            .as_ptr();
        let line_count = (*mtd)
            .lines
            .len() as u32;
        if line_count == 0 {
            return false;
        }
        if (*mtd).current == line_count - 1 {
            if !wrap {
                return false;
            }
            (*mtd).current = 0;
            (*mtd).offset = 0;
        } else {
            (*mtd).current += 1;
            if down_past_window((*mtd).current, (*mtd).offset, (*mtd).height) {
                (*mtd).offset += 1;
            }
        }
        true
    }

    unsafe fn swap(&self, direction: i32) {
        let mtd = self
            .0
            .as_ptr();
        if !(*mtd)
            .callbacks
            .has_swap
        {
            return;
        }
        let current_depth = (*mtd)
            .line((*mtd).current)
            .depth;
        let mut swap_with = (*mtd).current;
        let swap_depth = loop {
            if direction < 0 && swap_with < (-direction) as u32 {
                return;
            }
            if direction > 0
                && swap_with + direction as u32
                    >= (*mtd)
                        .lines
                        .len() as u32
            {
                return;
            }
            swap_with = if direction >= 0 {
                swap_with + direction as u32
            } else {
                swap_with - (-direction) as u32
            };
            let depth = (*mtd)
                .line(swap_with)
                .depth;
            if depth <= current_depth {
                break depth;
            }
        };
        if swap_depth != current_depth {
            return;
        }
        let current_id = (*mtd)
            .line((*mtd).current)
            .item;
        let other_id = (*mtd)
            .line(swap_with)
            .item;
        let current = (*mtd)
            .item(current_id)
            .itemdata
            .clone();
        let other = (*mtd)
            .item(other_id)
            .itemdata
            .clone();
        let mut sort = (*mtd).sort_crit;
        let swapped = self
            .with_mode(|context, callbacks| (callbacks.swap)(context, self, current, other, &mut sort))
            .flatten()
            .is_some_and(|result| result != 0);
        (*mtd).sort_crit = sort;
        if swapped {
            (*mtd).current = swap_with;
            self.rebuild();
        }
    }

    pub unsafe fn current_item(&self) -> TreeItem {
        let mtd = self
            .0
            .as_ptr();
        if (*mtd)
            .lines
            .is_empty()
        {
            return TreeItem::None;
        }
        let id = (*mtd)
            .line((*mtd).current)
            .item;
        (*mtd)
            .item(id)
            .itemdata
            .clone()
    }

    pub unsafe fn current_name(&self) -> BString {
        let mtd = self
            .0
            .as_ptr();
        let id = (*mtd)
            .line((*mtd).current)
            .item;
        (*mtd)
            .item(id)
            .name
            .clone()
    }

    pub unsafe fn select_top(&self) {
        let mtd = self
            .0
            .as_ptr();
        (*mtd).current = 0;
        (*mtd).offset = 0;
    }

    pub unsafe fn expand_current(&self) {
        let mtd = self
            .0
            .as_ptr();
        let id = (*mtd)
            .line((*mtd).current)
            .item;
        if (*mtd)
            .item(id)
            .expanded
            == 0
        {
            (*mtd)
                .item_mut(id)
                .expanded = 1;
            self.rebuild();
        }
    }

    pub unsafe fn collapse_current(&self) {
        let mtd = self
            .0
            .as_ptr();
        let id = (*mtd)
            .line((*mtd).current)
            .item;
        if (*mtd)
            .item(id)
            .expanded
            != 0
        {
            (*mtd)
                .item_mut(id)
                .expanded = 0;
            self.rebuild();
        }
    }

    unsafe fn line_for_tag(&self, tag: u64) -> Option<u32> {
        let mtd = self
            .0
            .as_ptr();
        (*mtd)
            .lines
            .iter()
            .position(|line| {
                (*mtd)
                    .item(line.item)
                    .tag
                    == tag
            })
            .map(|index| index as u32)
    }

    pub unsafe fn expand(&self, tag: u64) {
        let Some(line) = self.line_for_tag(tag) else {
            return;
        };
        let mtd = self
            .0
            .as_ptr();
        let id = (*mtd)
            .line(line)
            .item;
        if (*mtd)
            .item(id)
            .expanded
            == 0
        {
            (*mtd)
                .item_mut(id)
                .expanded = 1;
            self.rebuild();
        }
    }

    pub unsafe fn set_current(&self, tag: u64) -> bool {
        let mtd = self
            .0
            .as_ptr();
        if let Some(found) = self.line_for_tag(tag) {
            (*mtd).current = found;
            (*mtd).offset = offset_if_past_window(found, (*mtd).height).unwrap_or(0);
            return true;
        }
        let line_count = (*mtd)
            .lines
            .len() as u32;
        if (*mtd).current >= line_count {
            if line_count == 0 {
                return false;
            }
            (*mtd).current = line_count - 1;
            (*mtd).offset = offset_if_past_window((*mtd).current, (*mtd).height).unwrap_or(0);
        }
        false
    }

    pub unsafe fn tagged_count(&self) -> u32 {
        let mtd = self
            .0
            .as_ptr();
        (*mtd)
            .lines
            .iter()
            .filter(|line| {
                (*mtd)
                    .item(line.item)
                    .tagged
                    != 0
            })
            .count() as u32
    }

    pub unsafe fn each_tagged<F: FnMut(TreeItem, *mut Client, Key)>(
        &self,
        mut callback: F,
        client: *mut Client,
        key: Key,
        include_current: bool,
    ) {
        let mtd = self
            .0
            .as_ptr();
        let tagged: Vec<TreeItem> = (*mtd)
            .lines
            .iter()
            .filter_map(|line| {
                let item = (*mtd).item(line.item);
                (item.tagged != 0).then(|| {
                    item.itemdata
                        .clone()
                })
            })
            .collect();
        if !tagged.is_empty() {
            for item in tagged {
                callback(item, client, key);
            }
        } else if include_current {
            callback(self.current_item(), client, key);
        }
    }

    pub unsafe fn new<T: TreeMode>(
        mode: ModeId,
        pane: *mut Pane,
        arguments: Option<&Args>,
        menu: *const MenuItem,
    ) -> Self {
        let callbacks = TreeModeCallbacks::new::<T>();
        let preview = if !callbacks.has_preview {
            ModeTreePreviewMode::MODE_TREE_PREVIEW_OFF.0 as i32
        } else if arguments.is_some_and(|arguments| arguments.flag_count(b'N') > 1) {
            ModeTreePreviewMode::MODE_TREE_PREVIEW_BIG.0 as i32
        } else if arguments.is_some_and(|arguments| arguments.flag_count(b'N') != 0) {
            ModeTreePreviewMode::MODE_TREE_PREVIEW_OFF.0 as i32
        } else {
            ModeTreePreviewMode::MODE_TREE_PREVIEW_NORMAL.0 as i32
        };
        let order = if let Some(order) = arguments.and_then(|arguments| arguments.get(b'O')) {
            let order = build_c_string_or_fatal(|value| value.bytes(order));
            sort_order_from_string(order.as_ptr())
        } else {
            sort_order_from_string(ptr::null())
        };
        let state = ModeTreeState {
            zoomed: 0,
            pane: ModePane::new(&*pane),
            mode: Some(mode),
            callbacks,
            menu,
            sort_crit: SortCriteria {
                order,
                reversed: arguments.is_some_and(|arguments| arguments.flag_count(b'r') != 0) as i32,
                order_seq: ptr::null_mut(),
            },
            view_name: None,
            children: Vec::new(),
            items: BTreeMap::new(),
            saved: Vec::new(),
            saved_items: BTreeMap::new(),
            next_node_id: 0,
            lines: Vec::new(),
            depth: 0,
            maxdepth: 0,
            width: 0,
            height: 0,
            offset: 0,
            current: 0,
            screen: Screen::default(),
            prompt: ptr::null_mut(),
            prompt_client: None,
            prompt_cx: 0,
            prompt_top: 0,
            preview,
            search: None,
            filter: arguments
                .and_then(|arguments| arguments.get(b'f'))
                .map(BString::from),
            no_matches: 0,
            search_dir: ModeTreeSearchDirection::MODE_TREE_SEARCH_FORWARD,
            search_icase: 0,
            help: 0,
        };
        let tree = Self(Rc::new(RefCell::new(state)));
        let screen = &mut (*tree
            .0
            .as_ptr())
        .screen;
        let pane = &*pane;
        let grid = pane
            .base
            .grid();
        screen.init(grid.width, grid.height, 0);
        screen
            .mode
            .remove(ScreenMode::CURSOR);
        tree
    }
}
impl ModeTree {
    pub unsafe fn zoom(&self, arguments: Option<&Args>) {
        let mtd = self
            .0
            .as_ptr();
        let pane_pointer = (*mtd).pane();
        if arguments.is_some_and(|arguments| arguments.flag_count(b'Z') != 0) {
            let pane = &*pane_pointer;
            let window_pointer = pane.window();
            let window = &*window_pointer;
            (*mtd).zoomed = window.flags & WINDOW_ZOOMED;
            if (*mtd).zoomed == 0 && window_zoom(pane_pointer) == 0 as i32 {
                server_redraw_window(window_pointer);
            }
        } else {
            (*mtd).zoomed = -1 as i32;
        };
    }
    unsafe fn set_height(&self) {
        let mtd = self
            .0
            .as_ptr();
        let screen_pointer = &raw mut (*mtd).screen;
        let screen = &*screen_pointer;
        let grid = screen.grid();
        let screen_y = grid.height;
        let height = self
            .with_mode(|context, callbacks| (callbacks.height)(context, self, screen_y))
            .flatten();
        if let Some(height) = height {
            if height < screen_y {
                (*mtd).height = screen_y - height;
            }
        } else if (*mtd).preview == ModeTreePreviewMode::MODE_TREE_PREVIEW_NORMAL.0 as i32 {
            (*mtd).height = (screen_y / 3) * 2;
            if (*mtd).height
                > (*mtd)
                    .lines
                    .len() as u32
            {
                (*mtd).height = screen_y / 2;
            }
            if (*mtd).height < 10 as u32 {
                (*mtd).height = screen_y;
            }
        } else if (*mtd).preview == ModeTreePreviewMode::MODE_TREE_PREVIEW_BIG.0 as i32 {
            (*mtd).height = screen_y / 4;
            if (*mtd).height
                > (*mtd)
                    .lines
                    .len() as u32
            {
                (*mtd).height = (*mtd)
                    .lines
                    .len() as u32;
            }
            if (*mtd).height < 2 as u32 {
                (*mtd).height = 2 as u32;
            }
        } else {
            (*mtd).height = screen_y;
        }
        // BIG preview can be two rows tall in a one-row pane.
        if screen_y.wrapping_sub((*mtd).height) < 2 {
            (*mtd).height = screen_y;
        }
    }
    pub unsafe fn rebuild(&self) {
        let mtd = self
            .0
            .as_ptr();
        let screen_pointer = &raw mut (*mtd).screen;
        let mut tag = if (*mtd)
            .lines
            .is_empty()
        {
            UINT64_MAX as u64
        } else {
            let id = (&*mtd)
                .line((*mtd).current)
                .item;
            (*mtd)
                .item(id)
                .tag
        };
        (*mtd).saved = mem::take(&mut (*mtd).children);
        (*mtd).saved_items = mem::take(&mut (*mtd).items);
        let mut sort = (*mtd).sort_crit;
        self.with_mode(|context, callbacks| (callbacks.sort)(context, self, &mut sort));
        (*mtd).sort_crit = sort;
        let filter = (*mtd)
            .filter
            .clone();
        self.with_mode(|context, callbacks| {
            (callbacks.build)(
                context,
                self,
                &mut sort,
                &mut tag,
                filter
                    .as_ref()
                    .map(|filter| {
                        filter
                            .as_slice()
                            .as_bstr()
                    }),
            )
        });
        (*mtd).sort_crit = sort;
        (*mtd).no_matches = (*mtd)
            .children
            .is_empty() as i32;
        if (*mtd).no_matches != 0 {
            (*mtd)
                .children
                .clear();
            (*mtd)
                .items
                .clear();
            self.with_mode(|context, callbacks| (callbacks.build)(context, self, &mut sort, &mut tag, None));
            (*mtd).sort_crit = sort;
        }
        (*mtd)
            .saved
            .clear();
        (*mtd)
            .saved_items
            .clear();
        (*mtd)
            .lines
            .clear();
        (*mtd).maxdepth = 0 as u32;
        let roots = (*mtd)
            .children
            .clone();
        self.build_lines(&roots, 0);
        if !(*mtd)
            .lines
            .is_empty()
            && tag == UINT64_MAX as u64
        {
            let id = (&*mtd)
                .line((*mtd).current)
                .item;
            tag = (*mtd)
                .item(id)
                .tag;
        }
        self.set_current(tag);
        let screen = &*screen_pointer;
        let grid = screen.grid();
        (*mtd).width = grid.width;
        if (*mtd).preview != ModeTreePreviewMode::MODE_TREE_PREVIEW_OFF.0 as i32 {
            self.set_height();
        } else {
            (*mtd).height = grid.height;
        }
        if let Some(offset) = offset_if_past_window((*mtd).current, (*mtd).height) {
            (*mtd).offset = offset;
        }
    }

    pub unsafe fn close(&self) {
        let mtd = self
            .0
            .as_ptr();
        (*mtd).mode = None;
        let pane_pointer = (*mtd).pane();
        if (*mtd).zoomed == 0 as i32 {
            let pane = &*pane_pointer;
            server_unzoom_window(pane.window());
        }
        self.clear_prompt();
        (*mtd)
            .children
            .clear();
        (*mtd)
            .items
            .clear();
        (*mtd)
            .lines
            .clear();
        (*mtd)
            .screen
            .free();
    }

    pub unsafe fn resize(&self, sx: u32, sy: u32) {
        let mtd = self
            .0
            .as_ptr();
        let screen = &mut (*mtd).screen;
        screen.resize(sx, sy, false);
        self.rebuild();
        self.draw();
        let pane = &mut *(*mtd).pane();
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }

    /// Rebuilds a delayed completion only while its exact mode instance still exists.
    pub unsafe fn refresh_if_live(&self) -> bool {
        if !self.is_live() {
            return false;
        }
        self.rebuild();
        self.draw();
        let pane = &mut *(*self
            .0
            .as_ptr())
        .pane();
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
        true
    }

    pub unsafe fn is_live(&self) -> bool {
        self.with_mode(|_, _| ())
            .is_some()
    }
    pub unsafe fn add(
        &self,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        tag: u64,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: i32,
    ) -> TreeNodeId {
        let mtd = self
            .0
            .as_ptr();
        let text_log = match text {
            Some(text) => c_string_bytes(text),
            None => b"",
        };
        crate::log_debug!("mode_tree_add: {tag}, {} {}", LogBytes(c_string_bytes(name)), LogBytes(text_log));
        let saved = mode_tree_find_item(&(*mtd).saved_items, &(*mtd).saved, tag);
        let preserve_tagged = parent.is_none_or(|parent| {
            (*mtd)
                .item(parent)
                .expanded
                != 0
        });
        let (item_expanded, item_tagged) = mode_tree_restore_state(saved, preserve_tagged, expanded);
        let id = TreeNodeId((*mtd).next_node_id);
        (*mtd).next_node_id += 1;
        let item = ModeTreeItem {
            parent,
            itemdata,
            line: 0,
            key: Key::default(),
            keystr: BString::default(),
            keylen: 0,
            tag,
            name: BString::from(name),
            text: text.map(BString::from),
            expanded: item_expanded,
            tagged: item_tagged,
            draw_as_parent: 0,
            no_tag: 0,
            align: 0,
            children: Vec::new(),
        };
        (*mtd)
            .items
            .insert(id, item);
        if let Some(parent) = parent {
            (*mtd)
                .item_mut(parent)
                .children
                .push(id);
        } else {
            (*mtd)
                .children
                .push(id);
        }
        id
    }

    pub unsafe fn set_view_name(&self, name: &[u8]) {
        let mtd = self
            .0
            .as_ptr();
        (*mtd).view_name = Some(BString::from(name));
    }

    pub unsafe fn draw_as_parent(&self, item: TreeNodeId) {
        (*self
            .0
            .as_ptr())
        .item_mut(item)
        .draw_as_parent = 1;
    }

    pub unsafe fn disable_tag(&self, item: TreeNodeId) {
        (*self
            .0
            .as_ptr())
        .item_mut(item)
        .no_tag = 1;
    }

    pub unsafe fn align(&self, item: TreeNodeId, align: i32) {
        (*self
            .0
            .as_ptr())
        .item_mut(item)
        .align = align;
    }

    pub unsafe fn remove(&self, item: TreeNodeId) {
        let mtd = self
            .0
            .as_ptr();
        let parent = (*mtd)
            .item(item)
            .parent;
        if let Some(parent) = parent {
            (*mtd)
                .item_mut(parent)
                .children
                .retain(|id| *id != item);
        } else {
            (*mtd)
                .children
                .retain(|id| *id != item);
        }
        mode_tree_remove_item(&mut (*mtd).items, item);
    }

    pub unsafe fn draw(&self) {
        let mtd = self
            .0
            .as_ptr();
        let pane_pointer = (*mtd).pane();
        let mut s: *mut Screen = &raw mut (*mtd).screen;
        let mut line: *const ModeTreeLine = ptr::null();
        let mut item_id = TreeNodeId(0);
        let pane = &*pane_pointer;
        let window_pointer = pane.window();
        let window = &*window_pointer;
        let mut ctx;
        let mut gc0: Cell = Cell::default();
        let mut gc: Cell = Cell::default();
        let mut box_gc: Cell = Cell::default();
        let mut w: u32 = 0;
        let mut h: u32 = 0;
        let mut i: u32 = 0;
        let mut sy: u32 = 0;
        let mut box_x: u32 = 0;
        let mut box_y: u32 = 0;
        let mut width: u32 = 0;
        let mut text_width: u32 = 0;
        let mut prefix_width: u32 = 0;
        let mut left: u32 = 0;
        let mut n: usize = 0;
        let mut keylen: i32 = 0;
        let vla = ((*mtd).maxdepth + 1) as usize;
        let mut alignlen: Vec<i32> = ::std::vec::from_elem(0, vla);
        let mut dfg: Colour = Colour::Basic(AnsiColour::Black);
        let mut dfg0: Colour = Colour::Basic(AnsiColour::Black);
        if (*mtd)
            .lines
            .is_empty()
        {
            return;
        }
        w = (*mtd).width;
        h = (*mtd).height;
        if w == 0 as u32 || h == 0 as u32 {
            return;
        }
        memcpy((&raw mut gc0).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
        memcpy((&raw mut gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
        style_apply(
            &mut gc,
            pane.model()
                .state()
                .options(window.option_owner()),
            b"tree-mode-selection-style\0".as_ptr() as *const ::core::ffi::c_char,
            ptr::null_mut(),
        );
        memcpy((&raw mut box_gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
        style_apply(
            &mut box_gc,
            pane.model()
                .state()
                .options(window.option_owner()),
            b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
            ptr::null_mut(),
        );
        dfg = gc.foreground;
        dfg0 = gc0.foreground;
        ctx = ScreenWriter::start(&mut *s);
        screen_write_clearscreen(&mut ctx, Colour::Default);
        let mut tree = FormatTree::new_with_defaults(
            pane.model(),
            None,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            pane_pointer,
        );
        keylen = 0 as i32;
        i = 0 as u32;
        while i
            < (*mtd)
                .lines
                .len() as u32
        {
            let tree_line = (&*mtd).line(i);
            item_id = tree_line.item;
            let item = (*mtd).item(item_id);
            if item.key != Key::NONE {
                if item.keylen as i32 + 3 as i32 > keylen {
                    keylen = (item.keylen + 3) as i32;
                }
            }
            i = i + 1;
        }
        i = 0 as u32;
        while i < (*mtd).maxdepth + 1 {
            *alignlen
                .as_mut_ptr()
                .offset(i as isize) = 0 as i32;
            i = i + 1;
        }
        i = 0 as u32;
        while i
            < (*mtd)
                .lines
                .len() as u32
        {
            line = ptr::from_ref((&*mtd).line(i));
            item_id = (*line).item;
            let item = (*mtd).item(item_id);
            let name_len = item
                .name
                .len() as i32;
            if item.align != 0 && name_len > alignlen[(*line).depth as usize] {
                alignlen[(*line).depth as usize] = name_len;
            }
            i = i + 1;
        }
        i = 0 as u32;
        while i
            < (*mtd)
                .lines
                .len() as u32
        {
            if i >= (*mtd).offset {
                // h >= 1: mode_tree_draw returns earlier when the list height is 0.
                if i > (*mtd).offset + h - 1 {
                    break;
                }
                line = ptr::from_ref((&*mtd).line(i));
                item_id = (*line).item;
                let item = (*mtd).item(item_id);
                screen_write_cursormove(&mut ctx, Some(0), Some(i - (*mtd).offset), false);
                if item.key != Key::NONE {
                    tree.add(b"mode_tree_key", |message| message.bytes(&item.keystr));
                } else {
                    tree.add(b"mode_tree_key", |message| message.bytes(b""));
                }
                tree.add(b"mode_tree_key_width", |message| write!(message, "{keylen}"));
                tree.add(b"mode_tree_selected", |message| write!(message, "{}", (i == (*mtd).current) as i32));
                if (*line).depth == 0 as u32 {
                    tree.add(b"mode_tree_repeat", |message| write!(message, "{}", 0 as u32));
                    tree.add(b"mode_tree_branch", |message| message.bytes(b"0"));
                    tree.add(b"mode_tree_parent_last", |message| message.bytes(b"0"));
                } else {
                    tree.add(b"mode_tree_repeat", |message| write!(message, "{}", (*line).depth - 1));
                    tree.add(b"mode_tree_branch", |message| message.bytes(b"1"));
                    let parent_is_last = if let Some(parent_id) = item.parent {
                        let parent = (*mtd).item(parent_id);
                        let parent_line = (&*mtd).line(parent.line);
                        parent_line.last != 0
                    } else {
                        false
                    };
                    tree.add(b"mode_tree_parent_last", |message| write!(message, "{}", parent_is_last as i32));
                }
                let has_children = !item
                    .children
                    .is_empty();
                tree.add(b"mode_tree_has_children", |message| write!(message, "{}", has_children as i32));
                tree.add(b"mode_tree_last", |message| write!(message, "{}", (*line).last));
                tree.add(b"mode_tree_expanded", |message| write!(message, "{}", item.expanded));
                tree.add(b"mode_tree_flat", |message| write!(message, "{}", (*line).flat));
                let prefix = tree.expand(MODE_TREE_PREFIX_FORMAT.to_bytes());
                prefix_width = format_width(&prefix);
                if prefix_width > w {
                    prefix_width = w;
                }
                let alignment = alignlen[(*line).depth as usize] as usize;
                let mut text = Vec::with_capacity(
                    alignment
                        + item
                            .name
                            .len()
                        + 32,
                );
                if item.align != 0 {
                    text.resize(
                        alignment
                            - item
                                .name
                                .len(),
                        b' ',
                    );
                }
                text.extend_from_slice(&item.name);
                if item.tagged != 0 {
                    text.push(b'*');
                }
                if item
                    .text
                    .is_some()
                {
                    text.extend_from_slice(b"#[fg=themelightgrey]: #[default]");
                }
                let text = BString::from(text);
                text_width = format_width(&text);
                left = if prefix_width < w { w - prefix_width } else { 0 as u32 };
                if text_width > left {
                    text_width = left;
                }
                width = prefix_width + text_width;
                if item.tagged != 0 {
                    gc.foreground = Colour::Theme(ThemeColour::Cyan);
                    gc0.foreground = Colour::Theme(ThemeColour::Cyan);
                }
                if i != (*mtd).current {
                    screen_write_clearendofline(&mut ctx, Colour::Default);
                    format_draw(&mut ctx, &grid_default_cell, prefix_width, &prefix, None, false);
                    if left != 0 as u32 {
                        screen_write_cursormove(&mut ctx, Some(prefix_width), Some(i - (*mtd).offset), false);
                        format_draw(&mut ctx, &gc0, left, &text, None, false);
                        if let Some(item_text) = item
                            .text
                            .as_deref()
                            && width < w
                        {
                            screen_write_cursormove(&mut ctx, Some(width), Some(i - (*mtd).offset), false);
                            format_draw(&mut ctx, &gc0, w - width, item_text, None, false);
                        }
                    }
                } else {
                    screen_write_clearendofline(&mut ctx, gc.background);
                    format_draw(&mut ctx, &gc, prefix_width, &prefix, None, true);
                    if left != 0 as u32 {
                        screen_write_cursormove(&mut ctx, Some(prefix_width), Some(i - (*mtd).offset), false);
                        format_draw(&mut ctx, &gc, left, &text, None, true);
                        if let Some(item_text) = item
                            .text
                            .as_deref()
                            && width < w
                        {
                            screen_write_cursormove(&mut ctx, Some(width), Some(i - (*mtd).offset), false);
                            format_draw(&mut ctx, &gc, w - width, item_text, None, true);
                        }
                    }
                }
                if item.tagged != 0 {
                    gc.foreground = dfg;
                    gc0.foreground = dfg0;
                }
            }
            i = i + 1;
        }
        if (*mtd).preview != ModeTreePreviewMode::MODE_TREE_PREVIEW_OFF.0 as i32 {
            let screen = &*s;
            let grid = screen.grid();
            sy = grid.height;
            // The list can exceed the screen in a tiny pane; preserve C's preview-row subtraction.
            let preview_rows = sy.wrapping_sub(h);
            if sy > 4 && h >= 2 && preview_rows > 4 && w > 4 {
                line = ptr::from_ref((&*mtd).line((*mtd).current));
                item_id = (*line).item;
                if (*mtd)
                    .item(item_id)
                    .draw_as_parent
                    != 0
                {
                    item_id = (*mtd)
                        .item(item_id)
                        .parent
                        .expect("preview child has no parent");
                }
                let item = (*mtd).item(item_id);
                screen_write_cursormove(&mut ctx, Some(0), Some(h), false);
                screen_write_box(
                    &mut ctx,
                    w,
                    preview_rows,
                    BoxLines::BOX_LINES_DEFAULT,
                    &raw mut box_gc,
                    ptr::null(),
                );
                let mut title = Vec::with_capacity(
                    item.name
                        .len()
                        + 48,
                );
                title.push(b' ');
                title.extend_from_slice(&item.name);
                if !(*mtd)
                    .sort_crit
                    .order_seq
                    .is_null()
                {
                    title.extend_from_slice(b" (sort: ");
                    let order = sort_order_to_string(
                        (*mtd)
                            .sort_crit
                            .order,
                    );
                    let order = std::slice::from_raw_parts(order.cast(), strlen(order));
                    title.extend_from_slice(order);
                    if (*mtd)
                        .sort_crit
                        .reversed
                        != 0
                    {
                        title.extend_from_slice(b", reversed");
                    }
                    title.push(b')');
                    if let Some(view_name) = (*mtd)
                        .view_name
                        .as_deref()
                    {
                        title.extend_from_slice(b" (view: ");
                        title.extend_from_slice(view_name);
                        title.push(b')');
                    }
                }
                let title = BString::from(title);
                if (w - 2) as usize >= title.len() {
                    screen_write_cursormove(&mut ctx, Some(1), Some(h), false);
                    screen_write_puts(&mut ctx, &raw mut box_gc, |out| out.bytes(&title));
                    if (*mtd).no_matches != 0 {
                        n = size_of::<[::core::ffi::c_char; 11]>() - 1 as usize;
                    } else {
                        n = size_of::<[::core::ffi::c_char; 7]>() - 1 as usize;
                    }
                    if (*mtd)
                        .filter
                        .is_some()
                        && (w - 2) as usize >= title.len() + 10 + n + 2
                    {
                        screen_write_puts(&mut ctx, &raw mut box_gc, |out| out.bytes(b" (filter: "));
                        if (*mtd).no_matches != 0 {
                            screen_write_puts(&mut ctx, &raw mut box_gc, |out| out.bytes(b"no matches"));
                        } else {
                            screen_write_puts(&mut ctx, &raw mut box_gc, |out| out.bytes(b"active"));
                        }
                        screen_write_puts(&mut ctx, &raw mut box_gc, |out| out.bytes(b") "));
                    } else {
                        screen_write_puts(&mut ctx, &raw mut box_gc, |out| out.bytes(b" "));
                    }
                }
                // w > 4 and preview_rows > 4, so both gutters fit.
                box_x = w - 4;
                box_y = preview_rows - 2;
                if box_x != 0 as u32 && box_y != 0 as u32 {
                    screen_write_cursormove(&mut ctx, Some(2), Some(h + 1), false);
                    let item = item
                        .itemdata
                        .clone();
                    self.with_mode(|context, callbacks| {
                        (callbacks.draw)(context, self, item, &mut ctx, box_x, box_y)
                    });
                }
            }
        }
        if (*mtd).help != 0 {
            self.draw_help(&mut ctx);
        }
        if !(*mtd)
            .prompt
            .is_null()
        {
            self.draw_prompt(&mut ctx);
        } else {
            (*s).mode
                .remove(ScreenMode::CURSOR);
            screen_write_cursormove(&mut ctx, Some(0), Some((*mtd).current - (*mtd).offset), false);
        }
        ctx.finish();
    }

    unsafe fn draw_prompt(&self, mut ctx: &mut ScreenWriter<'_>) {
        let mtd = self
            .0
            .as_ptr();
        let mut s: *mut Screen = &raw mut (*mtd).screen;
        let mut pdd = PromptDrawContext {
            cursor_x: ptr::null_mut(),
            area_x: 0,
            area_width: 0,
            prompt_line: 0,
        };
        let screen = &*s;
        let grid = screen.grid();
        let mut sx: u32 = grid.width;
        let mut sy: u32 = grid.height;
        let mut py: u32 = 0;
        if sx == 0 as u32 || sy == 0 as u32 {
            return;
        }
        if (*mtd).prompt_top != 0 {
            py = 0 as u32;
        } else {
            py = sy - 1;
        }
        pdd.cursor_x = &raw mut (*mtd).prompt_cx;
        pdd.area_x = 0 as u32;
        pdd.area_width = sx;
        pdd.prompt_line = py;
        (*s).mode
            .insert(ScreenMode::CURSOR);
        prompt_draw((*mtd).prompt, ctx, &raw mut pdd);
        screen_write_cursormove(ctx, Some((*mtd).prompt_cx), Some(py), false);
    }
    pub unsafe fn clear_prompt(&self) {
        let mtd = self
            .0
            .as_ptr();
        let prompt = (*mtd).prompt;
        if !prompt.is_null() {
            (*mtd).prompt = ptr::null_mut();
            (*mtd).prompt_client = None;
            drop(Box::from_raw(prompt));
            (*mtd)
                .screen
                .mode
                .remove(ScreenMode::CURSOR);
        }
    }
    pub unsafe fn has_prompt(&self) -> bool {
        !(*self
            .0
            .as_ptr())
        .prompt
        .is_null()
    }

    unsafe fn prompt_accept(
        tree: ModeTree,
        item: QueueItemId,
        io: &mut crate::app::driver::IoContext<'_>,
    ) -> CmdResult {
        let client = io
            .core()
            .queue_item(item)
            .client();
        let mut key = Key::from_char('y');
        if tree.has_prompt() && !client.is_null() {
            tree.key(client, &mut key, None, None, None);
        }
        Ok(CmdFlow::Normal)
    }

    /// Installs a prompt whose callbacks stop routing once this tree mode is gone.
    pub unsafe fn set_prompt(
        &self,
        client: *mut Client,
        prompt: &[u8],
        input: &[u8],
        prompt_type: PromptKind,
        flags: i32,
        mut input_callback: ModeTreePromptCallback,
    ) {
        let mtd = self
            .0
            .as_ptr();
        let pane = &*(*mtd).pane();
        let mut pd: PromptCreateOptions = PromptCreateOptions {
            core: pane.model(),
            fs: ptr::null(),
            prompt: ptr::null(),
            input: ptr::null(),
            r#type: PromptKind::PROMPT_TYPE_COMMAND,
            flags: 0,
            style: Cell::ZEROED,
            command_style: Cell::ZEROED,
            style_str: ptr::null(),
            command_style_str: ptr::null(),
            cstyle: CursorStyle::Default,
            command_cstyle: CursorStyle::Default,
            ccolour: Colour::Basic(AnsiColour::Black),
            command_ccolour: Colour::Basic(AnsiColour::Black),
            cmode: ScreenMode::empty(),
            command_cmode: ScreenMode::empty(),
            message_format: ptr::null(),
            keys: 0,
            word_separators: ptr::null(),
            callbacks: None,
        };
        let (session, owner) = if !client.is_null()
            && !(*client)
                .session()
                .is_null()
        {
            (
                (*client).session(),
                OptionOwner::Session(
                    (*client)
                        .session_key()
                        .expect("attached client has a session key"),
                ),
            )
        } else {
            (ptr::null_mut(), OptionOwner::GlobalSession)
        };
        let prompt_top = option_number(
            pd.core
                .state(),
            owner,
            b"status-position",
        ) == 0;
        self.clear_prompt();
        (*mtd).prompt_top = prompt_top as i32;
        prompt_set_options(&raw mut pd, session);
        let prompt_string = build_c_string_or_fatal(|value| value.bytes(prompt));
        let input_string = build_c_string_or_fatal(|value| value.bytes(input));
        pd.prompt = prompt_string.as_ptr();
        pd.input = input_string.as_ptr();
        pd.r#type = prompt_type;
        pd.flags = flags | PROMPT_ISMODE;
        let weak_tree = self.downgrade();
        let prompt_client = Rc::new(StdCell::new(client));
        let callback_client = Rc::clone(&prompt_client);
        pd.callbacks = Some(PromptCallbacks {
            input: Some(Box::new(move |input, key| {
                let Some(tree) = weak_tree.upgrade() else {
                    return PromptResult::PROMPT_CLOSE;
                };
                let client = callback_client.get();
                tree.with_mode(|context, _| input_callback(context, &tree, client, input, key))
                    .unwrap_or(PromptResult::PROMPT_CLOSE)
            })),
            on_free: None,
        });
        (*mtd).prompt = prompt_create(&mut pd);
        (*mtd).prompt_client = Some(prompt_client);
        self.draw();
        let pane = &mut *(*mtd).pane();
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
        if flags & PROMPT_SINGLE != 0 && flags & PROMPT_ACCEPT != 0 && !client.is_null() {
            let core = (*(*mtd).pane())
                .model()
                .state();
            let tree = self.clone();
            let callback = cmdq_get_callback(c"mode_tree_prompt_accept".as_ptr(), move |item, io| {
                ModeTree::prompt_accept(tree, item, io)
            });
            core.append(client, callback);
        }
    }

    unsafe fn search_matches(&self, id: TreeNodeId, search: &BStr, ignore_case: i32) -> bool {
        let mtd = self
            .0
            .as_ptr();
        let item = (*mtd).item(id);
        let itemdata = item
            .itemdata
            .clone();
        let name = item
            .name
            .clone();
        if let Some(found) = self
            .with_mode(|context, callbacks| (callbacks.search)(context, self, itemdata, search, ignore_case))
            .flatten()
        {
            return found != 0;
        }
        let name = build_c_string_or_fatal(|value| value.bytes(&name));
        let search = build_c_string_or_fatal(|value| value.bytes(search));
        if ignore_case == 0 {
            !strstr(name.as_ptr(), search.as_ptr()).is_null()
        } else {
            !strcasestr(name.as_ptr(), search.as_ptr()).is_null()
        }
    }

    unsafe fn search(&self, direction: ModeTreeSearchDirection) -> Option<TreeNodeId> {
        let mtd = self
            .0
            .as_ptr();
        let Some(search) = (*mtd)
            .search
            .as_ref()
        else {
            return None;
        };
        let search = search.as_bstr();
        let current_item = (&*mtd)
            .line((*mtd).current)
            .item;
        let mut items = Vec::new();
        mode_tree_collect_items(&(*mtd).items, &(*mtd).children, &mut items);
        let current_index = items
            .iter()
            .position(|item| *item == current_item)
            .expect("current mode tree line must belong to the item tree");
        for distance in 1..items.len() {
            let index = if direction == ModeTreeSearchDirection::MODE_TREE_SEARCH_FORWARD {
                (current_index + distance) % items.len()
            } else {
                (current_index + items.len() - distance) % items.len()
            };
            let item = items[index];
            if self.search_matches(item, search, (*mtd).search_icase) {
                return Some(item);
            }
        }
        None
    }

    unsafe fn set_search_result(&self) {
        let mtd = self
            .0
            .as_ptr();
        let Some(item) = self.search((*mtd).search_dir) else {
            return;
        };
        let tag = (*mtd)
            .item(item)
            .tag;
        let mut parent = (*mtd)
            .item(item)
            .parent;
        while let Some(id) = parent {
            let node = (*mtd).item_mut(id);
            node.expanded = 1;
            parent = node.parent;
        }
        self.rebuild();
        self.set_current(tag);
        self.draw();
        let pane = &mut *(*mtd).pane();
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
    unsafe fn search_callback(
        _context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        _client: *mut Client,
        input: *const i8,
        key: PromptKeyResult,
    ) -> PromptResult {
        let mtd = tree
            .0
            .as_ptr();
        if input.is_null() || *input == 0 {
            (*mtd).search = None;
        } else {
            let search = std::slice::from_raw_parts(input.cast(), strlen(input));
            (*mtd).search = Some(BString::from(search));
            (*mtd).search_icase = mode_tree_is_lowercase(search);
            tree.set_search_result();
        }
        if key.0 == PromptKeyResult::PROMPT_KEY_HANDLED.0 {
            return PromptResult::PROMPT_CONTINUE;
        }
        return PromptResult::PROMPT_CLOSE;
    }
    unsafe fn filter_callback(
        _context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        _client: *mut Client,
        input: *const i8,
        key: PromptKeyResult,
    ) -> PromptResult {
        let mtd = tree
            .0
            .as_ptr();
        if input.is_null() || *input == 0 {
            (*mtd).filter = None;
        } else {
            let filter = std::slice::from_raw_parts(input.cast(), strlen(input));
            (*mtd).filter = Some(BString::from(filter));
        }
        tree.rebuild();
        tree.draw();
        let pane = &mut *(*mtd).pane();
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
        if key.0 == PromptKeyResult::PROMPT_KEY_HANDLED.0 {
            return PromptResult::PROMPT_CONTINUE;
        }
        return PromptResult::PROMPT_CLOSE;
    }
    unsafe fn clear_filter(&self) {
        let mtd = self
            .0
            .as_ptr();
        (*mtd).filter = None;
        self.rebuild();
        self.draw();
        let pane = &mut *(*mtd).pane();
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
    unsafe fn display_menu(&self, client: *mut Client, mut x: u32, mut y: u32, outside: bool) {
        let mtd = self
            .0
            .as_ptr();
        let mut menu: *mut Menu = ptr::null_mut();
        let mut items: *const MenuItem = ptr::null();
        let line;
        let mut entries = [MenuItem {
            name: ptr::null(),
            key: Key::NONE,
            command: ptr::null(),
        }; 5];
        if (*mtd).offset + y
            >= (*mtd)
                .lines
                .len() as u32
        {
            line = (*mtd).current;
        } else {
            line = (*mtd).offset + y;
        }
        let item = (*mtd).item(
            (&*mtd)
                .line(line)
                .item,
        );
        let title = if !outside {
            items = (*mtd).menu;
            let mut title = Vec::with_capacity(
                item.name
                    .len()
                    + 16,
            );
            title.extend_from_slice(b"#[align=centre]");
            title.extend_from_slice(&item.name);
            build_c_string_or_fatal(|value| value.bytes(&title))
        } else {
            for (entry, (name, key)) in entries
                .iter_mut()
                .zip(mode_tree_menu_items)
            {
                entry.name = name.as_ptr();
                entry.key = key;
            }
            items = entries.as_ptr();
            build_c_string_or_fatal(|value| value.bytes(b""))
        };
        menu = menu_create(title.as_ptr());
        menu_add_items(menu, items, None, client, ptr::null_mut());
        let half = ((*menu).width + 4) / 2;
        if x >= half {
            x -= half;
        } else {
            x = 0 as u32;
        }
        // Pane offsets are signed. C adds them as `u32`, which wraps; a negative
        // offset larger than the origin is clamped to 0 (the menu cannot sit left of
        // the pane origin in a way a wrapped coordinate would draw).
        let pane = &*(*mtd).pane();
        x = add_pane_offset(x, pane.xoff);
        y = add_pane_offset(y, pane.yoff);
        if menu_display(
            menu,
            0 as i32,
            0 as i32,
            None,
            x,
            y,
            client,
            BoxLines::BOX_LINES_DEFAULT,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null_mut(),
            Some(Box::new({
                let tree = self.downgrade();
                move |_menu, _index, key| {
                    if key == Key::NONE {
                        return;
                    }
                    let Some(tree) = tree.upgrade() else {
                        return;
                    };
                    let mtd = tree
                        .0
                        .as_ptr();
                    unsafe {
                        if !tree.is_live() {
                            return;
                        }
                        if line >= {
                            (*mtd)
                                .lines
                                .len() as u32
                        } {
                            return;
                        }
                        (*mtd).current = line;
                        tree.with_mode(|context, _| {
                            context.key(ModeKeyArgs {
                                client: client
                                    .as_ref()
                                    .and_then(|client| client.model_key),
                                session: None,
                                winlink: None,
                                key,
                                mouse: None,
                            })
                        });
                    }
                }
            })),
        ) != 0 as i32
        {
            menu_free(menu);
        }
    }
    unsafe fn mode_tree_draw_help_line(
        mut ctx: &mut ScreenWriter<'_>,
        mut gc: *const Cell,
        tree: &mut FormatTree,
        mut line: *const ::core::ffi::c_char,
        mut item: *const ::core::ffi::c_char,
        mut x: u32,
        mut y: u32,
        mut w: u32,
    ) {
        let mut replaced: *mut ::core::ffi::c_char = ptr::null_mut();
        replaced = cmd_template_replace(line, item, 1 as i32);
        let replaced_bytes = std::slice::from_raw_parts(replaced.cast(), strlen(replaced));
        let expanded = tree.expand(replaced_bytes);
        free(replaced.cast());
        screen_write_cursormove(ctx, Some(x), Some(y), false);
        screen_write_clearcharacter(ctx, w, (*gc).background);
        screen_write_cursormove(ctx, Some(x), Some(y), false);
        format_draw(&mut *ctx, &*gc, w, &expanded, None, false);
    }
    unsafe fn draw_help(&self, mut ctx: &mut ScreenWriter<'_>) {
        let mtd = self
            .0
            .as_ptr();
        let mut s: *mut Screen = &raw mut (*mtd).screen;
        let pane = &*(*mtd).pane();
        let window_pointer = pane.window();
        let window = &*window_pointer;
        let mut box_gc: Cell = Cell::default();
        let mut gc: Cell = Cell::default();
        let mut line: *mut *const ::core::ffi::c_char = ptr::null_mut();
        let mut lines: *mut *const ::core::ffi::c_char = ptr::null_mut();
        let mut item: *const ::core::ffi::c_char = b"item\0".as_ptr() as *const ::core::ffi::c_char;
        let screen = &*s;
        let grid = screen.grid();
        let mut sx: u32 = grid.width;
        let mut sy: u32 = grid.height;
        let mut x: u32 = 0;
        let mut y: u32 = 0;
        let mut w: u32 = 0;
        let mut h: u32 = 0 as u32;
        let mut box_w: u32 = 0;
        let mut box_h: u32 = 0;
        let help_lines = self
            .with_mode(|context, callbacks| (callbacks.help)(context, self, &mut w, &mut item))
            .flatten();
        if let Some(help_lines) = help_lines {
            lines = help_lines;
            if w < MODE_TREE_HELP_DEFAULT_WIDTH as u32 {
                w = MODE_TREE_HELP_DEFAULT_WIDTH as u32;
            }
        } else {
            w = MODE_TREE_HELP_DEFAULT_WIDTH as u32;
        }
        h = mode_tree_help_start.len() as u32;
        line = lines;
        while !line.is_null() && !(*line).is_null() {
            h = h + 1;
            line = line.offset(1);
        }
        h += 1;
        box_w = w + 2;
        box_h = h + 2;
        if sx < box_w || sy < box_h {
            return;
        }
        x = (sx - box_w) / 2;
        y = (sy - box_h) / 2;
        memcpy((&raw mut box_gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
        style_apply(
            &mut box_gc,
            pane.model()
                .state()
                .options(window.option_owner()),
            b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
            ptr::null_mut(),
        );
        memcpy((&raw mut gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
        let mut tree = FormatTree::new_with_defaults(
            pane.model(),
            None,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            (*mtd).pane(),
        );
        screen_write_cursormove(ctx, Some(x), Some(y), false);
        screen_write_box(ctx, box_w, box_h, BoxLines::BOX_LINES_DEFAULT, &raw mut box_gc, ptr::null());
        y = y + 1;
        x = x + 1;
        for help_line in mode_tree_help_start {
            Self::mode_tree_draw_help_line(ctx, &raw mut gc, &mut tree, help_line.as_ptr(), item, x, y, w);
            y = y + 1;
        }
        line = lines;
        while !line.is_null() && !(*line).is_null() {
            Self::mode_tree_draw_help_line(ctx, &raw mut gc, &mut tree, *line, item, x, y, w);
            line = line.offset(1);
            y = y + 1;
        }
        Self::mode_tree_draw_help_line(ctx, &raw mut gc, &mut tree, mode_tree_help_end.as_ptr(), item, x, y, w);
    }
    unsafe fn display_help(&self) {
        let mtd = self
            .0
            .as_ptr();
        (*mtd).help = 1 as i32;
        self.draw();
    }
    pub unsafe fn key(
        &self,
        client: *mut Client,
        key: &mut Key,
        mouse: Option<&mut MouseEvent>,
        x_out: Option<&mut u32>,
        y_out: Option<&mut u32>,
    ) -> bool {
        let mtd = self
            .0
            .as_ptr();
        let mouse = mouse.map_or(ptr::null_mut(), ptr::from_mut);
        let mut line: *const ModeTreeLine = ptr::null();
        let mut current = TreeNodeId(0);
        let mut i: u32 = 0;
        let mut x: u32 = 0;
        let mut y: u32 = 0;
        let mut py: u32 = 0;
        let mut sx: u32 = 0;
        let mut choice: i32 = 0;
        let mut preview: i32 = 0;
        let mut result: PromptKeyResult = PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        let mut redraw: i32 = 0;
        let mut prompt: *mut Prompt = ptr::null_mut();
        if (*mtd)
            .lines
            .is_empty()
        {
            *key = Key::NONE;
            return true;
        }
        if !(*mtd)
            .prompt
            .is_null()
        {
            redraw = 0 as i32;
            prompt = (*mtd).prompt;
            if let Some(prompt_client) = &(*mtd).prompt_client {
                prompt_client.set(client);
            }
            if (*key).is_mouse() {
                if mouse.is_null()
                    || (*mouse).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
                    || (*mouse).button & MOUSE_MASK_DRAG as u32 != 0
                    || (*mouse).button & MOUSE_MASK_BUTTONS as u32 == 3 as u32
                    || cmd_mouse_at((*mtd).pane(), mouse, &raw mut x, &raw mut y, 0 as i32) != 0 as i32
                {
                    result = PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
                } else {
                    let screen = &(*mtd).screen;
                    let grid = screen.grid();
                    sx = grid.width;
                    if (*mtd).prompt_top != 0 {
                        py = 0 as u32;
                    } else {
                        py = grid.height - 1;
                    }
                    if y == py {
                        result = prompt_mouse(prompt, x, 0 as u32, sx, &raw mut redraw);
                    } else {
                        result = PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
                    }
                }
            } else {
                result = prompt_key(prompt, *key, &raw mut redraw);
            }
            if let Some(prompt_client) = &(*mtd).prompt_client {
                prompt_client.set(ptr::null_mut());
            }
            if ptr::addr_eq((*mtd).prompt, prompt)
                && (result.0 == PromptKeyResult::PROMPT_KEY_CLOSE.0 || prompt_closed(prompt) != 0)
            {
                self.clear_prompt();
            }
            if redraw != 0 || !ptr::addr_eq((*mtd).prompt, prompt) {
                self.draw();
                let pane = &mut *(*mtd).pane();
                pane.flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            }
            if result.0 != PromptKeyResult::PROMPT_KEY_NOT_HANDLED.0 {
                *key = Key::NONE;
                return false;
            }
        }
        if (*mtd).help != 0 {
            if (*key).is_mouse() {
                *key = Key::NONE;
                return false;
            }
            if *key == Key::FOCUS_IN || *key == Key::FOCUS_OUT {
                *key = Key::NONE;
                return false;
            }
            (*mtd).help = 0 as i32;
            self.draw();
            *key = Key::NONE;
            return false;
        }
        if (*key).is_mouse() && !mouse.is_null() {
            if cmd_mouse_at((*mtd).pane(), mouse, &raw mut x, &raw mut y, 0 as i32) != 0 as i32 {
                *key = Key::NONE;
                return false;
            }
            if let Some(x_out) = x_out {
                *x_out = x;
            }
            if let Some(y_out) = y_out {
                *y_out = y;
            }
            if x > (*mtd).width || y > (*mtd).height {
                preview = (*mtd).preview;
                if *key == Key::MOUSEDOWN3_PANE {
                    self.display_menu(client, x, y, true);
                }
                if preview == ModeTreePreviewMode::MODE_TREE_PREVIEW_OFF.0 as i32 {
                    *key = Key::NONE;
                }
                return false;
            }
            if (*mtd).offset + y
                < (*mtd)
                    .lines
                    .len() as u32
            {
                if *key == Key::MOUSEDOWN1_PANE || *key == Key::MOUSEDOWN3_PANE || *key == Key::DOUBLECLICK1_PANE
                {
                    (*mtd).current = (*mtd).offset + y;
                }
                if *key == Key::DOUBLECLICK1_PANE {
                    *key = Key::from_char('\r');
                } else {
                    if *key == Key::MOUSEDOWN3_PANE {
                        self.display_menu(client, x, y, false);
                    }
                    *key = Key::NONE;
                }
            } else {
                if *key == Key::MOUSEDOWN3_PANE {
                    self.display_menu(client, x, y, false);
                }
                *key = Key::NONE;
            }
            return false;
        }
        line = ptr::from_ref((&*mtd).line((*mtd).current));
        current = (*line).item;
        choice = -1 as i32;
        i = 0 as u32;
        while i
            < (*mtd)
                .lines
                .len() as u32
        {
            let tree_line = (&*mtd).line(i);
            let item = (*mtd).item(tree_line.item);
            if *key == item.key {
                choice = i as i32;
                break;
            } else {
                i = i + 1;
            }
        }
        if choice != -1 as i32 {
            (*mtd).current = choice as u32;
            *key = Key::from_char('\r');
            return false;
        }
        match u64::from(*key) {
            113 | 27 | 35184372088923 | 35184372088935 => return true,
            8589934600 | 35184372088936 => {
                self.display_help();
            }
            8589934619 | 107 | 38654705664 | 35184372088944 => {
                self.up(true);
            }
            8589934620 | 106 | 34359738368 | 35184372088942 => {
                self.down(true);
            }
            70377334112283 | 75 => {
                self.swap(-1);
            }
            70377334112284 | 74 => {
                self.swap(1);
            }
            8589934617 | 35184372088930 => {
                i = 0 as u32;
                while i < (*mtd).height {
                    if (*mtd).current == 0 as u32 {
                        break;
                    }
                    self.up(true);
                    i = i + 1;
                }
            }
            8589934616 | 35184372088934 => {
                i = 0 as u32;
                while i < (*mtd).height {
                    if (*mtd).current
                        == (*mtd)
                            .lines
                            .len() as u32
                            - 1
                    {
                        break;
                    }
                    self.down(true);
                    i = i + 1;
                }
            }
            103 | 8589934614 => {
                (*mtd).current = 0 as u32;
                (*mtd).offset = 0 as u32;
            }
            71 | 8589934615 => {
                if (*mtd)
                    .lines
                    .is_empty()
                {
                    return false;
                }
                (*mtd).current = (*mtd)
                    .lines
                    .len() as u32
                    - 1;
                (*mtd).offset = offset_if_past_window((*mtd).current, (*mtd).height).unwrap_or(0);
            }
            116 => {
                if (*mtd)
                    .item(current)
                    .no_tag
                    == 0
                {
                    if (*mtd)
                        .item(current)
                        .tagged
                        == 0
                    {
                        let mut parent = (*mtd)
                            .item(current)
                            .parent;
                        while let Some(id) = parent {
                            let node = (*mtd).item_mut(id);
                            node.tagged = 0;
                            parent = node.parent;
                        }
                        let children = (*mtd)
                            .item(current)
                            .children
                            .clone();
                        mode_tree_clear_tagged(&mut *mtd, &children);
                        (*mtd)
                            .item_mut(current)
                            .tagged = 1;
                    } else {
                        (*mtd)
                            .item_mut(current)
                            .tagged = 0;
                    }
                    if !mouse.is_null() {
                        self.down(false);
                    }
                }
            }
            84 => {
                let items: Vec<TreeNodeId> = (*mtd)
                    .lines
                    .iter()
                    .map(|line| line.item)
                    .collect();
                for id in items {
                    (*mtd)
                        .item_mut(id)
                        .tagged = 0;
                }
            }
            35184372088948 => {
                let items: Vec<TreeNodeId> = (*mtd)
                    .lines
                    .iter()
                    .map(|line| line.item)
                    .collect();
                for id in items {
                    let item = (*mtd).item(id);
                    let should_tag = if let Some(parent) = item.parent {
                        (*mtd)
                            .item(parent)
                            .no_tag
                            != 0
                    } else {
                        item.no_tag == 0
                    };
                    (*mtd)
                        .item_mut(id)
                        .tagged = should_tag as i32;
                }
            }
            79 => {
                sort_next_order(&raw mut (*mtd).sort_crit);
                self.rebuild();
            }
            114 => {
                (*mtd)
                    .sort_crit
                    .reversed = ((*mtd)
                    .sort_crit
                    .reversed
                    == 0) as i32;
                self.rebuild();
            }
            8589934621 | 104 | 45 => {
                let target = if (*line).flat != 0
                    || (*mtd)
                        .item(current)
                        .expanded
                        == 0
                {
                    (*mtd)
                        .item(current)
                        .parent
                } else {
                    Some(current)
                };
                if let Some(target) = target {
                    let item = (*mtd).item_mut(target);
                    item.expanded = 0;
                    (*mtd).current = item.line;
                    self.rebuild();
                } else {
                    self.up(false);
                }
            }
            8589934622 | 108 | 43 => {
                if (*line).flat != 0
                    || (*mtd)
                        .item(current)
                        .expanded
                        != 0
                {
                    self.down(false);
                } else if (*line).flat == 0 {
                    (*mtd)
                        .item_mut(current)
                        .expanded = 1;
                    self.rebuild();
                }
            }
            17592186044461 => {
                let roots = (*mtd)
                    .children
                    .clone();
                for id in roots {
                    (*mtd)
                        .item_mut(id)
                        .expanded = 0;
                }
                self.rebuild();
            }
            17592186044459 => {
                let roots = (*mtd)
                    .children
                    .clone();
                for id in roots {
                    (*mtd)
                        .item_mut(id)
                        .expanded = 1;
                }
                self.rebuild();
            }
            63 | 47 | 35184372088947 => {
                (*mtd).search_dir = ModeTreeSearchDirection::MODE_TREE_SEARCH_FORWARD;
                self.set_prompt(
                    client,
                    b"(search) ",
                    b"",
                    PromptKind::PROMPT_TYPE_SEARCH,
                    PROMPT_NOFORMAT,
                    Box::new(|context, tree, client, input, key| unsafe {
                        Self::search_callback(context, tree, client, input, key)
                    }),
                );
            }
            110 => {
                (*mtd).search_dir = ModeTreeSearchDirection::MODE_TREE_SEARCH_FORWARD;
                self.set_search_result();
            }
            78 => {
                (*mtd).search_dir = ModeTreeSearchDirection::MODE_TREE_SEARCH_BACKWARD;
                self.set_search_result();
            }
            102 => {
                let input = match (*mtd)
                    .filter
                    .as_ref()
                {
                    Some(filter) => filter.clone(),
                    None => BString::default(),
                };
                self.set_prompt(
                    client,
                    b"(filter) ",
                    &input,
                    PromptKind::PROMPT_TYPE_SEARCH,
                    PROMPT_NOFORMAT,
                    Box::new(|context, tree, client, input, key| unsafe {
                        Self::filter_callback(context, tree, client, input, key)
                    }),
                );
            }
            99 => {
                self.clear_prompt();
                self.clear_filter();
            }
            118 => {
                match (*mtd).preview {
                    0 => {
                        (*mtd).preview = ModeTreePreviewMode::MODE_TREE_PREVIEW_BIG.0 as i32;
                    }
                    1 => {
                        (*mtd).preview = ModeTreePreviewMode::MODE_TREE_PREVIEW_OFF.0 as i32;
                    }
                    2 => {
                        (*mtd).preview = ModeTreePreviewMode::MODE_TREE_PREVIEW_NORMAL.0 as i32;
                    }
                    _ => {}
                }
                self.rebuild();
                if (*mtd).preview != ModeTreePreviewMode::MODE_TREE_PREVIEW_OFF.0 as i32 {
                    if let Some(offset) = offset_if_past_window((*mtd).current, (*mtd).height) {
                        (*mtd).offset = offset;
                    }
                }
            }
            _ => {}
        }
        false
    }

    pub unsafe fn run_command(client: *mut Client, target: Option<&FindState>, template: &[u8], name: &[u8]) {
        let template = build_c_string_or_fatal(|value| value.bytes(template));
        let name = build_c_string_or_fatal(|value| value.bytes(name));
        let command = cmd_template_replace(template.as_ptr(), name.as_ptr(), 1 as i32);
        if !command.is_null() && *command as i32 != '\0' as i32 {
            let state = Rc::new(QueueState::new(target, None, QueueStateFlags::empty()));
            if let Err(error) = cmd_parse_and_append(command, ptr::null_mut(), client, Some(state))
                && !client.is_null()
            {
                let mut error = std::ffi::CString::from(error).into_bytes();
                if let Some(first) = error.first_mut() {
                    *first = toupper(*first as i32) as u8;
                }
                status_message_set(client, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                    message.bytes(&error)
                });
            }
        }
        free(command.cast());
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Key, ModeTreeItem, TreeItem, TreeNodeId, add_pane_offset, down_past_window, mode_tree_collect_items,
        mode_tree_find_item, mode_tree_remove_item, mode_tree_restore_state, offset_if_past_window,
    };
    use bstr::BString;
    use std::collections::BTreeMap;

    fn item(tag: u64) -> ModeTreeItem {
        ModeTreeItem {
            parent: None,
            itemdata: TreeItem::None,
            line: 0,
            key: Key::NONE,
            keystr: BString::default(),
            keylen: 0,
            tag,
            name: BString::default(),
            text: None,
            expanded: 0,
            tagged: 0,
            draw_as_parent: 0,
            no_tag: 0,
            align: 0,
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
        let root = TreeNodeId(1);
        let child = TreeNodeId(2);
        let sibling = TreeNodeId(3);
        let mut items = BTreeMap::from([(root, item(1)), (sibling, item(9))]);
        add_child(&mut items, root, child, 9);
        items
            .get_mut(&child)
            .unwrap()
            .expanded = 1;
        items
            .get_mut(&child)
            .unwrap()
            .tagged = 1;
        let roots = [root, sibling];

        let found = mode_tree_find_item(&items, &roots, 9).unwrap();
        assert!(std::ptr::eq(found, &items[&child]));
        assert_eq!((found.expanded, found.tagged), (1, 1));
        assert!(mode_tree_find_item(&items, &roots, 99).is_none());
        assert!(mode_tree_find_item(&items, &[], 9).is_none());
    }

    #[test]
    fn saved_state_preserves_expansion_and_visible_tags() {
        let mut saved = item(9);
        saved.expanded = 1;
        saved.tagged = 1;

        assert_eq!(mode_tree_restore_state(Some(&saved), true, 0), (1, 1));
        assert_eq!(mode_tree_restore_state(Some(&saved), false, 0), (1, 0));
        assert_eq!(mode_tree_restore_state(None, true, -1), (1, 0));
        assert_eq!(mode_tree_restore_state(None, true, 0), (0, 0));
    }

    #[test]
    fn item_collection_uses_tree_preorder() {
        let root = TreeNodeId(1);
        let child = TreeNodeId(2);
        let grandchild = TreeNodeId(3);
        let sibling = TreeNodeId(4);
        let mut items = BTreeMap::from([(root, item(1)), (sibling, item(4))]);
        add_child(&mut items, root, child, 2);
        add_child(&mut items, child, grandchild, 3);
        let roots = [root, sibling];
        let expected = vec![root, child, grandchild, sibling];
        let mut collected = Vec::new();

        mode_tree_collect_items(&items, &roots, &mut collected);
        assert_eq!(collected, expected);
        collected.clear();
        mode_tree_collect_items(&items, &[], &mut collected);
        assert!(collected.is_empty());
    }

    #[test]
    fn node_ids_survive_sibling_growth() {
        let first = TreeNodeId(1);
        let mut items = BTreeMap::from([(first, item(1))]);
        for tag in 2..100_u64 {
            items.insert(TreeNodeId(tag), item(tag));
        }
        assert_eq!(items[&first].tag, 1);
    }

    #[test]
    fn item_removal_drops_the_subtree_only() {
        let first = TreeNodeId(1);
        let target = TreeNodeId(2);
        let last = TreeNodeId(3);
        let child = TreeNodeId(20);
        let mut items = BTreeMap::from([(first, item(1)), (target, item(2)), (last, item(3))]);
        add_child(&mut items, target, child, 20);

        mode_tree_remove_item(&mut items, target);

        assert_eq!(items.len(), 2);
        assert_eq!(items[&first].tag, 1);
        assert_eq!(items[&last].tag, 3);
        assert!(!items.contains_key(&child));
    }

    #[test]
    fn zero_height_does_not_scroll_the_current_line() {
        // C's `height - 1` wraps, so the comparison never fires.
        assert_eq!(offset_if_past_window(3, 0), None);
        assert_eq!(offset_if_past_window(0, 5), None);
        assert_eq!(offset_if_past_window(5, 5), Some(1));
    }

    #[test]
    fn zero_height_down_does_not_scroll_from_the_top() {
        assert!(!down_past_window(1, 0, 0));
        assert!(down_past_window(2, 1, 0));
        assert!(down_past_window(5, 0, 4));
    }

    #[test]
    fn negative_pane_offset_does_not_wrap() {
        assert_eq!(add_pane_offset(5, -2), 3);
        assert_eq!(add_pane_offset(1, -4), 0);
        assert_eq!(add_pane_offset(3, 2), 5);
    }
}

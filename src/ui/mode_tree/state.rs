use super::*;
use crate::ui::prompt::PromptFlags;

#[path = "tree.rs"]
mod tree;
pub use tree::*;

/// Borrowed text and input mode for a tree-owned prompt.
pub(crate) struct TreePromptSpec<'a> {
    pub(crate) message: &'a [u8],
    pub(crate) input: &'a [u8],
    pub(crate) kind: PromptKind,
    pub(crate) flags: PromptFlags,
}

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
    fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut u64,
        filter: Option<&BStr>,
    );

    fn draw(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _item: TreeItem,
        _draw: &mut TreeDraw<'_>,
        _width: u32,
        _height: u32,
    ) {
    }
    fn has_preview() -> bool {
        false
    }
    fn search(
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
    fn key(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _item: TreeItem, _line: u32) -> Option<Key> {
        None
    }
    fn has_swap() -> bool {
        false
    }
    fn swap(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _current: TreeItem,
        _other: TreeItem,
        _sort: &mut SortCriteria,
    ) -> Option<i32> {
        None
    }
    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _sort: &mut SortCriteria) {}
    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<ModeTreeHelp> {
        None
    }
}

/// Mode-specific help appended to the tree's shared navigation help.
pub struct ModeTreeHelp {
    pub width: u32,
    pub item: &'static [u8],
    pub lines: &'static [&'static [u8]],
}

pub type ModeTreePromptCallback = Box<
    dyn FnMut(
        &mut ModeCtx<'_>,
        &ModeTree,
        Option<crate::mux::model::ClientKey>,
        Option<&[u8]>,
        PromptKeyResult,
    ) -> PromptResult,
>;

#[derive(Clone, Copy)]
pub(super) struct TreeModeCallbacks {
    pub(super) build: fn(&mut ModeCtx<'_>, &ModeTree, &mut SortCriteria, &mut u64, Option<&BStr>),
    pub(super) draw: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, &mut TreeDraw<'_>, u32, u32),
    pub(super) has_preview: bool,
    pub(super) search: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, &BStr, i32) -> Option<i32>,
    pub(super) height: fn(&mut ModeCtx<'_>, &ModeTree, u32) -> Option<u32>,
    pub(super) key: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, u32) -> Option<Key>,
    pub(super) has_swap: bool,
    pub(super) swap: fn(&mut ModeCtx<'_>, &ModeTree, TreeItem, TreeItem, &mut SortCriteria) -> Option<i32>,
    pub(super) sort: fn(&mut ModeCtx<'_>, &ModeTree, &mut SortCriteria),
    pub(super) help: fn(&mut ModeCtx<'_>, &ModeTree) -> Option<ModeTreeHelp>,
}

impl TreeModeCallbacks {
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

#[derive(Clone, Copy, Default)]
pub(crate) struct ModePane {
    pub(super) key: Option<PaneKey>,
}

impl ModePane {
    pub(crate) fn key(self) -> Option<PaneKey> {
        self.key
    }

    pub(crate) fn new(pane: &Pane) -> Self {
        Self {
            key: Some(pane.model_key()),
        }
    }
}

pub struct ModeTreeState {
    zoomed: Option<bool>,
    pane: ModePane,
    menu: &'static [(&'static [u8], Key)],
    sort_crit: SortCriteria,
    view_name: Option<BString>,
    items: TreeItems,
    cursor: TreeCursor,
    width: u32,
    height: u32,
    screen: Rc<RefCell<Option<Box<Screen>>>>,
    prompt: Option<Rc<RefCell<Prompt>>>,
    prompt_client: Option<Rc<StdCell<Option<crate::mux::model::ClientKey>>>>,
    prompt_cx: u32,
    prompt_top: i32,
    preview: ModeTreePreviewMode,
    search: TreeSearch,
    help: i32,
}

impl ModeTreeState {
    pub(super) fn item(&self, id: TreeNodeId) -> &ModeTreeItem {
        self.items
            .item(id)
    }

    pub(super) fn item_mut(&mut self, id: TreeNodeId) -> &mut ModeTreeItem {
        self.items
            .item_mut(id)
    }

    pub(super) fn line(&self, index: u32) -> &ModeTreeLine {
        &self
            .items
            .lines()[index as usize]
    }

    fn clear_tagged(&mut self, items: &[TreeNodeId]) {
        self.items
            .clear_tagged(items);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeTreeSearchDirection {
    Forward,
    Backward,
}
/// Stable identity for a node across arena growth and callback re-entry.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct TreeNodeId(pub(super) u64);

#[derive(Copy, Clone)]
pub struct ModeTreeLine {
    pub item: TreeNodeId,
    pub depth: u32,
    pub last: i32,
    pub flat: i32,
}
pub struct ModeTreeItem {
    parent: Option<TreeNodeId>,
    itemdata: TreeItem,
    line: u32,
    key: Key,
    keystr: BString,
    keylen: usize,
    tag: u64,
    name: BString,
    text: Option<BString>,
    expanded: bool,
    tagged: bool,
    draw_as_parent: bool,
    no_tag: bool,
    align: Align,
    children: Vec<TreeNodeId>,
}
#[derive(Clone, Copy)]
enum SwapDirection {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeTreePreviewMode {
    Off,
    Normal,
    Big,
}
pub const MODE_TREE_PREFIX_FORMAT: &CStr =
    c"#[fg=themelightgrey]#[bg=default]#[noacs]#{p/#{mode_tree_key_width}:#{?#{!=:#{mode_tree_key},},(#{mode_tree_key}),}}#{R:#{?mode_tree_parent_last,    ,#[acs]x#[fg=themelightgrey]#[bg=default]#[noacs]   },#{mode_tree_repeat}}#{?mode_tree_branch,#[acs]#{?mode_tree_last,mq,tq}+#[fg=themelightgrey]#[bg=default]#[noacs] ,}#{?mode_tree_has_children,#{?mode_tree_expanded,#[fg=themered]-#[fg=themelightgrey]#[bg=default]#[noacs] ,#[fg=themegreen]+#[fg=themelightgrey]#[bg=default]#[noacs] },#{?mode_tree_flat,,  }}";

use bstr::BStr;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::{SessionKey, WinLinkKey};
use soma_kernel::sort::SortCriteria;

use super::mode_tree::ModeTree;
use super::nodes::ObjectTag;
use super::tree_draw::TreeDraw;
use super::tree_item::TreeItem;
use crate::mode::mode_ctx::ModeCtx;

/// Tree callbacks reacquire mode state through `ModeCtx`, so no receiver borrow
/// remains live across format expansion, drawing, prompts, or command dispatch.
/// Mirrors the callback family in tmux's `struct mode_tree_data`; implementations
/// operate on their installed state and return `None` for unsupported optional behavior.
pub trait TreeMode: Sized + 'static {
    /// Populates rows using the current sort/filter and may replace the selection tag.
    /// Called after old nodes are saved and again without a filter if no roots match.
    fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut ObjectTag,
        filter: Option<&BStr>,
    );
    /// Draws the selected item's preview in the supplied cell-sized area.
    /// The tree state is not borrowed; implementations may expand formats and re-enter modes.
    fn draw(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _item: TreeItem,
        _draw: &mut TreeDraw<'_>,
        _width: u32,
        _height: u32,
    ) {
    }
    /// Declares whether preview layout and toggling are available for this mode.
    fn has_preview() -> bool {
        false
    }
    /// Tests the item's mode-specific search text with nonzero `icase` meaning ASCII folding.
    /// Returns `None` to use name matching, or zero/nonzero for no match/match.
    fn search(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _item: TreeItem,
        _text: &BStr,
        _icase: i32,
    ) -> Option<i32> {
        None
    }
    /// Requests rows reserved below the list, or `None` for standard preview sizing.
    fn height(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _screen_height: u32) -> Option<u32> {
        None
    }
    /// Supplies a shortcut for a zero-based visible row, or `None` for the default sequence.
    /// `Key::UNKNOWN` suppresses the default rather than requesting it.
    fn key(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _item: TreeItem, _line: u32) -> Option<Key> {
        None
    }
    /// Declares whether same-depth neighboring rows may be offered to the swap callback.
    fn has_swap() -> bool {
        false
    }
    /// Validates the mode-specific swap and may adjust sorting before the next rebuild.
    /// Returns the links the input controller exchanges, or `None` on refusal or when unsupported.
    fn swap(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _current: TreeItem,
        _other: TreeItem,
        _sort: &mut SortCriteria,
    ) -> Option<LinkSwap> {
        None
    }
    /// Installs the mode's sort cycle and resolves an unspecified initial order before building.
    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _sort: &mut SortCriteria) {}
    /// Supplies extra help, or `None` to retain only the shared navigation help.
    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<ModeTreeHelp> {
        None
    }
}

/// Two links of one session whose windows a swap callback approved exchanging.
/// The callback only validates; the input controller performs the exchange so the
/// model change runs on the command side, before the tree rebuilds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkSwap {
    /// Session containing both links whose windows will be exchanged.
    pub session: SessionKey,
    /// Link represented by the selected row before the exchange.
    pub current: WinLinkKey,
    /// Link represented by the neighboring row chosen for the exchange.
    pub other: WinLinkKey,
}

/// Mode-specific help appended to the tree's shared navigation help.
pub struct ModeTreeHelp {
    /// Requested text width in terminal cells, excluding the help box border.
    pub width: u32,
    /// Singular row noun substituted for `%1` in shared and mode-specific help lines.
    pub item: &'static [u8],
    /// Formatted help rows inserted after shared navigation and before the exit hint.
    pub lines: &'static [&'static [u8]],
}

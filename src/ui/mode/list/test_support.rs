use super::mode_tree::{TreeInteractionState, TreeModeCallbacks};
use super::tree_model::{ModeTreeState, TreeModel, TreeSearch};
use super::{ModePane, ModeTree, ModeTreePreviewMode};
use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::ui::mode::customize::CustomizeModeState;
use bstr::BString;
use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;

/// Observes a retained exact-mode share without adding a production test payload.
pub fn lifetime(tree: &ModeTree) -> Rc<Cell<Option<crate::ui::mode::id::ModeId>>> {
    Rc::clone(
        tree.model()
            .mode(),
    )
}

/// An empty standalone tree with a two-row viewport and no live mode.
pub fn tree() -> ModeTree {
    ModeTree::from_parts(
        TreeModel::new(
            ModeTreeState::new(
                ModePane::default(),
                SortCriteria::new(SortOrder::SORT_END, 0, &[]),
                2,
                ModeTreePreviewMode::Off,
                TreeSearch::new(None),
            ),
            None,
        ),
        TreeModeCallbacks::new::<CustomizeModeState>(),
        Rc::new(RefCell::new(TreeInteractionState::new(Some(false), &[], None, None))),
    )
}

/// The names of the tree's visible rows, top to bottom.
pub fn row_names(tree: &ModeTree) -> Vec<BString> {
    let state = tree
        .model()
        .borrow();
    state
        .items()
        .snapshot_nodes()
        .into_iter()
        .map(|id| {
            state
                .item(id)
                .name()
                .clone()
        })
        .collect()
}

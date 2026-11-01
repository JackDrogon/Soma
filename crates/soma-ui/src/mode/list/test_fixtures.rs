use std::cell::{Cell, RefCell};
use std::rc::Rc;

use bstr::BString;
use soma_kernel::sort::{SortCriteria, SortOrder};

use super::mode_tree::{ModeTree, TreeInteractionState, TreeModeCallbacks};
use super::pane_identity::ModePane;
use super::preview::ModeTreePreviewMode;
use super::tree_model::{ModeTreeState, TreeModel, TreeSearch};
use crate::mode::customize::customize_mode_state::CustomizeModeState;
use crate::mode::id;

/// Observes a retained exact-mode share without adding a production test payload.
pub(crate) fn lifetime(tree: &ModeTree) -> Rc<Cell<Option<id::ModeId>>> {
    Rc::clone(
        tree.model()
            .mode(),
    )
}

/// An empty standalone tree with a two-row viewport and no live mode.
pub(crate) fn tree() -> ModeTree {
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
pub(crate) fn row_names(tree: &ModeTree) -> Vec<BString> {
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

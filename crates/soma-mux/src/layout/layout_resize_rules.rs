use soma_kernel::model_key::LayoutNodeKey;

use crate::window::appearance::PaneStatus;

/// Window metadata captured before an exclusive tree borrow to enforce pane resize minima.
///
/// A rootless candidate has no pane status border; horizontal minima include reserved scrollbars.
#[derive(Clone, Copy)]
pub(crate) struct LayoutResizeRules {
    pub root: Option<LayoutNodeKey>,
    pub pane_status: PaneStatus,
    pub horizontal_minimum: u32,
}

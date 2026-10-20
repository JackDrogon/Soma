/// List/preview space policy, mirroring tmux's `enum mode_tree_preview`.
/// Normal reserves a smaller preview; Big prioritizes preview rows over list rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeTreePreviewMode {
    Off,
    Normal,
    Big,
}

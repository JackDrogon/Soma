/// List/preview space policy, mirroring tmux's `enum mode_tree_preview`.
/// Normal reserves a smaller preview; Big prioritizes preview rows over list rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeTreePreviewMode {
    /// Uses the screen for list rows without displaying a preview.
    Off,
    /// Favors list rows while reserving preview space when the screen is large enough.
    Normal,
    /// Favors preview content by limiting the list to a small part of the screen.
    Big,
}

use crate::kernel::option_choices::{AllowPassthrough, CursorStyleChoice};

/// Emulator rules resolved through pane, window and global-window inheritance by the upper layer.
/// Stored with the pane's screens, independently of the base-screen slot held by a writer.
/// Replaced after option commits and parent changes, never resolved by the parser or writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneSettings {
    /// Whether OSC/APC input may replace the pane title.
    pub allow_set_title: bool,
    /// Cursor policy reported when an application has not installed an override.
    pub cursor_style: CursorStyleChoice,
    /// Whether DCS strings reach visible terminals only, all terminals, or none.
    pub allow_passthrough: AllowPassthrough,
    /// Whether legacy rename strings may change the owning window's name.
    pub allow_rename: bool,
    /// Whether clearing a history-enabled pane scrolls the old screen into history.
    pub scroll_on_clear: bool,
    /// Whether the pane may enter or leave the alternate screen.
    pub alternate_screen: bool,
}

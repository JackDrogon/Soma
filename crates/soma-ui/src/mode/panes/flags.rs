bitflags::bitflags! {
    /// Mode descriptor policies matching tmux's `WINDOW_MODE_*` display and stacking flags.
    /// Display-panes uses all policies to draw its own status-free, scrollbar-free window preview.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WindowPanesFlags: u8 {
        /// Suppresses pane-border status lines while this mode is active.
        const HIDE_PANE_STATUS = 0x1;
        /// Prevents another mode from being stacked above this mode.
        const NO_STACK = 0x2;
        /// Uses the full window rather than the hosting pane's display area.
        const FILL_WINDOW = 0x4;
        /// Suppresses pane scrollbars while this mode is active.
        const HIDE_SCROLLBARS = 0x8;
    }
}

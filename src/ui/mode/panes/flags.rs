bitflags::bitflags! {
    /// Mode descriptor policies matching tmux's `WINDOW_MODE_*` display and stacking flags.
    /// Display-panes uses all policies to draw its own status-free, scrollbar-free window preview.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WindowPanesFlags: u8 {
        const HIDE_PANE_STATUS = 0x1;
        const NO_STACK = 0x2;
        const FILL_WINDOW = 0x4;
        const HIDE_SCROLLBARS = 0x8;
    }
}

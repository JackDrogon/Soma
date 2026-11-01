bitflags::bitflags! {
    /// System aspects affected by a committed option change, independent of reaction order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OptionEffects: u32 {
        /// Client theme colours and their terminal caches.
        const THEME_COLOURS = 1 << 0;
        /// Automatic names of windows with an active pane.
        const AUTOMATIC_RENAME = 1 << 1;
        /// Default pane cursor colour and style.
        const CURSOR_DEFAULTS = 1 << 2;
        /// Cells used to fill unused window space.
        const FILL_CELLS = 1 << 3;
        /// The current client key table.
        const KEY_TABLE = 1 << 4;
        /// User-defined terminal key sequences.
        const USER_KEYS = 1 << 5;
        /// Session status refresh timers.
        const STATUS_TIMERS = 1 << 6;
        /// Cached screen redraw scenes.
        const REDRAW_SCENES = 1 << 7;
        /// Window silence alerts.
        const SILENCE_ALERTS = 1 << 8;
        /// Pane style and theme caches selected by window styles.
        const PANE_STYLE = 1 << 9;
        /// Pane styles that may refer to user options.
        const USER_STYLE = 1 << 10;
        /// The default pane colour palette.
        const PANE_PALETTE = 1 << 11;
        /// Window scrollbar mode, side and pane layout.
        const SCROLLBAR_LAYOUT = 1 << 12;
        /// Visibility of existing pane scrollbars.
        const SCROLLBAR_VISIBILITY = 1 << 13;
        /// Pane scrollbar styles and the layout they occupy.
        const SCROLLBAR_STYLE = 1 << 14;
        /// Cached Unicode codepoint widths.
        const CODEPOINT_WIDTHS = 1 << 15;
        /// The parser input buffer limit.
        const INPUT_BUFFER_SIZE = 1 << 16;
        /// Session history limits.
        const HISTORY_LIMIT = 1 << 17;
        /// Emulator-owned global policies and resolved pane settings.
        const EMULATOR_SETTINGS = 1 << 18;
    }
}

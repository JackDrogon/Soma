/// Selects the reported terminal colour component when querying pane or client theme inputs.
/// This is a query selector, not a colour value or a light/dark theme decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourComponent {
    /// Selects the terminal-reported default text colour.
    Foreground,
    /// Selects the terminal-reported default background colour.
    Background,
}

/// Terminal-reported light/dark preference, matching tmux's `client_theme`
/// values. UNKNOWN precedes a report and permits inference from background
/// colour; resolved theme colours are stored separately on the client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientTheme(u32);
impl ClientTheme {
    /// No light/dark preference has been reported; background-colour inference may be used.
    pub const THEME_UNKNOWN: Self = Self(0);
    /// The terminal reports a light theme, matching tmux's `THEME_LIGHT` value.
    pub const THEME_LIGHT: Self = Self(1);
    /// The terminal reports a dark theme, matching tmux's `THEME_DARK` value.
    pub const THEME_DARK: Self = Self(2);
}

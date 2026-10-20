/// Selects the reported terminal colour component when querying pane or client theme inputs.
/// This is a query selector, not a colour value or a light/dark theme decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourComponent {
    Foreground,
    Background,
}

/// Terminal-reported light/dark preference, matching tmux's `client_theme`
/// values. UNKNOWN precedes a report and permits inference from background
/// colour; resolved theme colours are stored separately on the client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientTheme(u32);
impl ClientTheme {
    pub const THEME_UNKNOWN: Self = Self(0);
    pub const THEME_LIGHT: Self = Self(1);
    pub const THEME_DARK: Self = Self(2);
}

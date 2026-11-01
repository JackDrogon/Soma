use soma_kernel::model_key::{PaneKey, SessionKey, WindowKey};

/// The object whose option tree begins a lookup.
/// Stable identities replace tmux's parent-store pointers; pane parents are resolved from current membership.
/// Naming an owner does not pin it, so registry-backed owners must remain registered during use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptionOwner {
    /// Role-global server options, with no model owner or inherited parent.
    Global,
    /// Global session defaults inherited by individual sessions.
    GlobalSession,
    /// Global window defaults inherited by individual windows.
    GlobalWindow,
    /// Options set on a live session, inheriting global session defaults.
    Session(SessionKey),
    /// Options set on a live window, inheriting global window defaults.
    Window(WindowKey),
    /// Options set on a live pane, inheriting from its current window.
    Pane(PaneKey),
}

use crate::kernel::model_key::{PaneKey, SessionKey, WindowKey};

/// The object whose option tree begins a lookup.
/// Stable identities replace tmux's parent-store pointers; pane parents are resolved from current membership.
/// Naming an owner does not pin it, so registry-backed owners must remain registered during use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptionOwner {
    Global,
    GlobalSession,
    GlobalWindow,
    Session(SessionKey),
    Window(WindowKey),
    Pane(PaneKey),
}

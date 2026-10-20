use super::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey};

/// A registry owner queued for reclamation after the current dispatch returns.
/// Keys identify existing allocations without owning them; the driver resolves them at a turn boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeferredFree {
    Client(ClientKey),
    Pane(PaneKey),
    Session(SessionKey),
    WinLink(WinLinkKey),
}

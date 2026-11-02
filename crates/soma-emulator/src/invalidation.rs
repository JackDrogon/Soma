use soma_id::model_key::{SessionKey, WindowKey};

/// A presentation invalidation recorded by a domain step and applied outside store borrows.
/// Its position among other effects is significant; callers must not merge or reorder requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalidation {
    /// Damages borders for clients currently displaying the window (`server_redraw_window_borders()`).
    WindowBorders(WindowKey),
    /// Damages status for clients whose session contains the window.
    StatusWindow(WindowKey),
    /// Damages status for clients currently attached to the session.
    StatusSession(SessionKey),
    /// Redraws everything for clients currently displaying the window (`server_redraw_window()`).
    WindowRedraw(WindowKey),
}

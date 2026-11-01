use soma_kernel::cell::Cell;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::theme::ClientTheme;

use super::input::parser::input_request::InputRequestId;
use super::screen_write::writer_screen::WriterScreen;

/// Synchronous presentation queries at escape-sequence dispatch points.
/// Callers restore the writer and release store borrows before queries that may run formatting or output.
/// Client request links are committed synchronously so terminal replies retain their original order.
///
/// # Panics
/// Panics when a required pane, client, screen owner or linked request is missing or already borrowed.
pub trait PanePresentationQuery {
    // Presentation facts and exact-owner screen transfer.
    /// Retains the control foreground's precedence over inherited style.
    fn control_foreground(&self, pane: PaneKey) -> i32;
    /// Resolves live style only when the caller's fallback policy needs it.
    fn foreground(&self, pane: PaneKey) -> i32;
    /// Resolves live style with the pane screen restored.
    fn background(&self, pane: PaneKey) -> i32;
    /// Resolves live theme with the pane screen restored.
    fn theme(&self, pane: PaneKey) -> ClientTheme;
    /// The pane must be registered, with the writer released and no model borrow held.
    fn default_cell(&self, pane: PaneKey) -> Cell;
    /// Records a theme at the parser's existing commit point; flags and reply bytes stay with the caller.
    fn set_pane_last_theme(&self, pane: PaneKey, theme: ClientTheme);
    /// Retains the selected owner, not the current top, across release callbacks and unwind.
    fn take_visible_screen(&self, pane: PaneKey) -> WriterScreen<'_>;

    // Client requests, in parser queue order.
    /// Sends the caller's complete query bytes and returns the original dispatch result.
    fn send_query_bytes(&self, client: ClientKey, bytes: &[u8]) -> i32;
    /// Queries the clipboard through the selected terminal's capability.
    fn clipboard_query(&self, client: ClientKey) -> i32;
    /// Preserves attached-client eligibility and first-on-tie activity ordering.
    fn latest_input_client(&self, pane: PaneKey) -> Option<ClientKey>;
    /// Reads the current queue head without consuming it; missing clients have no request.
    fn first_input_request(&self, client: ClientKey) -> Option<InputRequestId>;
    /// Links only after the parser has committed the request's destination and terminator.
    fn link_input_request(&self, client: ClientKey, request: InputRequestId);
    /// Unlinks after removal from the parser queue, without terminal output.
    fn unlink_input_request(&self, client: ClientKey, request: InputRequestId);
}

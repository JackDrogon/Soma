/// Committed exit-message policy for a server-side client, matching
/// `struct client::exit_type`: return status/message, server shutdown, or session detach.
/// Requesting exit does not itself destroy the persistent session or its panes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClientExitType {
    #[default]
    Return,
    Shutdown,
    Detach,
}

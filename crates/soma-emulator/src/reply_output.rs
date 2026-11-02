use soma_id::model_key::PaneKey;

/// Delivers terminal replies to the program running in a pane.
///
/// Replies leave during parsing and also when requests complete, expire, are cancelled or are released,
/// so the parser writes them through this port at the moment they become due rather than returning them
/// in batch effects; the bytes then keep their order relative to every other reply and terminal output.
pub trait ReplyOutput {
    /// Enqueues the complete reply for the pane without reentering the parser; a pane that no longer
    /// has a program receives nothing.
    fn write_reply(&self, pane: PaneKey, bytes: &[u8]);
}

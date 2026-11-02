/// A pseudoterminal resource, including synchronous terminal controls.
pub enum Pty {}

/// A byte stream without terminal-specific controls.
pub enum Fd {}

/// Kinds whose resources support queued byte reads and writes.
pub trait ByteStream {}

/// Kinds whose stream may expose a borrowed descriptor for synchronous controls.
pub trait PtyControl: ByteStream {}

impl ByteStream for Pty {}
impl ByteStream for Fd {}
impl PtyControl for Pty {}

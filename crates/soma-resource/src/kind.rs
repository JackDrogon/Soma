/// A pseudoterminal resource, including synchronous terminal controls.
pub enum Pty {}

/// An attached terminal resource with synchronous terminal controls.
pub enum Tty {}

/// A byte stream without terminal-specific controls, supporting a socket's write half-close.
pub enum Fd {}

/// A connected Unix socket whose reads and writes may carry passed descriptors.
pub enum Socket {}

/// Kinds whose resources support queued byte reads and writes.
pub trait ByteStream {}

/// Kinds that permit a socket's write direction to be shut down independently.
pub trait WriteHalfClose: ByteStream {}

impl ByteStream for Pty {}
impl ByteStream for Tty {}
impl ByteStream for Fd {}
impl ByteStream for Socket {}
impl WriteHalfClose for Fd {}
impl WriteHalfClose for Socket {}

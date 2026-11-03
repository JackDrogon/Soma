/// A pseudoterminal resource, including synchronous terminal controls.
pub enum Pty {}

/// A byte stream without terminal-specific controls; it still lends its descriptor for generic ones, such as a
/// job's write half-close.
pub enum Fd {}

/// A connected Unix socket whose reads and writes may carry passed descriptors.
pub enum Socket {}

/// Kinds whose resources support queued byte reads and writes.
pub trait ByteStream {}

/// Kinds whose stream lends its descriptor for synchronous controls (terminal ioctls, socket half-close).
pub trait FdControl: ByteStream {}

impl ByteStream for Pty {}
impl ByteStream for Fd {}
impl ByteStream for Socket {}
impl FdControl for Pty {}
impl FdControl for Fd {}
impl FdControl for Socket {}

/// Transfer records and borrowed events delivered to command continuations.
pub mod client_file;
/// A local stream's descriptor and the tasks serving it.
pub mod client_file_io;
/// Role-owned transfers with short borrows and deferred completion delivery.
pub mod client_file_owners;
pub mod client_file_registry;
/// File admission, buffering and two-phase delivery outside registry borrows.
pub mod client_files;
mod file_protocol;
mod file_stream;
/// The client process's local file streams: peer-protocol handlers and their sessions' steps.
pub mod local_files;

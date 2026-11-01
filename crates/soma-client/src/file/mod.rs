/// Transfer records and borrowed events delivered to command continuations.
pub mod client_file;
mod client_file_io;
/// Role-owned transfers with short borrows and deferred completion delivery.
pub mod client_file_owners;
pub mod client_file_registry;
/// File admission, buffering and two-phase delivery outside registry borrows.
pub mod client_files;
/// Native file tasks and peer-protocol handlers for opening, transferring and closing streams.
pub mod file_operations;
mod file_protocol;
mod file_stream;
/// Ordered task events and bounded channels connecting file I/O to the role driver.
pub mod file_transport;

mod client_file;
mod client_file_io;
pub mod client_file_owners;
mod client_file_registry;
mod client_files;
mod file_operations;
mod file_protocol;
mod file_stream;
mod file_transport;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    pub use super::client_file_registry::test_hooks::remove_client_file;
    pub use super::client_files::test_hooks::{create_with_client, create_without_peer};
}

pub(crate) use client_file::ClientFile;
pub use client_file::ClientFileEvent;
pub use client_file_registry::ClientFileRegistry;
pub use client_file_registry::FileScope;
pub use client_files::{ClientFiles, FileAdmission, FileCompletionEvent, FileOutput};
pub use file_operations::{
    file_read_cancel, file_read_data, file_read_done, file_read_open, file_retry_pending_pushes,
    file_service_io, file_shutdown_begin, file_shutdown_completion_ready, file_write_close, file_write_data,
    file_write_done, file_write_open, file_write_ready, spawn_file_task,
};
pub use file_transport::{FileDriverEvent, FileEventReceiver, FileEventSender, file_event_channel};

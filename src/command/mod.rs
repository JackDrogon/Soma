pub(crate) mod buffer;
pub(crate) mod client;
mod command_borrow;
pub mod configuration;
pub(crate) mod display;
pub(crate) mod environment;
pub mod file_operations;
pub mod flow;
pub mod format_jobs;
pub mod interaction;
pub mod jobs;
pub mod key;
pub(crate) mod mode;
pub(crate) mod option;
pub mod pane;
pub mod pane_lifecycle;
pub(crate) mod prompt;
pub(crate) mod server;
pub(crate) mod session;
pub mod spawn;
pub(crate) mod window;

pub mod args;
pub mod parser;
pub mod queue;
pub mod table;
pub mod target;
pub(crate) mod wait;

pub use command_borrow::CommandBorrow;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

//! Client connection dispatch, corresponding to C `server_client_dispatch` and `server_client_dispatch_identify`.

mod dispatch;
mod identify;

pub use dispatch::dispatch;

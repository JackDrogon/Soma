pub mod break_out;
pub mod capture;
pub mod join;
pub mod kill;
pub mod list;
mod pane_input_request;
pub mod pipe;
pub mod resize;
pub mod respawn;
pub mod select;
pub mod send_keys;
pub mod split;
pub mod swap;

pub(crate) use pane_input_request::PaneInputRequest;
pub(in crate::command) use pane_input_request::on_file_input;

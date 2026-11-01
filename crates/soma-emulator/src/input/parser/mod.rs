//! One persistent tmux `input_ctx` parser and its ordered resource lifecycle.

pub(super) mod clipboard_requests;
pub(super) mod colour_requests;
pub(crate) mod input_cell;
mod input_modes;
pub mod input_parser;
/// Registration leases that explicitly retire parsers and their outstanding requests.
pub mod input_parser_handle;
/// Terminal-query kinds and parser-local identities for ordered replies.
pub mod input_request;
mod input_state;
pub(crate) mod input_terminator;
/// Pane and standalone-screen parsing entry points from tmux `input.c`.
pub mod pane;
/// Terminal-query answers, expiry and ordered reply delivery from tmux `input.c`.
pub mod reply_dispatch;
mod sequence;

/// The string buffer's first space, doubled as a string grows.
pub(super) const INPUT_BUF_START: usize = 32;

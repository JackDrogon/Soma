//! User input values: key codes, bit layout and ordered name tables from upstream `tmux.h` and `key-string.c`,
//! mouse reports and keys queued for dispatch.

pub mod key;
/// Carries decoded client keys and retained terminal bytes across queued dispatch.
pub mod key_event;
mod key_names;
/// Carries terminal mouse reports, resolved targets and shared button encodings.
pub mod mouse;

//! Shared key values, bit layout and ordered name tables from upstream `tmux.h` and `key-string.c`.

pub mod key;
mod key_names;

/// The largest `N` a `UserN` key name accepts (upstream `KEYC_NUSER`).
pub const KEYC_NUSER: u32 = 1000;

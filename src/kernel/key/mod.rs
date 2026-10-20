//! Shared key values, bit layout and ordered name tables from upstream `tmux.h` and `key-string.c`.

mod key;
mod key_names;

pub use key::{C0Control, Key, KeyModifiers, KeyType, MouseLocation};

/// The largest `N` a `UserN` key name accepts (upstream `KEYC_NUSER`).
pub const KEYC_NUSER: u32 = 1000;

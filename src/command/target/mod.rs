//! Target lookup and resolved identities from tmux `cmd-find.c`.

mod find_state;
pub mod options;
mod syntax;
mod target_finder;

pub use crate::kernel::target::{FindFlags, TargetKind};
pub use find_state::FindState;
pub(crate) use find_state::find_client;
pub(crate) use find_state::find_target_bytes;
pub(crate) use target_finder::TargetFinder;

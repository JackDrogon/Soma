//! Target lookup and resolved identities from tmux `cmd-find.c`.

pub mod find_state;
/// Option-store selection from command flags and resolved session, window or pane targets.
pub mod options;
mod syntax;
pub(crate) mod target_finder;

//! Command-context argument adapters and prepared commands from tmux `arguments.c`.

pub mod args;
/// Deferred command instantiation from argument blocks (`args_make_commands_*`) and its owner release.
pub mod prepared_command_state;

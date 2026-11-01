/// Conditional command execution from tmux `cmd-if-shell.c`.
pub mod if_shell;
/// Shell-command execution and deferred job completion from tmux `cmd-run-shell.c`.
pub mod run_shell;
/// Configuration-file reading and command admission from tmux `cmd-source-file.c`.
pub mod source_file;
/// Channel waiting, signalling and locking from tmux `cmd-wait-for.c`.
pub mod wait_for;

//! Work a command started that the queue, a client file transfer or a job finishes later,
//! and the stores that own it until then (tmux's `cmd_*_data` structures).

/// Deferred copy-pipe launches and the session pins held until launch or cancellation.
pub mod copy_job;
/// Client file-transfer continuations and their data, completion and write-progress delivery.
pub mod file_operation;
/// `if-shell` branches retained until their shell job decides which one runs.
pub mod if_shell;
/// Which command-domain state each running job belongs to.
pub mod job_owner;
/// Starting owned jobs and releasing their state after the job is destroyed.
pub mod jobs;
/// Client stdin streamed into a pane (`split-window -I`, `display-popup` input) until end of file.
pub mod pane_input;
/// Delayed `run-shell` requests and their retained command, client and target state.
pub mod run_shell;
pub mod run_shell_timer;
/// Sequential source-file reads, nesting limits and queued completion ownership.
pub mod source_file;

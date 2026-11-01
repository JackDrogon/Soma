/// Moves panes into new windows or floating layout positions from tmux `cmd-break-pane.c`.
pub mod break_out;
/// Captures pane contents and clears history from tmux `cmd-capture-pane.c`.
pub mod capture;
/// Joins or moves panes between windows from tmux `cmd-join-pane.c`.
pub mod join;
/// Destroys selected panes from tmux `cmd-kill-pane.c`.
pub mod kill;
/// Formats pane listings from tmux `cmd-list-panes.c`.
pub mod list;
/// Connects pane I/O to shell pipes from tmux `cmd-pipe-pane.c`.
pub mod pipe;
/// Changes pane geometry and zoom state from tmux `cmd-resize-pane.c`.
pub mod resize;
/// Restarts pane processes from tmux `cmd-respawn-pane.c`.
pub mod respawn;
/// Selects panes and updates their selection attributes from tmux `cmd-select-pane.c`.
pub mod select;
/// Sends keys, prefixes and mode commands from tmux `cmd-send-keys.c`.
pub mod send_keys;
/// Creates panes by splitting windows from tmux `cmd-split-window.c`.
pub mod split;
/// Exchanges pane positions from tmux `cmd-swap-pane.c`.
pub mod swap;

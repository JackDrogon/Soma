/// Border junction glyphs and cell styling shared by pane and box drawing.
pub mod border;
pub(super) mod collection;
/// Dirty rows and scrolling retained while synchronized output is active.
pub mod dirty_rows;
/// Owned post-update row snapshots that survive release of the source screen.
pub mod drawing_screen;
/// Byte and UTF-8 decoding rules for formatted screen-writer messages.
pub mod message_units;
/// Screen mutation and collected terminal emission from tmux `screen-write.c`.
pub mod screen_writer;
/// Synchronized-output completion and deadline handling for pane screens.
pub mod synchronized_output;
/// Exact target identities and drawing-context initialization for screen writers.
pub mod target;
pub mod writer_screen;

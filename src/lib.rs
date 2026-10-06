#![feature(portable_simd)]

mod error;
mod geometry;
mod runtime;

mod app;
mod command;
mod config;
mod control;
mod environment;
mod events;
mod format;
mod ipc;
mod mux;
mod platform;
mod process;
mod terminal;
mod ui;

/// Starts Soma using the process arguments and exit semantics of the `tmux` binary.
pub fn run() {
    app::tmux::main()
}

#![allow(clippy::missing_safety_doc)]
#![allow(dead_code)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]
#![allow(unsafe_op_in_unsafe_fn)]
#![allow(unused_assignments)]
#![allow(unused_mut)]
#![feature(c_variadic)]
#![feature(extern_types)]
#![feature(allocator_api)]

extern crate c2rust_bitfields;

mod runtime;

#[cfg(test)]
mod libc_abi_tests;

// Preserve C2Rust's discarded C expressions without weakening handwritten runtime.
#[warn(unused_must_use)]
mod app;
#[warn(unused_must_use)]
mod command;
#[warn(unused_must_use)]
mod config;
#[warn(unused_must_use)]
mod control;
#[warn(unused_must_use)]
mod environment;
#[warn(unused_must_use)]
mod events;
#[warn(unused_must_use)]
mod format;
#[warn(unused_must_use)]
mod ipc;
#[warn(unused_must_use)]
mod mux;
#[warn(unused_must_use)]
mod platform;
#[warn(unused_must_use)]
mod process;
#[warn(unused_must_use)]
mod terminal;
#[warn(unused_must_use)]
mod ui;

/// Starts Soma using the process arguments and exit semantics of the `tmux` binary.
pub fn run() {
    app::tmux::main()
}

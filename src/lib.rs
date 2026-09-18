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

#[macro_use]
extern crate c2rust_bitfields;

mod runtime;

#[cfg(test)]
mod layout_consistency_tests;
#[cfg(test)]
mod libc_abi_tests;
// Preserve C2Rust's discarded C expressions without weakening handwritten code.
#[warn(unused_must_use)]
#[path = "."]
mod src {
pub mod app;
pub mod mux;
pub mod config;
pub mod command;
pub mod control;
pub mod environment;
pub mod events;
pub mod format;
pub mod ipc;
pub mod platform;
pub mod process;
pub mod terminal;
pub mod ui;
} // mod src

/// Starts Soma using the process arguments and exit semantics of the `tmux` binary.
pub fn run() {
    src::app::tmux::main()
}

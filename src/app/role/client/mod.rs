#![allow(unsafe_code)]

mod client_role;
mod server_lock;

pub use client_role::client_main;
pub(crate) use client_role::{ClientRole, client_dispatch};
pub(crate) use server_lock::ServerLock;

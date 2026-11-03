pub(crate) mod client;
pub(crate) mod server;
mod server_turn;
mod signal;

#[cfg(feature = "usdt-probes")]
pub(crate) const ROLE_CLIENT: u8 = 1;
#[cfg(feature = "usdt-probes")]
pub(crate) const ROLE_SERVER: u8 = 2;

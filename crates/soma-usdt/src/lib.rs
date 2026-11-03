//! USDT probes for external tracers: scalar events only, never terminal or command payloads.
//! The `usdt-probes` feature enables the provider; ordinary builds contain no probes.

#[cfg(feature = "usdt-probes")]
pub mod trace;

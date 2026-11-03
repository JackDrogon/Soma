//! Lifetime witnesses for the native resource census.
//!
//! Counts follow values, not owner tables: a descriptor, reactor registration or
//! payload remains visible after the table that named it disappears.
//! Ordinary builds retain the empty, zero-sized twins without a diagnostic ledger.

pub mod descriptor;
mod descriptor_witness;
/// The diagnostic counts of live witnesses, read by probe-build tests and the resource census.
#[cfg(soma_internal_resource_probe)]
pub mod ledger;
#[cfg(soma_internal_resource_probe)]
mod lifetime;
/// Witnesses for bytes an owner still holds, with their backing storage.
pub mod payload;

/// Shared accounting of a channel's slots and queued payload, counted only in the diagnostic probe build.
pub mod ledger;
/// A slot reserved ahead of the message that will fill it.
pub mod owned_permit;
/// What a queued message adds to the payload census while it waits.
pub mod queued;
/// The exclusive consumer half.
pub mod receiver;
mod reservation;
pub mod sender;
mod slot;

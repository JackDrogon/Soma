//! Event subscribers and typed notification dispatch.
#![feature(gen_blocks)]

/// Role-owned subscriber storage, kept alive through nested event dispatch.
pub mod event_dispatch_state;
/// Role-owned monitor sets with lifetimes separate from event dispatch storage.
pub mod event_monitor_state;
pub mod event_registry;
/// Subscription registration and synchronous dispatch cursors for the server executor.
pub mod events;
/// Live state bundles for hook selection and monitor observation without a root reference.
pub mod events_borrow;
pub mod hooks;
pub mod monitor;
pub mod payload;
#[cfg(test)]
mod test_fixtures;

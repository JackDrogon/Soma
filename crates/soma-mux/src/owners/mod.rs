//! Owner tables whose entries outlive removal requests while uses are outstanding.

/// Generational owner storage retained by explicitly counted temporary pins.
pub mod pinned_owners;
mod use_count;
pub mod window_owners;

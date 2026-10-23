//! Owner tables whose entries outlive removal requests while uses are outstanding.

mod pinned_owners;
mod use_count;
mod window_owners;

pub use pinned_owners::{PinError, PinnedOwners};
pub use window_owners::{WindowOwners, WindowRemoveError, WindowUsage, WindowUseError};

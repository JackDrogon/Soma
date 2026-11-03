//! The composition root: process entry, client and server roles, their drivers and the role root `CoreState`.

// The fork tests' allocation trap and the allocation counters need the fork-aware allocator as this binary's allocator.
#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

pub(crate) mod connection;
pub(crate) mod role;

pub(crate) mod command_session;
pub(crate) mod control_probe;
pub(crate) mod control_session;
pub(crate) mod core;
pub(crate) mod core_owner;
pub(crate) mod driver;
pub(crate) mod file_session;
pub(crate) mod pane_session;
pub(crate) mod phases;
pub(crate) mod resource_census;
pub(crate) mod role_timers;
pub(crate) mod tty_session;

pub mod entry;
mod pane_ui;

mod driver_turns;

#[cfg(test)]
mod test_fixtures;

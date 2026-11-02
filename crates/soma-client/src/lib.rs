//! Server-side client sessions: connection identity, input state, queue admission and client file transfers.

#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Scoped file streams, native I/O and delivery of file-operation results.
pub mod file;
/// Client ranking snapshots for size, activity, creation time and byte names.
pub mod sort;

/// Server-side client records and terminal-output operations.
pub mod client;
/// Client title, theme and palette state updates without format expansion.
pub mod client_appearance;
/// Composition-root borrowing of client stores and lower-layer services.
pub mod client_borrow;
pub mod client_flags;
/// Client key-table references, activity timestamps and recent binding state.
pub mod client_keys;
/// Decoded identification updates and terminal installation for client connections.
pub mod client_messages;
/// Client keep-alive issuance and deferred reclamation after the last pin.
pub mod client_pins;
pub mod client_registry;
/// Client storage with ordered joint borrowing of model and client registries.
pub mod client_state;
pub mod client_targets;
pub mod client_timer;
/// Terminal event routing by client identity without retaining registry borrows.
pub mod client_tty_events;
/// Short-lived client access for execution, queue admission and lifecycle updates.
pub mod client_view;
/// Pending exit replies and detach modes sent when a client leaves.
pub mod exit_reply;
mod input;
/// Terminal-input conversion and packed mouse-key constants.
pub mod key_event;
/// Client registration and initial lifetime ownership.
pub mod lifecycle;
/// Command-queue admission that retains clients for accepted items.
pub mod queue_admission;
/// Client-layer fixtures with model stores and outbound-only transport support.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;

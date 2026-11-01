//! Terminal emulation: input decoding, grids, screens and the screen writer.

#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Captured screen facts, placement and routes for synchronous terminal drawing.
pub mod drawing_context;
/// Read-only drawing access shared by live screens and captured rows.
pub mod drawing_source;
/// Resolved global input policies maintained by configuration callers.
pub mod emulator_settings;
/// Role-local parser registration, dispatch leases and input buffer policy.
pub mod emulator_state;
pub mod grid;
pub mod hyperlinks;
pub mod input;
/// Scoped parser access to writer, process, buffer and presentation services.
pub mod input_borrow;
/// Ordered parse-time effects held until the writer finishes its batch.
pub mod input_effects;
/// Owned notification facts captured at terminal-input commit points.
pub mod input_notifications;
pub mod keys;
/// Pane identity, geometry and scrollbar policy sampled for a parse or write batch.
pub mod pane_facts;
/// Synchronous presentation queries and client-request links used during escape dispatch.
pub mod pane_presentation_query;
/// Generation-keyed storage for emulator-owned pane screen companions.
pub mod pane_screen_store;
pub mod pane_screens;
/// Inherited pane policies resolved outside the parser and screen writer.
pub mod pane_settings;
pub mod screen;
/// Synchronous terminal-output contracts, drawing commands and visibility spans.
pub mod screen_output;
pub mod screen_owner;
/// Shared character, width and hyperlink resources used to initialize screens.
pub mod screen_resources;
/// Screen mutation, write collection and synchronized-output handling from tmux `screen-write.c`.
pub mod screen_write;
/// Lazily created hyperlink registry for links embedded in parsed styles.
pub mod style_links;
/// Scoped writer access to screen storage, deadlines and sampled pane facts.
pub mod writer_borrow;
/// Writer-local target, synchronization and captured-row state retained across emissions.
pub mod writer_dispatch_state;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;

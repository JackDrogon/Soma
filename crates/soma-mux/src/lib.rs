//! The session, window, pane and layout model.

#![feature(gethostname)]

/// Alert eligibility, queued window activity and ordered notification data from tmux `alerts.c`.
pub mod alerts;
/// Describes registry owners whose reclamation waits until dispatch returns.
pub mod deferred_free;
/// Emulator settings resolved from global and inherited model options.
pub mod emulator_settings;
/// Child-process environments assembled from global and session values.
pub mod environment;
pub mod layout;
/// Non-owning snapshots of the user-marked session, window link and pane.
pub mod marked_target;
/// Generational model storage, public identity indexes and window ownership counts.
pub mod model_registry;
/// Live data bundles and ordered store borrowing for mux operations.
pub mod mux_borrow;
/// Ordered notices and invalidations handed to the server after model borrows end.
pub mod mux_effects;
/// Shared model registry, marked target and pending alert state.
pub mod mux_state;
pub mod mux_timer;
/// Live option views that resolve inheritance through model ownership.
pub mod options;
/// Owner tables whose entries outlive removal requests while uses are outstanding.
pub mod owners;
/// A pane's process and stream records viewed as a pair while borrowed with the model.
pub mod pane_companions;
/// Pane presentation facts sampled by the caller for model rules; never stored in the model.
pub mod pane_mode_facts;
/// Session owners, groups and window-link operations from tmux `session.c`.
pub mod session;
/// Session and pane ordering queries over live model snapshots.
pub mod sort;
/// Spawn policy flags and pinned input snapshots for deferred respawns.
pub mod spawn;
pub mod target_navigator;
/// Window and pane owners, geometry and lifecycle data from tmux `window.c`.
pub mod window;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;

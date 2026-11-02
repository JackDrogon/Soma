//! Server-wide application services: ACL, socket, queries, maintenance, option propagation and the use cases the
//! command, connection and driver layers call.
//!
//! This crate's own `buffer` module shares its name with `soma_buffer`, which is therefore named by its crate name.

#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Server access control for connecting users and their primary groups.
pub mod acl;
/// Ordered delivery of window alerts to sessions and clients.
pub mod alerts;
pub(crate) mod buffer;
/// Client title and theme updates using live options and expanded formats.
pub mod client_appearance;
/// Client flag changes and their control-output and protocol effects.
pub mod client_flags;
/// Client creation, UI initialization, and deferred resource release.
pub mod client_lifecycle;
/// Per-turn client maintenance and redraw, repeat, and exit deadlines.
pub mod client_loop;
/// Client disconnection cleanup with terminal barriers and retained-owner release.
pub mod client_loss;
/// Command output routing to stdout, control replies, or pane view mode.
pub mod client_print;
/// Server handling of client resize, exit, resume, and command-completion requests.
pub mod client_requests;
/// Client attachment changes, latest-client selection, and ordered notifications.
pub mod client_session;
/// Client terminal discovery, lifecycle, capability queries, and state restoration.
pub mod client_terminal;
pub mod custom_layout;
/// Temporary file retained until editor delivery or final storage reclamation.
pub mod editor_file;
pub mod event_dispatch;
pub mod hook_invocations;
pub(crate) mod input_effects;
/// Job requests and the environment, shell and home the server resolves for them before fork.
pub mod job_launch;
pub mod layout_fix;
/// Deadline-driven delivery of monitor changes to control clients and hooks.
pub mod monitor_reports;
/// Ordered execution of model notifications and invalidations produced by mux operations.
pub mod mux_effects;
/// Propagation of option changes to cached styles, terminal state, and redraws.
pub mod option_changes;
/// Pane registration and UI initialization before completing model creation.
pub mod pane_create;
/// Editor completion and transfer of edited bytes while retaining the backing file.
pub mod pane_editor;
/// Pane endpoint event handling for pipe output, control output, and input parsing.
pub mod pane_endpoint;
pub(crate) mod pane_focus;
/// Pane input parsing with ordered screen, resize, and notification effects.
pub mod pane_input;
/// Pane mode entry, reuse, reset, and resource-release orchestration.
pub mod pane_mode;
pub(crate) mod pane_presentation;
/// Pane prompt removal with reentrant cleanup and close notifications.
pub mod pane_prompt;
pub mod pane_selection;
/// Completion of pane-exit waits and continuation of their waiting queue items.
pub mod pane_wait;
pub mod queue_reports;
/// Server maintenance, shutdown, locking, and window or pane redraw operations.
pub mod server_actions;
/// Borrowed access to server services and stack-scoped input adapters.
pub mod server_borrow;
/// Queries mapping child-process identities to their owning panes.
pub mod server_children;
/// Server I/O access and admission of terminal and job tasks.
pub mod server_io;
/// Server queries over sessions and their attachment state.
pub mod server_sessions;
/// Listening-socket attachment state and permission updates.
pub mod server_socket;
/// Role-owned server state for ACLs, socket attachment, exit requests, and the server's timers.
pub mod server_state;
/// The server's timers: hourly tidy, deferred redraw, and pane resize delays.
pub mod server_timer;
/// Session-group membership changes and window-link synchronization.
pub mod session_groups;
pub mod session_lifecycle;
/// Session window-link attachment, removal, selection, and renumbering.
pub mod session_links;
/// Inactivity deadline handling that locks attached sessions.
pub mod session_lock;
pub(crate) mod terminal_input;
/// Client viewport offsets and panning based on visible window geometry.
pub mod terminal_viewport;
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
pub(crate) mod tty_lifecycle;
pub(crate) mod wait_events;
/// Release of wait-for registrations during wakeup, client loss, and server shutdown.
pub mod wait_release;
pub mod window_lifecycle;
pub mod window_menu;
/// Explicit and automatic window naming with ordered rename notifications.
pub mod window_name;
pub mod window_resizes;
pub mod window_zoom;

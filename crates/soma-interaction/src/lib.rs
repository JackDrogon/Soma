//! Client input controllers: key and mouse routing, window modes, prompts, pane spawning, and the owner
//! continuations they resume through the command queue.
//!
//! The module `prompt` shares its role with handler groups in `soma-handlers`; the handlers reach these
//! controllers by their crate path.

#![feature(random)]

#[cfg(test)]
mod test_allocator {
    use soma_test_harness::allocator;
    #[global_allocator]
    static ALLOCATOR: allocator::ForkAwareTestAllocator = allocator::ForkAwareTestAllocator;
}

/// Resumes owner continuations (key, mode, prompt) that a queued command item handed back to its owner.
pub mod continuations;
/// Client mouse drags: the installed terminal action, its update and release dispatch.
pub mod drag;
/// Routes client keys and mouse events through overlays, modes and bindings from tmux `server-client.c`.
pub mod key_dispatch;
/// Initializes window modes and dispatches their command-side input effects.
pub mod mode;
/// Delivers one key or mouse event to a pane's mode or application (tmux `window_pane_key`).
pub mod pane_input;
/// Status-line prompt input, confirmation and command-prompt acceptance.
pub mod prompt;
/// Window, pane and editor spawning with explicit request ownership and completion.
pub mod spawn;

/// Interaction-layer fixtures: the command fixture with this layer's owner continuations and prompt input bound.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;

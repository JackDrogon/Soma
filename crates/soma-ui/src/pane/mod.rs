/// One-shot editor completion data and cancellation shared with pane presentation state.
pub mod editor_completion;
pub mod pane_ui;
/// Pane-owned prompt installation, input dispatch and identity-checked cleanup.
pub mod prompt;
/// Live screen selection preferring an initialized mode over the pane's base screen.
pub mod visible_screen;

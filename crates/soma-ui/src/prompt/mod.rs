/// Owned prompt continuations and client routes interpreted at the command-input boundary.
pub mod continuation;
/// Role-owned command and search history storage with per-prompt navigation.
pub mod history;
/// History persistence and insertion with configuration supplied at each operation.
pub mod history_view;
/// Shared prompt lifetime and take-once continuation ownership during reentrant input.
pub mod identity;
/// Prompt creation values and inherited text and cursor appearance.
pub mod options;
/// Editable prompt state, key translation, completion and explicit release.
pub mod prompt;
/// Live formatter, history and pane inputs borrowed for prompt operations.
pub mod prompt_borrow;
/// Prompt drawing projections and measured output within a destination-screen area.
pub mod prompt_drawing;
/// Creation and mutable editing policies matching tmux's prompt flags.
pub mod prompt_flags;
/// Short owner-borrowed edits and continuation handoff for reentrant input delivery.
pub mod prompt_input;
/// Prompt-purpose values and their history and format names.
pub mod prompt_kind;
mod prompt_layout_data;
/// Command context and the prompt's one-shot close signal.
pub mod prompt_wait;

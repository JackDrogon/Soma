pub mod continuation;
pub mod history;
pub mod history_view;
mod identity;
pub mod options;
mod prompt;
mod prompt_borrow;
mod prompt_drawing;
mod prompt_flags;
pub mod prompt_input;
mod prompt_kind;
mod prompt_layout_data;

pub use continuation::PromptContinuation;
pub use identity::PromptIdentity;
pub(crate) use prompt::prompt_update_input;
pub use prompt::{Prompt, PromptKeyResult, PromptResult, prompt_mouse};
pub use prompt_borrow::PromptBorrow;
pub use prompt_drawing::PromptDrawContext;
pub(crate) use prompt_drawing::PromptDrawing;
pub use prompt_flags::PromptFlags;
pub use prompt_input::{PromptFire, PromptInput, PromptKeyAction};
pub use prompt_kind::PromptKind;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::history_view::test_hooks::add;
    pub use super::identity::test_hooks::continuation_mut;
    pub use super::prompt::test_hooks::{
        alive, fixture, handle_key, has_identity, identity, input_ready, insert, prepare_callback, set_flags,
    };
}

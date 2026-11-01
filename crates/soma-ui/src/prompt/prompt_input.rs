use std::rc::Rc;

use soma_kernel::key::key::Key;
use soma_kernel::style::Style;

use super::continuation::PromptContinuation;
use super::identity::PromptIdentity;
use super::prompt::{Prompt, PromptKeyResult, PromptResult};
use super::prompt_borrow::PromptBorrow;

/// Owned continuation separating a short edit from callback execution after its owner borrow ends.
pub enum PromptKeyAction {
    /// Completes key handling without input delivery or incremental follow-up.
    Finished(PromptKeyResult),
    /// Requests redraw and incremental delivery with the supplied search-action prefix byte.
    Changed(PromptKeyResult, u8),
    /// Transfers input out of the owner borrow together with its post-delivery rule.
    Callback(PromptFire, PromptCallbackAction),
}

/// Post-callback rule for key/numeric input, acceptance, single-character input or incremental navigation.
pub enum PromptCallbackAction {
    /// Delivers a key name, then closes the original prompt and consumes the key.
    Key,
    /// Delivers accumulated digits, then closes the prompt without consuming the terminating key.
    Numeric,
    /// Finishes acceptance or cancellation according to the input policy's close result.
    Done,
    /// Finishes single-character delivery, allowing incremental follow-up while the identity is live.
    Single,
    /// Reports incremental navigation unless the input policy closes the prompt.
    Move,
}

/// In-flight callback moved out of its prompt with owned input and the originating lifetime identity.
/// The adapter restores it only to that same live prompt, never to a replacement installed by reentry.
pub struct PromptFire {
    /// Original prompt lifetime used to prevent restoration into a replacement prompt.
    pub identity: Rc<PromptIdentity>,
    /// Exclusively held input policy, restored or released after delivery.
    pub continuation: PromptContinuation,
    /// Owned input bytes; `None` means cancellation, while an empty vector remains valid input.
    pub input: Option<Vec<u8>>,
    /// Editing outcome distinguishing acceptance, incremental changes and navigation for the input policy.
    pub key: PromptKeyResult,
}

/// Short access to an owner-visible prompt. Each access must finish before callbacks run.
/// The access closure may skip an absent owner/prompt, but must invoke an edit at most once per access.
pub struct PromptInput<'a, F> {
    input: PromptBorrow<'a>,
    access: F,
}

impl<'a, F: FnMut(&mut dyn FnMut(&mut Prompt))> PromptInput<'a, F> {
    /// Borrows live editing inputs and installs owner access; the root is used only by input callbacks.
    pub fn new(input: PromptBorrow<'a>, access: F) -> Self {
        Self {
            input,
            access,
        }
    }

    /// Executes one short edit through owner access, returning `None` if no prompt is made available.
    /// The access contract permits at most one invocation; invoking the one-shot edit again panics.
    fn edit<R>(&mut self, edit: impl FnOnce(&mut Prompt) -> R) -> Option<R> {
        let mut edit = Some(edit);
        let mut result = None;
        (self.access)(&mut |prompt| {
            result = Some(edit
                .take()
                .expect("prompt access runs once")(prompt));
        });
        result
    }

    /// Runs owned input outside the owner borrow and restores the callback only to its original live prompt.
    /// Port of `prompt_fire_callback()`; truncates input at NUL and reports closure or destruction.
    /// User code may remove or replace the prompt; a replacement never receives the in-flight callback.
    pub fn finish_input(
        &mut self,
        call: PromptFire,
        result: PromptResult,
    ) -> (bool, Option<PromptContinuation>) {
        let alive = call
            .identity
            .get();
        let released = call
            .identity
            .finish(call.continuation);
        if !alive {
            return (true, released);
        }
        let close = result == PromptResult::PROMPT_CLOSE;
        self.edit(|prompt| {
            if Rc::ptr_eq(prompt.alive(), &call.identity) {
                prompt.set_input_ready(true);
                if close {
                    prompt.set_closed(true);
                }
            }
        });
        (close, released)
    }

    /// Delivers the initial `=`-prefixed edit for an incremental prompt; other prompts do nothing.
    /// Port of `prompt_incremental_start()`; the input callback may reenter or destroy the owner.
    pub fn incremental_start(&mut self) -> Option<PromptFire> {
        self.incremental(b'=')
    }

    /// Applies a terminal-column click after computing layout outside the owner's prompt borrow.
    /// Returns not-handled outside the area or if the prompt is absent/replaced during format expansion.
    /// Mouse edits update completion/cursor state and `redraw`, but do not fire an input callback.
    pub fn mouse(&mut self, x: u32, area_x: u32, area_width: u32, redraw: &mut i32) -> PromptKeyResult {
        if x < area_x || x >= area_x + area_width {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        }
        let input = self.input;
        let Some((identity, data)) = self.edit(|prompt| {
            (
                prompt.identity(),
                prompt
                    .layout_data(input.widths())
                    .into_owned(),
            )
        }) else {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        };
        let mut style = Style::default();
        let (_, layout) = data.layout(
            input.widths(),
            |target| super::prompt::prompt_target_formats(input.formats(), target),
            area_x,
            area_width,
            &mut style,
        );
        self.edit(|prompt| {
            if prompt.has_identity(&identity) {
                prompt.apply_mouse(input, x, &layout, redraw)
            } else {
                PromptKeyResult::PROMPT_KEY_NOT_HANDLED
            }
        })
        .unwrap_or(PromptKeyResult::PROMPT_KEY_NOT_HANDLED)
    }

    /// Fires an incremental callback after releasing the edit borrow; absent/non-incremental prompts do nothing.
    pub fn incremental(&mut self, prefix: u8) -> Option<PromptFire> {
        self.edit(|prompt| prompt.incremental_callback(prefix))
            .flatten()
    }

    /// Completes `prompt_key()` dispatch across short edits and reentrant user callbacks.
    /// Returns not-handled for an absent prompt or numeric termination, and applies close/navigation rules
    /// only to the original identity. Text changes request redraw and may immediately deliver incremental input.
    pub fn handle_key(&mut self, key: Key, redraw: &mut i32) -> PromptKeyAction {
        // Step 1: prepare the edit under the short owner borrow, never across user callbacks.
        let input = self.input;
        let Some(action) = self.edit(|prompt| prompt.handle_key(input, key, redraw)) else {
            return PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
        };
        action
    }

    /// Applies the post-callback portion of `prompt_key()` after callback restoration or destruction.
    /// Single input still delivers its incremental call when the original prompt is live, even if closed.
    pub fn finish_callback(
        &mut self,
        action: PromptCallbackAction,
        alive: &Rc<PromptIdentity>,
        close: bool,
        redraw: &mut i32,
    ) -> PromptKeyResult {
        match action {
            PromptCallbackAction::Key | PromptCallbackAction::Numeric => {
                if alive.get() {
                    self.close_original(alive);
                }
                if matches!(action, PromptCallbackAction::Key) {
                    PromptKeyResult::PROMPT_KEY_CLOSE
                } else {
                    PromptKeyResult::PROMPT_KEY_NOT_HANDLED
                }
            }
            PromptCallbackAction::Move => {
                if close {
                    PromptKeyResult::PROMPT_KEY_CLOSE
                } else {
                    PromptKeyResult::PROMPT_KEY_MOVE
                }
            }
            PromptCallbackAction::Done | PromptCallbackAction::Single => {
                let result = if close {
                    PromptKeyResult::PROMPT_KEY_CLOSE
                } else {
                    PromptKeyResult::PROMPT_KEY_HANDLED
                };
                if !close {
                    *redraw = 1;
                }
                result
            }
        }
    }

    /// Marks only the callback's original prompt closed after key/numeric delivery.
    /// A replacement installed by reentry retains its own independent closure state.
    fn close_original(&mut self, alive: &Rc<PromptIdentity>) {
        self.edit(|prompt| {
            if Rc::ptr_eq(prompt.alive(), alive) {
                prompt.set_closed(true);
            }
        });
    }
}

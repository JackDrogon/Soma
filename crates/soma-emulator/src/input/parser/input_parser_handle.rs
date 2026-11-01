use std::cell::Cell;

use soma_deadline::deadline_owner::InputDeadlineOwner;

use super::input_parser::{InputDeadlineState, InputOwner, InputParser};
use crate::input_borrow::InputBorrow;
use crate::screen_write::synchronized_output::screen_write_stop_sync;

/// Keeps a role-owned parser registered until its pane or mode releases it.
/// The owner must explicitly release it before replacement or retirement; store-wide shutdown needs no release.
///
/// # Panics
/// Registration and release reject exhausted or invalid identities and release during active dispatch.
#[must_use = "the owner must explicitly release the parser registration"]
pub struct InputParserHandle {
    owner: InputDeadlineOwner,
}

impl InputParserHandle {
    /// Stable registry/deadline identity, valid until this registration is explicitly released.
    ///
    /// # Panics
    /// Does not panic.
    pub fn owner(&self) -> InputDeadlineOwner {
        self.owner
    }

    /// Port of `input_init()`: registers a ground-state parser, installs deadline identity,
    /// then resets its cell and collectors. The returned handle owns the registration lifetime.
    ///
    /// # Panics
    /// Panics if registration identity or deadline ordering is exhausted.
    pub fn new(input: InputBorrow<'_>, owner: InputOwner) -> Self {
        // Step 1: create the parser and allocate both deadline orders in the same registration.
        let parser = Box::new(InputParser::new(owner));
        let (owner, orders) = input
            .emulator()
            .register_input_context(
                parser,
                input
                    .writer()
                    .deadlines(),
            );
        // Step 2: install lifetime identity before resetting the sequence and its deadline.
        input
            .emulator()
            .with_input_parser(owner, |parser| {
                parser.set_deadline_state(Some(InputDeadlineState::new(
                    owner,
                    orders[0],
                    Cell::new(None),
                    orders[1],
                    Cell::new(None),
                )));
                parser.reset_sequence(input);
            })
            .expect("new input parser is registered");
        Self {
            owner,
        }
    }

    /// Port of `input_free()`: consumes this registration using the same owner's live resources.
    /// Retires deadlines and registry ownership before unlinking requests and ending synchronized output.
    /// Call only after releasing model, client and screen-store borrows; shutdown drops stores wholesale instead.
    ///
    /// # Panics
    /// Panics if this parser is being dispatched or its registration or linked requests are missing.
    /// A rejected dispatch-time release leaves the parser registered and its dispatch lease restores it.
    pub fn release(self, input: InputBorrow<'_>) {
        // Step 1: retire deadlines and take the parser, ending the registry borrow before external cleanup.
        let mut parser = input
            .emulator()
            .take_input_context(
                self.owner,
                input
                    .writer()
                    .deadlines(),
            );

        // Step 2: unlink every outstanding request before synchronized output can redraw.
        while let Some(id) = parser.first_request_id() {
            parser.remove_request(input, id);
        }

        // Step 3: end synchronized output, then drop the now-local parser allocation.
        if let Some(key) = parser.pane_key() {
            screen_write_stop_sync(input.writer(), key);
        }
        drop(parser);
    }
}

use soma_deadline::deadline_owner::InputDeadlineOwner;

use crate::input::parser::input_parser::InputParser;

/// Parsers owned by the role, temporarily moved out during dispatch.
#[derive(Default)]
pub(crate) struct InputContexts {
    active: Vec<DriverInputContext>,
}

/// One registered parser allocation and its stable deadline owner.
/// `None` means dispatch temporarily owns the parser; it must be restored before removal.
struct DriverInputContext {
    owner: InputDeadlineOwner,
    parser: Option<Box<InputParser>>,
}

impl InputContexts {
    /// Transfers a parser into the role registry; the caller supplies its unique deadline owner.
    pub(crate) fn register(&mut self, owner: InputDeadlineOwner, parser: Box<InputParser>) {
        self.active
            .push(DriverInputContext {
                owner,
                parser: Some(parser),
            });
    }

    /// Temporarily transfers a registered parser to dispatch, leaving its owner registered.
    /// Returns `None` for an unknown owner and panics if that parser is already taken.
    pub(crate) fn take(&mut self, owner: InputDeadlineOwner) -> Option<Box<InputParser>> {
        let context = self
            .active
            .iter_mut()
            .find(|context| context.owner == owner)?;
        Some(
            context
                .parser
                .take()
                .expect("input parser already borrowed"),
        )
    }

    /// Returns the taken parser after dispatch; its owner must still exist and its slot be empty.
    pub(crate) fn restore(&mut self, owner: InputDeadlineOwner, parser: Box<InputParser>) {
        let context = self
            .active
            .iter_mut()
            .find(|context| context.owner == owner)
            .expect("dispatched input parser is registered");
        debug_assert!(
            context
                .parser
                .is_none()
        );
        context.parser = Some(parser);
    }

    /// Unregisters an idle parser and transfers it to the caller for teardown.
    /// Returns `None` for an unknown owner; removal during dispatch is an invariant violation.
    pub(crate) fn remove(&mut self, owner: InputDeadlineOwner) -> Option<Box<InputParser>> {
        let index = self
            .active
            .iter()
            .position(|context| context.owner == owner)?;
        // A dispatch must finish before its stable parser allocation can be unregistered and freed.
        assert!(
            self.active[index]
                .parser
                .is_some(),
            "input parser already borrowed"
        );
        self.active
            .swap_remove(index)
            .parser
    }
}

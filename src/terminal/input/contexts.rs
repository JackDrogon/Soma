use super::{InputDeadlineOwner, InputParser};

/// Parsers owned by the role, temporarily moved out during dispatch.
#[derive(Default)]
pub(crate) struct InputContexts {
    active: Vec<DriverInputContext>,
}

struct DriverInputContext {
    owner: InputDeadlineOwner,
    parser: Option<Box<InputParser>>,
}

impl InputContexts {
    pub(crate) fn register(&mut self, owner: InputDeadlineOwner, parser: Box<InputParser>) {
        self.active
            .push(DriverInputContext {
                owner,
                parser: Some(parser),
            });
    }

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

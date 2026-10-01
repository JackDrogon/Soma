use super::{InputDeadlineOwner, InputParser, NonNull};
use std::cell::RefCell;
use std::rc::Rc;

/// Stable parser addresses registered with the role's input deadline driver.
#[derive(Default)]
pub(crate) struct InputContexts {
    active: Vec<DriverInputContext>,
}

struct DriverInputContext {
    owner: InputDeadlineOwner,
    context: Rc<RefCell<NonNull<InputParser>>>,
}

impl InputContexts {
    pub(crate) fn try_register(
        &mut self,
        owner: InputDeadlineOwner,
        context: NonNull<InputParser>,
    ) -> Result<(), crate::runtime::deadline::DeadlineRegistrationError> {
        self.active
            .try_reserve(1)
            .map_err(|_| crate::runtime::deadline::DeadlineRegistrationError::OutOfMemory)?;
        self.active
            .push(DriverInputContext {
                owner,
                context: Rc::new(RefCell::new(context)),
            });
        Ok(())
    }

    pub(crate) fn context(&self, owner: InputDeadlineOwner) -> Option<Rc<RefCell<NonNull<InputParser>>>> {
        self.active
            .iter()
            .find(|context| context.owner == owner)
            .map(|context| Rc::clone(&context.context))
    }

    pub(crate) fn remove(&mut self, owner: InputDeadlineOwner) -> bool {
        let Some(index) = self
            .active
            .iter()
            .position(|context| context.owner == owner)
        else {
            return false;
        };
        // A dispatch must finish before its stable parser allocation can be unregistered and freed.
        assert!(
            self.active[index]
                .context
                .try_borrow_mut()
                .is_ok(),
            "input parser already borrowed"
        );
        self.active
            .swap_remove(index);
        true
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.active
            .len()
    }
}

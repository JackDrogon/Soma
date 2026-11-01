use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_owner::ScreenOwner;

use super::mode_state_screen::{ModeStateScreen, mode_state};

/// Shared, type-erased mode storage with typed screen transfer operations.
/// Clones share one `RefCell` value; readers require an available screen, and writers
/// temporarily own that screen without retaining a mutable state borrow.
#[derive(Clone)]
pub struct ModeState {
    screen_owner: ScreenOwner,
    supports_command: bool,
}

impl ModeState {
    /// Owns a typed mode state and builds matching erased projections, returning a shared typed handle.
    pub(crate) fn new<T: ModeStateScreen + 'static>(value: T, supports_command: bool) -> (Self, Rc<RefCell<T>>) {
        let state = Rc::new(RefCell::new(value));
        let value: Rc<dyn Any> = state.clone();
        (
            Self {
                screen_owner: ScreenOwner::new(
                    value,
                    |value, read| {
                        mode_state::<T>(value)
                            .borrow()
                            .read_screen(read)
                    },
                    T::take_screen,
                    T::restore_screen,
                ),
                supports_command,
            },
            state,
        )
    }

    /// Reads the visible screen once while retaining a shared state borrow.
    /// The screen must not be leased out, and `read` must not mutate the same mode state.
    pub fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        self.screen_owner
            .with_screen(read)
    }

    /// Leases the screen for exclusive mutation and restores it on return or unwind.
    /// The closure holds no state borrow, but must not reenter a path that accesses this leased screen.
    pub(crate) fn with_screen_mut<R>(&self, write: impl FnOnce(&mut Screen) -> R) -> R {
        self.screen_owner
            .with_screen_mut(write)
    }

    /// Borrows this mode's exact screen owner, independent of later changes to the mode stack.
    pub(crate) fn screen_owner(&self) -> &ScreenOwner {
        &self.screen_owner
    }

    /// Clones the typed shared state handle, panicking if `T` differs from the installed type.
    pub(crate) fn state<T: 'static>(&self) -> Rc<RefCell<T>> {
        let value = self
            .screen_owner
            .value();
        match value
            .clone()
            .downcast::<RefCell<T>>()
        {
            Ok(state) => state,
            Err(_) => panic!("wrong mode state"),
        }
    }

    /// Whether initialization enabled command dispatch for this shared state.
    pub fn supports_command(&self) -> bool {
        self.supports_command
    }
}

/// Constructs erased mode storage with a typed handle for fixture-driven state access.
#[cfg(test)]
pub mod test_hooks {
    use super::{ModeState, ModeStateScreen, Rc, RefCell};

    /// Owns typed mode state with its screen projection and shared typed handle.
    pub fn new<T: ModeStateScreen + 'static>(value: T, supports_command: bool) -> (ModeState, Rc<RefCell<T>>) {
        ModeState::new(value, supports_command)
    }
}

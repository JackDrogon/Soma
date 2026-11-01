use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use soma_emulator::screen::screen::Screen;

/// Transfers the visible screen without retaining a mode-state borrow during writing.
/// Implementors own an optional screen slot: it is empty only while the writer owns
/// the screen, and shared projection must invoke its reader exactly once.
pub trait ModeStateScreen: Sized + 'static {
    /// Projects the available screen under a shared state borrow, invoking `read` once.
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R;
    /// Grants exclusive access to the owned slot for a synchronous transfer or restoration.
    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R;

    /// Downcasts matching state and empties its screen slot; panics if the screen is already leased.
    fn take_screen(value: &Rc<dyn Any>) -> Box<Screen> {
        let state = mode_state::<Self>(value.as_ref());
        state
            .borrow_mut()
            .with_screen_slot(|screen| {
                screen
                    .take()
                    .expect("mode screen is with its writer")
            })
    }

    /// Downcasts matching state and restores the writer's screen into its empty slot.
    fn restore_screen(value: &Rc<dyn Any>, screen: Box<Screen>) {
        let state = mode_state::<Self>(value.as_ref());
        state
            .borrow_mut()
            .with_screen_slot(|slot| {
                debug_assert!(slot.is_none(), "mode screen was not taken by its writer");
                *slot = Some(screen);
            });
    }
}

/// Recovers the typed cell expected by its erased projection, panicking on a mismatched type.
pub(super) fn mode_state<T: 'static>(value: &dyn Any) -> &RefCell<T> {
    value
        .downcast_ref()
        .expect("wrong mode state screen type")
}

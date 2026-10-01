use super::*;

type ScreenLender = fn(&dyn Any, &mut dyn FnMut(&Screen));
type ScreenLenderMut = fn(&dyn Any, &mut dyn FnMut(&mut Screen));

pub struct ModeState {
    pub(super) value: Rc<dyn Any>,
    lend: ScreenLender,
    lend_mut: ScreenLenderMut,
    supports_command: bool,
}

impl ModeState {
    pub(super) fn new<T: ModeStateScreen + 'static>(value: T, supports_command: bool) -> (Self, Rc<RefCell<T>>) {
        let state = Rc::new(RefCell::new(value));
        let value: Rc<dyn Any> = state.clone();
        (
            Self {
                value,
                lend: |value, read| {
                    mode_state::<T>(value)
                        .borrow()
                        .lend_screen(read)
                },
                lend_mut: |value, write| {
                    mode_state::<T>(value)
                        .borrow_mut()
                        .lend_screen_mut(write)
                },
                supports_command,
            },
            state,
        )
    }

    pub(super) fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        let mut read = Some(read);
        let mut result = None;
        (self.lend)(
            self.value
                .as_ref(),
            &mut |screen| {
                result = Some(read
                    .take()
                    .expect("mode screen reader runs once")(screen));
            },
        );
        result.expect("mode screen was not lent")
    }

    pub(super) fn with_screen_mut<R>(&self, write: impl FnOnce(&mut Screen) -> R) -> R {
        let mut write = Some(write);
        let mut result = None;
        (self.lend_mut)(
            self.value
                .as_ref(),
            &mut |screen| {
                result = Some(write
                    .take()
                    .expect("mode screen writer runs once")(screen));
            },
        );
        result.expect("mode screen was not lent")
    }

    pub fn supports_command(&self) -> bool {
        self.supports_command
    }
}

/// Lends the visible screen exactly once, keeping its owner borrowed for the callback.
pub(crate) trait ModeStateScreen {
    fn lend_screen(&self, read: &mut dyn FnMut(&Screen));
    fn lend_screen_mut(&mut self, write: &mut dyn FnMut(&mut Screen));
}

fn mode_state<T: 'static>(value: &dyn Any) -> &RefCell<T> {
    value
        .downcast_ref::<RefCell<T>>()
        .expect("wrong mode state screen type")
}

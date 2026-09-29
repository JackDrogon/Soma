use super::*;

pub struct ModeState {
    pub(super) value: Rc<dyn Any>,
    screen: fn(&Rc<dyn Any>) -> NonNull<Screen>,
    supports_command: bool,
}

impl ModeState {
    pub(super) fn new<T: ModeStateScreen + 'static>(value: T, supports_command: bool) -> (Self, Rc<RefCell<T>>) {
        let state = Rc::new(RefCell::new(value));
        let value: Rc<dyn Any> = state.clone();
        (
            Self {
                value,
                screen: mode_state_screen::<T>,
                supports_command,
            },
            state,
        )
    }

    pub(super) fn screen(&self) -> *mut Screen {
        (self.screen)(&self.value).as_ptr()
    }

    pub fn supports_command(&self) -> bool {
        self.supports_command
    }
}

/// Projects a mode payload to the screen shown while its entry is initialized.
pub(crate) trait ModeStateScreen {
    fn mode_screen(&mut self) -> NonNull<Screen>;
}

fn mode_state_screen<T: ModeStateScreen + 'static>(value: &Rc<dyn Any>) -> NonNull<Screen> {
    let state = value
        .as_ref()
        .downcast_ref::<RefCell<T>>()
        .expect("wrong mode state screen type");
    let mut state = state.borrow_mut();
    state.mode_screen()
}

use super::*;

type ScreenReader = fn(&dyn Any, &mut dyn FnMut(&Screen));

#[derive(Clone)]
pub struct ModeState {
    value: Rc<dyn Any>,
    read: ScreenReader,
    take: fn(&Rc<dyn Any>) -> Box<Screen>,
    restore: fn(&Rc<dyn Any>, Box<Screen>),
    supports_command: bool,
}

impl ModeState {
    pub(super) fn new<T: ModeStateScreen + 'static>(value: T, supports_command: bool) -> (Self, Rc<RefCell<T>>) {
        let state = Rc::new(RefCell::new(value));
        let value: Rc<dyn Any> = state.clone();
        (
            Self {
                value,
                read: |value, read| {
                    mode_state::<T>(value)
                        .borrow()
                        .read_screen(read)
                },
                take: T::take_screen,
                restore: T::restore_screen,
                supports_command,
            },
            state,
        )
    }

    pub(super) fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        let mut read = Some(read);
        let mut result = None;
        (self.read)(
            self.value
                .as_ref(),
            &mut |screen| {
                result = Some(read
                    .take()
                    .expect("mode screen reader runs once")(screen));
            },
        );
        result.expect("mode screen was not read")
    }

    pub(super) fn with_screen_mut<R>(&self, write: impl FnOnce(&mut Screen) -> R) -> R {
        let mut lease = ModeScreen {
            owner: self,
            screen: Some(self.take_screen()),
        };
        write(
            lease
                .screen
                .as_deref_mut()
                .expect("mode screen is with its writer"),
        )
    }

    pub(crate) fn take_screen(&self) -> Box<Screen> {
        (self.take)(&self.value)
    }

    pub(crate) fn restore_screen(&self, screen: Box<Screen>) {
        (self.restore)(&self.value, screen);
    }

    pub(super) fn state<T: 'static>(&self) -> Rc<RefCell<T>> {
        match self
            .value
            .clone()
            .downcast::<RefCell<T>>()
        {
            Ok(state) => state,
            Err(_) => panic!("wrong mode state"),
        }
    }

    pub fn supports_command(&self) -> bool {
        self.supports_command
    }
}

/// Transfers the visible screen without retaining a mode-state borrow during writing.
pub(crate) trait ModeStateScreen: Sized + 'static {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R;
    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R;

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

fn mode_state<T: 'static>(value: &dyn Any) -> &RefCell<T> {
    value
        .downcast_ref()
        .expect("wrong mode state screen type")
}

// Restores the screen even if a non-reentrant reader or mutation unwinds.
struct ModeScreen<'a> {
    owner: &'a ModeState,
    screen: Option<Box<Screen>>,
}

impl Drop for ModeScreen<'_> {
    fn drop(&mut self) {
        self.owner
            .restore_screen(
                self.screen
                    .take()
                    .expect("mode screen lease owns its screen"),
            );
    }
}

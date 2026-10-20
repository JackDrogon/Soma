//! Erased screen ownership retained across exclusive writes and release callbacks.

use std::any::Any;
use std::rc::Rc;

use crate::emulator::screen::Screen;

/// Erased screen projection that invokes the reader exactly once under a shared state borrow.
type ScreenReader = fn(&dyn Any, &mut dyn FnMut(&Screen));

/// Shared, type-erased screen owner with matching read, take and restore operations.
/// Clones retain the same owner; writers transfer its screen without retaining a state borrow.
#[derive(Clone)]
pub struct ScreenOwner {
    value: Rc<dyn Any>,
    read: ScreenReader,
    take: fn(&Rc<dyn Any>) -> Box<Screen>,
    restore: fn(&Rc<dyn Any>, Box<Screen>),
}

/// Exclusive screen lease that restores its owner's slot even when mutation unwinds.
struct ScreenLease<'a> {
    owner: &'a ScreenOwner,
    screen: Option<Box<Screen>>,
}

impl Drop for ScreenLease<'_> {
    /// Returns the still-owned screen before the lease storage is reclaimed.
    fn drop(&mut self) {
        self.owner
            .restore_screen(
                self.screen
                    .take()
                    .expect("mode screen lease owns its screen"),
            );
    }
}

impl ScreenOwner {
    /// Retains an existing erased owner and its matching, synchronous screen projections.
    /// `read` must invoke its visitor exactly once; `take` and `restore` transfer the same screen slot.
    pub fn new(
        value: Rc<dyn Any>,
        read: ScreenReader,
        take: fn(&Rc<dyn Any>) -> Box<Screen>,
        restore: fn(&Rc<dyn Any>, Box<Screen>),
    ) -> Self {
        Self {
            value,
            read,
            take,
            restore,
        }
    }

    /// Borrows the existing erased value for its defining domain's typed access.
    pub fn value(&self) -> &Rc<dyn Any> {
        &self.value
    }

    /// Reads the visible screen once while retaining a shared state borrow.
    /// The screen must not be leased out, and `read` must not mutate the same state.
    pub fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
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

    /// Leases the screen for exclusive mutation and restores it on return or unwind.
    /// The closure holds no state borrow, but must not reenter a path that accesses this leased screen.
    pub fn with_screen_mut<R>(&self, write: impl FnOnce(&mut Screen) -> R) -> R {
        let mut lease = ScreenLease {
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

    /// Transfers the available screen to a writer, which must restore it before further screen access.
    pub fn take_screen(&self) -> Box<Screen> {
        (self.take)(&self.value)
    }

    /// Returns a previously transferred screen to this owner's empty slot.
    pub(crate) fn restore_screen(&self, screen: Box<Screen>) {
        (self.restore)(&self.value, screen);
    }
}

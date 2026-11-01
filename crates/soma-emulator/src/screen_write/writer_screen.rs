//! Exclusive screen ownership at writer emission boundaries.
//!
//! The release set is closed over writer, TTY dispatch and flush: registry and option reads/writes;
//! deadline queries, arm/disarm; visible ranges and scrollbar checks/redraw; pane style expansion;
//! initialization/redraw callbacks and prepared TTY dispatch (including set_client); layout repair,
//! resize and border redraw; and synchronized-output stop. Capture screen facts before releasing.
//! A moved screen is absent from its pane between these boundaries. Drop must run outside a registry borrow.

use std::ops::{Deref, DerefMut};

use soma_kernel::model_key::PaneKey;

use crate::pane_screen_store::PaneScreenStore;
use crate::screen::screen::Screen;
use crate::screen_owner::ScreenOwner;

/// Exclusive screen access borrowed from a caller or temporarily moved from a pane/mode owner.
/// A moved screen is present only outside release callbacks; restoration and drop return it once.
pub enum WriterScreen<'a> {
    /// A caller-borrowed screen that remains outside pane and mode storage.
    Owned(&'a mut Screen),
    /// A pane's base screen temporarily removed from its registry slot.
    Moved {
        /// Screen storage to which release boundaries and drop return the base screen.
        store: &'a PaneScreenStore,
        /// Exact pane generation whose base-screen slot was taken.
        pane: PaneKey,
        /// Held base screen, or `None` while it is restored for a release callback.
        screen: Option<Box<Screen>>,
    },
    /// A mode screen temporarily removed from its retained exact owner.
    Mode {
        /// Original mode-screen owner, independent of which mode is currently visible.
        owner: ScreenOwner,
        /// Held mode screen, or `None` while it is restored for a release callback.
        screen: Option<Box<Screen>>,
    },
}

impl WriterScreen<'_> {
    /// Makes the current screen visible to reentrant readers without lending the writer to the callback.
    pub fn released<R>(&mut self, run: impl FnOnce() -> R) -> R {
        self.restore();
        let result = run();
        if let Self::Moved {
            store,
            pane,
            screen,
        } = self
        {
            *screen = Some(store.take_base(*pane));
        } else if let Self::Mode {
            owner,
            screen,
        } = self
        {
            *screen = Some(owner.take_screen());
        }
        result
    }

    /// Return ownership exactly once, including when unwinding through an emission boundary.
    pub(super) fn restore(&mut self) {
        if let Self::Moved {
            store,
            pane,
            screen,
        } = self
            && let Some(screen) = screen.take()
        {
            store.restore_base(*pane, screen);
        } else if let Self::Mode {
            owner,
            screen,
        } = self
            && let Some(screen) = screen.take()
        {
            owner.restore_screen(screen);
        }
    }
}

impl<'a> From<&'a mut Screen> for WriterScreen<'a> {
    fn from(screen: &'a mut Screen) -> Self {
        Self::Owned(screen)
    }
}

impl Deref for WriterScreen<'_> {
    type Target = Screen;

    /// Borrows the screen while the writer holds it; access during a release callback is invalid.
    fn deref(&self) -> &Screen {
        match self {
            Self::Owned(screen) => screen,
            Self::Moved {
                screen,
                ..
            }
            | Self::Mode {
                screen,
                ..
            } => screen
                .as_deref()
                .expect("writer screen is released"),
        }
    }
}

impl DerefMut for WriterScreen<'_> {
    /// Mutably borrows the held screen, never a screen temporarily restored for a release callback.
    fn deref_mut(&mut self) -> &mut Screen {
        match self {
            Self::Owned(screen) => screen,
            Self::Moved {
                screen,
                ..
            }
            | Self::Mode {
                screen,
                ..
            } => screen
                .as_deref_mut()
                .expect("writer screen is released"),
        }
    }
}

impl Drop for WriterScreen<'_> {
    fn drop(&mut self) {
        self.restore();
    }
}

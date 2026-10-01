use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use super::Screen;

/// A copy-owned screen, shared read-only while pane output re-enters mode formats.
#[derive(Default)]
pub(super) struct CopyBacking(Rc<Screen>);

impl CopyBacking {
    /// Retains the same screen across a render without borrowing mode state.
    pub(super) fn snapshot(&self) -> Rc<Screen> {
        Rc::clone(&self.0)
    }
}

impl Deref for CopyBacking {
    type Target = Screen;

    fn deref(&self) -> &Screen {
        &self.0
    }
}

impl DerefMut for CopyBacking {
    fn deref_mut(&mut self) -> &mut Screen {
        // Resize, refresh and parser writes cannot run inside a pane render callback.
        Rc::get_mut(&mut self.0).expect("copy backing mutation overlaps pane rendering")
    }
}

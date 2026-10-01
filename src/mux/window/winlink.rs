#![allow(unsafe_code)]

use super::*;

/// One session's indexed reference to a window.
pub struct WinLink {
    pub idx: i32,
    pub(crate) model: ModelHandle,
    pub(crate) key: Option<WinLinkKey>,
    pub(crate) session: SessionKey,
    pub(crate) window_key: Option<WindowKey>,
    pub flags: i32,
}

impl WinLink {
    /// Returns the stored window key without checking whether it still resolves.
    #[inline]
    pub(crate) fn window_key(&self) -> Option<WindowKey> {
        self.window_key
    }

    /// Returns the window currently linked by this winlink.
    #[inline]
    pub fn window(&self) -> *mut Window {
        let Some(key) = self.window_key() else {
            return ptr::null_mut();
        };
        // SAFETY: a registered winlink's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            self.model
                .state()
                .with_registry(|registry| match registry.window(key) {
                    Some(window) => ptr::from_ref(window).cast_mut(),
                    None => ptr::null_mut(),
                })
        }
    }

    /// Returns the stored owning-session key without checking whether it still resolves.
    #[inline]
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        Some(self.session)
    }

    pub(super) fn push_to_stack(&mut self, stack: &mut WinLinkStack) {
        self.remove_from_stack(stack);
        stack.insert(
            0,
            self.key
                .expect("registered winlink has no key"),
        );
        self.flags |= WINLINK_VISITED;
    }

    pub(super) fn remove_from_stack(&mut self, stack: &mut WinLinkStack) {
        if self.flags & WINLINK_VISITED == 0 {
            return;
        }
        let index = stack
            .iter()
            .position(|&key| Some(key) == self.key)
            .expect("visited link belongs to stack");
        stack.remove(index);
        self.flags &= !WINLINK_VISITED;
    }
}

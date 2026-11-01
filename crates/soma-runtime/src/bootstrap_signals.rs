//! Signal-mask handoff across the pre-runtime client/server daemon forks.
//!
//! Only a copyable signal mask is kept before fork. In particular, the server
//! must restore this original mask, not the already-blocked mask observed by
//! its runtime startup.

use std::io;

use nix::sys::signal::{SigSet, SigmaskHow};

/// The calling thread's signal mask before bootstrap blocks signals across daemon forks.
///
/// This copyable snapshot owns no runtime resource and does not restore the mask on drop;
/// bootstrap and exec paths must explicitly apply the saved mask at their handoff boundary.
///
/// # Examples
///
/// ```
/// use nix::sys::signal::SigSet;
/// use soma_runtime::bootstrap_signals::BootstrapSignals;
///
/// let before = SigSet::thread_get_mask().unwrap();
/// let signals = BootstrapSignals::block().unwrap();
/// let retained = signals;
/// signals
///     .restore()
///     .unwrap();
/// assert_eq!(retained.original(), before);
/// assert_eq!(SigSet::thread_get_mask().unwrap(), before);
/// ```
#[derive(Clone, Copy)]
pub struct BootstrapSignals {
    original: SigSet,
}

impl BootstrapSignals {
    /// Block all blockable signals on this thread and save its previous mask.
    ///
    /// Call before the bootstrap fork so descendants inherit the same saved mask.
    /// Failure to change the thread mask is returned as an OS I/O error.
    ///
    /// # Examples
    ///
    /// ```
    /// use nix::sys::signal::{SigSet, Signal};
    /// use soma_runtime::bootstrap_signals::BootstrapSignals;
    ///
    /// let signals = BootstrapSignals::block().unwrap();
    /// let blocked = SigSet::thread_get_mask().unwrap();
    /// signals
    ///     .restore()
    ///     .unwrap();
    /// assert!(blocked.contains(Signal::SIGTERM));
    /// assert!(blocked.contains(Signal::SIGUSR1));
    /// assert!(!blocked.contains(Signal::SIGKILL));
    /// ```
    pub fn block() -> io::Result<Self> {
        let original = SigSet::all()
            .thread_swap_mask(SigmaskHow::SIG_BLOCK)
            .map_err(io::Error::from)?;
        Ok(Self {
            original,
        })
    }

    /// Copies the pre-bootstrap thread mask for descendant exec preparation, without applying it.
    ///
    /// # Examples
    ///
    /// ```
    /// use nix::sys::signal::SigSet;
    /// use soma_runtime::bootstrap_signals::BootstrapSignals;
    ///
    /// let before = SigSet::thread_get_mask().unwrap();
    /// let signals = BootstrapSignals::block().unwrap();
    /// let blocked = SigSet::thread_get_mask().unwrap();
    /// let original = signals.original();
    /// let after_copy = SigSet::thread_get_mask().unwrap();
    /// signals
    ///     .restore()
    ///     .unwrap();
    /// assert_eq!(original, before);
    /// assert_eq!(after_copy, blocked);
    /// ```
    pub fn original(&self) -> SigSet {
        self.original
    }

    /// Restore this thread's pre-bootstrap mask, propagating an OS mask-setting error.
    /// Consuming this snapshot does not invalidate copies retained for a child exec path.
    ///
    /// # Examples
    ///
    /// ```
    /// use nix::sys::signal::SigSet;
    /// use soma_runtime::bootstrap_signals::BootstrapSignals;
    ///
    /// let before = SigSet::thread_get_mask().unwrap();
    /// let outer = BootstrapSignals::block().unwrap();
    /// let blocked = SigSet::thread_get_mask().unwrap();
    /// let inner = BootstrapSignals::block().unwrap();
    /// inner
    ///     .restore()
    ///     .unwrap();
    /// let after_inner = SigSet::thread_get_mask().unwrap();
    /// outer
    ///     .restore()
    ///     .unwrap();
    /// assert_eq!(after_inner, blocked);
    /// assert_eq!(SigSet::thread_get_mask().unwrap(), before);
    /// ```
    pub fn restore(self) -> io::Result<()> {
        self.original
            .thread_set_mask()
            .map_err(io::Error::from)
    }
}

#[cfg(test)]
mod tests {
    use nix::sys::signal::Signal;

    use super::*;

    mod mask_handoff {
        use super::*;

        /// Empty, selectively blocked and fully blocked inherited thread masks.
        fn inherited_masks() -> [SigSet; 3] {
            let mut selective = SigSet::empty();
            selective.add(Signal::SIGUSR1);
            selective.add(Signal::SIGTERM);
            [SigSet::empty(), selective, SigSet::all()]
        }

        /// Given an inherited mask, when bootstrap blocks and restores, then every original bit survives.
        #[test]
        fn restores_the_inherited_mask() {
            use std::thread;
            thread::spawn(|| {
                for inherited in inherited_masks() {
                    // Given
                    inherited
                        .thread_set_mask()
                        .unwrap();
                    let expected = SigSet::thread_get_mask().unwrap();

                    // When
                    let signals = BootstrapSignals::block().unwrap();
                    let blocked = SigSet::thread_get_mask().unwrap();

                    // Then
                    for signal in [Signal::SIGINT, Signal::SIGUSR2, Signal::SIGTERM, Signal::SIGCHLD] {
                        assert!(blocked.contains(signal), "bootstrap left {signal:?} unblocked");
                    }
                    assert_eq!(signals.original(), expected, "bootstrap saved the blocked mask");
                    signals
                        .restore()
                        .unwrap();
                    assert_eq!(SigSet::thread_get_mask().unwrap(), expected, "inherited mask changed");
                }
            })
            .join()
            .unwrap();
        }
    }
}

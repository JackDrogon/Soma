//! Signal-mask handoff across the pre-runtime client/server daemon forks.
//!
//! Only a copyable signal mask is kept before fork. In particular, the server
//! must restore this original mask, not the already-blocked mask observed by
//! its runtime startup.

use std::io;

use nix::sys::signal::{SigSet, SigmaskHow};

#[derive(Clone, Copy)]
pub(crate) struct BootstrapSignals {
    original: SigSet,
}

impl BootstrapSignals {
    pub(crate) fn block() -> io::Result<Self> {
        let original = SigSet::all()
            .thread_swap_mask(SigmaskHow::SIG_BLOCK)
            .map_err(io::Error::from)?;
        Ok(Self {
            original,
        })
    }

    pub(crate) fn original(&self) -> SigSet {
        self.original
    }

    pub(crate) fn restore(self) -> io::Result<()> {
        self.original
            .thread_set_mask()
            .map_err(io::Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::ExecSignalState;
    use nix::sys::signal::Signal;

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
            std::thread::spawn(|| {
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

        /// Given a blocked bootstrap, when its saved mask is handed to exec, then exec restores the inherited mask.
        #[test]
        fn exec_receives_the_mask_from_before_bootstrap() {
            std::thread::spawn(|| {
                for inherited in inherited_masks() {
                    // Given
                    inherited
                        .thread_set_mask()
                        .unwrap();
                    let expected = SigSet::thread_get_mask().unwrap();
                    let bootstrap = BootstrapSignals::block().unwrap();

                    // When
                    let signals = ExecSignalState::prepare(bootstrap.original());
                    signals.restore_mask();

                    // Then
                    assert_eq!(SigSet::thread_get_mask().unwrap(), expected, "exec received the blocked mask");
                    bootstrap
                        .restore()
                        .unwrap();
                }
            })
            .join()
            .unwrap();
        }
    }
}

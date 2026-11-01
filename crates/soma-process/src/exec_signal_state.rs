use nix::sys::signal;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow};

use super::process::{
    PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, reset_signal_dispositions,
};

/// Prebuilt default dispositions and the caller's saved signal mask for child exec.
/// Fork branches restore the mask explicitly; this copyable state has no restoring Drop.
#[derive(Clone, Copy)]
pub struct ExecSignalState {
    old_mask: SigSet,
    default_action: SigAction,
}

impl ExecSignalState {
    /// Prepares default signal actions in the parent without changing dispositions or masks.
    /// `old_mask` is the spawning thread's mask to restore before exec.
    pub(crate) fn prepare(old_mask: SigSet) -> Self {
        Self {
            old_mask,
            default_action: SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty()),
        }
    }

    /// Blocks signals in the spawning thread; both fork branches restore the
    /// saved mask explicitly, so the child never runs a restoring destructor.
    pub fn block_all() -> Self {
        let mut old_mask = SigSet::empty();
        let _ = signal::sigprocmask(SigmaskHow::SIG_BLOCK, Some(&SigSet::all()), Some(&mut old_mask));
        Self::prepare(old_mask)
    }

    /// Resets the two process signal groups in their bootstrap order before child exec.
    /// Uses the parent-prepared default action without allocating or restoring the mask.
    pub(crate) fn reset_dispositions(&self) {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &self.default_action);
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &self.default_action);
    }

    /// Restores the saved mask in the calling fork branch, ignoring OS errors as during bootstrap.
    pub fn restore_mask(&self) {
        let _ = signal::sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.old_mask), None);
    }
}

#[cfg(test)]
mod tests {
    use nix::sys::signal::Signal;
    use soma_runtime::bootstrap_signals::BootstrapSignals;

    use super::*;

    /// Empty, selectively blocked and fully blocked inherited thread masks.
    fn inherited_masks() -> [SigSet; 3] {
        let mut selective = SigSet::empty();
        selective.add(Signal::SIGUSR1);
        selective.add(Signal::SIGTERM);
        [SigSet::empty(), selective, SigSet::all()]
    }

    /// Given a blocked bootstrap, when its saved mask is handed to exec, then exec restores the inherited mask.
    #[test]
    fn exec_receives_the_mask_from_before_bootstrap() {
        use std::thread;
        thread::spawn(|| {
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

/// Admission and close-barrier phases of one control client, advanced by its owning server turn.
/// `CloseUnopened` allows descriptors to retire even when admission has not run yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::control) enum ControlLifecycle {
    #[default]
    OpenPending,
    Active,
    CloseRequested,
    Closing,
    CloseUnopened,
}

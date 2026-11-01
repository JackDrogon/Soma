//! OSC 9;4 progress indicator values shared by screens and terminal output.

/// A screen's current progress indicator, copied to client output as a value.
/// Mirrors tmux's `struct screen` progress-bar member; indeterminate updates retain the last amount.
#[derive(Copy, Clone)]
pub struct ProgressBar {
    /// OSC 9;4 display state controlling visibility, status and indeterminate animation.
    pub state: ProgressBarState,
    /// Last nonnegative amount accepted by `screen_set_progress_bar()`, not clamped here.
    pub progress: i32,
}

/// One defined OSC 9;4 indicator state (tmux `enum progress_bar_state`).
/// The private number stays in 0..=4; parsing rejects unknown states rather than coercing them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressBarState(u32);
impl ProgressBarState {
    /// OSC 9;4 state 0 removes the progress indicator.
    pub const PROGRESS_BAR_HIDDEN: Self = Self(0);
    /// OSC 9;4 state 1 shows normal progress using the last accepted amount.
    pub const PROGRESS_BAR_NORMAL: Self = Self(1);
    /// OSC 9;4 state 2 marks the displayed progress as an error.
    pub const PROGRESS_BAR_ERROR: Self = Self(2);
    /// OSC 9;4 state 3 shows activity without a determinate amount.
    pub const PROGRESS_BAR_INDETERMINATE: Self = Self(3);
    /// OSC 9;4 state 4 marks the displayed progress as paused.
    pub const PROGRESS_BAR_PAUSED: Self = Self(4);

    /// The OSC 9;4 state parameter passed to the terminal's progress capability.
    pub fn osc_parameter(self) -> i32 {
        self.0 as i32
    }
}

impl TryFrom<u32> for ProgressBarState {
    /// The unrecognized OSC state number, preserved for the caller's error handling.
    type Error = u32;

    /// Accepts only defined OSC 9;4 states, returning an unknown number unchanged.
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        if value > Self::PROGRESS_BAR_PAUSED.0 {
            return Err(value);
        }
        Ok(Self(value))
    }
}

#[cfg(test)]
mod tests {
    use super::ProgressBarState;

    /// Given OSC progress states, when encoded, then the terminal parameter keeps the fixed state numbers.
    #[test]
    fn state_numbers_match_osc_9_4() {
        for (number, state) in [
            ProgressBarState::PROGRESS_BAR_HIDDEN,
            ProgressBarState::PROGRESS_BAR_NORMAL,
            ProgressBarState::PROGRESS_BAR_ERROR,
            ProgressBarState::PROGRESS_BAR_INDETERMINATE,
            ProgressBarState::PROGRESS_BAR_PAUSED,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(state.osc_parameter(), number as i32);
            assert_eq!(ProgressBarState::try_from(number as u32), Ok(state));
        }
        for unknown in [5, 9, 255, u32::MAX] {
            assert_eq!(ProgressBarState::try_from(unknown), Err(unknown));
        }
    }
}

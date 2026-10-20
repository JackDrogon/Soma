use super::copy_jump::CopyJump;

/// The next placement in the middle/top/bottom recenter cycle for one backing row.
/// Mirrors the `recentre_state` enum in `struct window_copy_mode_data`; changing rows resets the cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyRecentreState {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// The granularity used to extend a cursor-linked selection from its saved anchor.
/// Mirrors the `selflag` enum in `struct window_copy_mode_data`; word selection also needs separators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopySelectionUnit {
    #[default]
    Char,
    Word,
    Line,
}

/// The active edge of a whole-line selection, or no whole-line selection.
/// Mirrors the `lineflag` enum in `struct window_copy_mode_data` and controls endpoint swaps on vertical moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyLineSelection {
    #[default]
    None,
    LeftRight,
    RightLeft,
}

/// Which absolute selection endpoint follows the copy cursor, independently of mouse-button state.
/// Mirrors the `cursordrag` enum in `struct window_copy_mode_data`; `None` leaves both endpoints fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyCursorDrag {
    #[default]
    None,
    EndSelection,
    StartSelection,
}

/// A visible row placement for cursor positioning, distinct from the remembered recenter cycle.
/// Values refer to the current display height, not absolute backing-grid rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyRecentreTarget {
    Middle,
    Top,
    Bottom,
}

/// The saved search or character-jump kind used to decide whether repetition is available.
/// Mirrors tmux's `WINDOW_COPY_*` search/jump kinds; `Off` is the initial state without an operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopySearchOrJump {
    #[default]
    Off,
    SearchUp,
    SearchDown,
    JumpForward,
    JumpBackward,
    JumpToForward,
    JumpToBackward,
}

impl From<CopyJump> for CopySearchOrJump {
    /// Preserve the jump direction and stopping rule in the mode's saved operation kind.
    fn from(jump: CopyJump) -> Self {
        match jump {
            CopyJump::Forward => Self::JumpForward,
            CopyJump::Backward => Self::JumpBackward,
            CopyJump::ToForward => Self::JumpToForward,
            CopyJump::ToBackward => Self::JumpToBackward,
        }
    }
}

/// The direction in which a saved search scans absolute backing-grid positions.
/// This is a value-only search policy, separate from the operation kind and viewport scroll direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchDirection {
    Forward,
    Backward,
}

/// The configured line-number interpretation for copy-mode rendering and goto-line.
/// Mirrors `enum window_copy_line_numbers`; numeric order matches the `copy-mode-line-numbers` option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyLineNumberMode {
    Off,
    /// Distance between the visible row and the history offset, using tmux's default numbering.
    Default,
    /// One-based row number in the complete backing grid.
    Absolute,
    /// Distance from the cursor's visible row.
    Relative,
    /// Absolute numbering on the cursor row and relative numbering elsewhere.
    Hybrid,
}

/// The mode-local override layered over the window's line-number option.
/// Mirrors `window_copy_mode_data.line_numbers`: disabled, configured, or forced on with default fallback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyLineNumberOverride {
    #[default]
    Off,
    Configured,
    Forced,
}

#[cfg(test)]
mod tests {
    use super::super::copy_selection::CopyRelativePosition;
    use super::*;

    #[test]
    fn value_types_preserve_defaults_and_numeric_order() {
        assert_eq!(CopyRecentreState::default(), CopyRecentreState::Top);
        assert_eq!(CopySelectionUnit::default(), CopySelectionUnit::Char);
        assert_eq!(CopyLineSelection::default(), CopyLineSelection::None);
        assert_eq!(CopyCursorDrag::default(), CopyCursorDrag::None);
        assert_eq!(CopySearchOrJump::default(), CopySearchOrJump::Off);
        assert_eq!(CopyLineNumberOverride::default(), CopyLineNumberOverride::Off);

        assert_eq!(
            [CopyRecentreState::Top as u32, CopyRecentreState::Middle as u32, CopyRecentreState::Bottom as u32],
            [0, 1, 2]
        );
        assert_eq!(
            [CopySelectionUnit::Char as u32, CopySelectionUnit::Word as u32, CopySelectionUnit::Line as u32],
            [0, 1, 2]
        );
        assert_eq!(
            [
                CopyLineSelection::None as u32,
                CopyLineSelection::LeftRight as u32,
                CopyLineSelection::RightLeft as u32
            ],
            [0, 1, 2]
        );
        assert_eq!(
            [
                CopyCursorDrag::None as u32,
                CopyCursorDrag::EndSelection as u32,
                CopyCursorDrag::StartSelection as u32
            ],
            [0, 1, 2]
        );
        assert_eq!(
            [
                CopyRecentreTarget::Middle as u32,
                CopyRecentreTarget::Top as u32,
                CopyRecentreTarget::Bottom as u32
            ],
            [0, 1, 2]
        );
        assert_eq!(
            [
                CopySearchOrJump::Off as u32,
                CopySearchOrJump::SearchUp as u32,
                CopySearchOrJump::SearchDown as u32,
                CopySearchOrJump::JumpForward as u32,
                CopySearchOrJump::JumpBackward as u32,
                CopySearchOrJump::JumpToForward as u32,
                CopySearchOrJump::JumpToBackward as u32
            ],
            [0, 1, 2, 3, 4, 5, 6]
        );
        assert_eq!(
            [
                CopyRelativePosition::Above as u32,
                CopyRelativePosition::OnScreen as u32,
                CopyRelativePosition::Below as u32
            ],
            [0, 1, 2]
        );
        assert_eq!(
            [
                CopyLineNumberMode::Off as u32,
                CopyLineNumberMode::Default as u32,
                CopyLineNumberMode::Absolute as u32,
                CopyLineNumberMode::Relative as u32,
                CopyLineNumberMode::Hybrid as u32
            ],
            [0, 1, 2, 3, 4]
        );
    }
}

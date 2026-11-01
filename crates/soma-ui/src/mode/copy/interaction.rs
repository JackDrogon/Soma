use super::copy_jump::CopyJump;

/// The next placement in the middle/top/bottom recenter cycle for one backing row.
/// Mirrors the `recentre_state` enum in `struct window_copy_mode_data`; changing rows resets the cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyRecentreState {
    /// The next recenter places the current backing row at the top of the viewport.
    #[default]
    Top,
    /// The next recenter places the current backing row halfway down the viewport.
    Middle,
    /// The next recenter places the current backing row at the bottom of the viewport.
    Bottom,
}

/// The granularity used to extend a cursor-linked selection from its saved anchor.
/// Mirrors the `selflag` enum in `struct window_copy_mode_data`; word selection also needs separators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopySelectionUnit {
    /// Extends selection by individual characters without expanding to word or line boundaries.
    #[default]
    Char,
    /// Expands selection to word boundaries using the saved separator set.
    Word,
    /// Expands selection to whole logical lines, including wrapped continuations.
    Line,
}

/// The active edge of a whole-line selection, or no whole-line selection.
/// Mirrors the `lineflag` enum in `struct window_copy_mode_data` and controls endpoint swaps on vertical moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyLineSelection {
    /// No whole-line orientation constrains the cursor column.
    #[default]
    None,
    /// The cursor follows the ending edge of a forward selection at the line's right boundary.
    LeftRight,
    /// The cursor follows the starting edge of a backward selection at column zero.
    RightLeft,
}

/// Which absolute selection endpoint follows the copy cursor, independently of mouse-button state.
/// Mirrors the `cursordrag` enum in `struct window_copy_mode_data`; `None` leaves both endpoints fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyCursorDrag {
    /// Both selection endpoints remain fixed when the cursor moves.
    #[default]
    None,
    /// The second stored endpoint is synchronized to the cursor.
    EndSelection,
    /// The first stored endpoint is synchronized to the cursor.
    StartSelection,
}

/// A visible row placement for cursor positioning, distinct from the remembered recenter cycle.
/// Values refer to the current display height, not absolute backing-grid rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyRecentreTarget {
    /// Uses the row halfway between the first and last visible rows.
    Middle,
    /// Uses the first visible row.
    Top,
    /// Uses the last visible row.
    Bottom,
}

/// The saved search or character-jump kind used to decide whether repetition is available.
/// Mirrors tmux's `WINDOW_COPY_*` search/jump kinds; `Off` is the initial state without an operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopySearchOrJump {
    /// No search or character jump has been saved for repetition.
    #[default]
    Off,
    /// The saved text search runs toward earlier backing-grid positions.
    SearchUp,
    /// The saved text search runs toward later backing-grid positions.
    SearchDown,
    /// The saved character jump scans forward and lands on its match.
    JumpForward,
    /// The saved character jump scans backward and lands on its match.
    JumpBackward,
    /// The saved character jump scans forward and stops before its match.
    JumpToForward,
    /// The saved character jump scans backward and stops after its match.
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
    /// Scans increasing columns and then later rows in the backing grid.
    Forward,
    /// Scans decreasing columns and then earlier rows in the backing grid.
    Backward,
}

/// The configured line-number interpretation for copy-mode rendering and goto-line.
/// Mirrors `enum window_copy_line_numbers`; numeric order matches the `copy-mode-line-numbers` option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyLineNumberMode {
    /// Omits line numbers and their gutter from the copy display.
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
    /// Disables the gutter without consulting the window option.
    #[default]
    Off,
    /// Uses the window's configured numbering mode, including its disabled setting.
    Configured,
    /// Uses the configured mode, falling back to default numbering when the option is disabled.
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

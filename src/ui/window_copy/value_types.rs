#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyRecentreState {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopySelectionUnit {
    #[default]
    Char,
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyLineSelection {
    #[default]
    None,
    LeftRight,
    RightLeft,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyCursorDrag {
    #[default]
    None,
    EndSelection,
    StartSelection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyCommandAction {
    Nothing,
    Move,
    Redraw,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyRecentreTarget {
    Middle,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CopySearchOrJump {
    #[default]
    Off,
    SearchUp,
    SearchDown,
    JumpForward,
    JumpBackward,
    JumpToForward,
    JumpToBackward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SearchDirection {
    Forward,
    Backward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyRelativePosition {
    Above,
    OnScreen,
    Below,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyLineNumberMode {
    Off,
    Default,
    Absolute,
    Relative,
    Hybrid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CopyLineNumberOverride {
    #[default]
    Off,
    Configured,
    Forced,
}

#[cfg(test)]
mod tests {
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
                CopyCommandAction::Nothing as u32,
                CopyCommandAction::Move as u32,
                CopyCommandAction::Redraw as u32,
                CopyCommandAction::Cancel as u32
            ],
            [0, 1, 2, 3]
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

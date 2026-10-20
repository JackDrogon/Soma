//! Configuration choices shared by option definitions and their interpreters.

/// The key table copy mode uses (the `mode-keys` option), which decides whether
/// a selection covers the cell under the cursor. Mirrors tmux's `MODEKEY_*` choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeKeys {
    Emacs,
    Vi,
}

impl From<i32> for ModeKeys {
    /// tmux's `MODEKEY_*` value: 0 is emacs and anything else behaves as vi,
    /// as the C selection checks only compare against `MODEKEY_EMACS`.
    fn from(value: i32) -> Self {
        Self::from(i64::from(value))
    }
}

impl From<i64> for ModeKeys {
    /// Reads the stored `mode-keys` choice without narrowing through a C integer.
    fn from(value: i64) -> Self {
        if value == 0 { Self::Emacs } else { Self::Vi }
    }
}

/// Session option policy selecting which winlinks may notify on an alert.
/// Mirrors tmux's `ALERT_*` values; it does not retain the link or session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertAction {
    Off,
    Any,
    Current,
    Other,
}

impl From<i64> for AlertAction {
    /// Decodes the stored option number; unknown values disable the action.
    fn from(value: i64) -> Self {
        match value {
            1 => Self::Any,
            2 => Self::Current,
            3 => Self::Other,
            _ => Self::Off,
        }
    }
}

/// Client presentation policy for an enabled alert: bell, status message, or both.
/// Mirrors tmux's `VISUAL_*` choices without owning any output state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualAlert {
    Off,
    On,
    Both,
}

impl From<i64> for VisualAlert {
    /// Decodes the stored visual option; values other than off or both select a message.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Off,
            2 => Self::Both,
            _ => Self::On,
        }
    }
}

/// Interpretation of the `window-size` option during client-size selection.
/// Mirrors `WINDOW_SIZE_*`; it is a copied policy, not ownership of client geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSizePolicy {
    Largest = 0,
    Smallest = 1,
    Manual = 2,
    Latest = 3,
}

impl From<i64> for WindowSizePolicy {
    /// Decodes the option number, treating unrecognized values as smallest-client policy.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Largest,
            2 => Self::Manual,
            3 => Self::Latest,
            _ => Self::Smallest,
        }
    }
}

pub const BORDER_COLOUR_INDICATOR: i32 = 1;

/// Whether applications may enable extended key reporting, or must retain mode one after reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtendedKeys {
    Off,
    On,
    Always,
}

impl From<i64> for ExtendedKeys {
    /// Decodes a schema-validated `extended-keys` choice.
    ///
    /// # Panics
    /// Panics if the number is outside the option's choice range.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::On,
            2 => Self::Always,
            _ => unreachable!("invalid extended-keys choice"),
        }
    }
}

/// Wire encoding of modified keys requested by an application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtendedKeysFormat {
    CsiU,
    Xterm,
}

impl From<i64> for ExtendedKeysFormat {
    /// Decodes a schema-validated `extended-keys-format` choice.
    ///
    /// # Panics
    /// Panics if the number is outside the option's choice range.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::CsiU,
            1 => Self::Xterm,
            _ => unreachable!("invalid extended-keys-format choice"),
        }
    }
}

/// Source of clipboard replies and whether terminal replies also create paste buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetClipboard {
    Off,
    Buffer,
    Request,
    Both,
}

impl From<i64> for GetClipboard {
    /// Decodes a schema-validated `get-clipboard` choice.
    ///
    /// # Panics
    /// Panics if the number is outside the option's choice range.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::Buffer,
            2 => Self::Request,
            3 => Self::Both,
            _ => unreachable!("invalid get-clipboard choice"),
        }
    }
}

/// Clipboard write policy: disabled, outer-terminal writes only, or application writes too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetClipboard {
    Off,
    External,
    On,
}

impl From<i64> for SetClipboard {
    /// Decodes a schema-validated `set-clipboard` choice.
    ///
    /// # Panics
    /// Panics if the number is outside the option's choice range.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::External,
            2 => Self::On,
            _ => unreachable!("invalid set-clipboard choice"),
        }
    }
}

/// DCS passthrough policy, including output to terminals where the pane is not visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowPassthrough {
    Off,
    On,
    All,
}

impl From<i64> for AllowPassthrough {
    /// Decodes a schema-validated `allow-passthrough` choice.
    ///
    /// # Panics
    /// Panics if the number is outside the option's choice range.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::On,
            2 => Self::All,
            _ => unreachable!("invalid allow-passthrough choice"),
        }
    }
}

/// Configured DECSCUSR cursor shape and blinking policy, distinct from an application's override.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorStyleChoice {
    Default,
    BlinkingBlock,
    Block,
    BlinkingUnderline,
    Underline,
    BlinkingBar,
    Bar,
}

impl From<i64> for CursorStyleChoice {
    /// Decodes a schema-validated `cursor-style` choice.
    ///
    /// # Panics
    /// Panics if the number is outside the option's choice range.
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Default,
            1 => Self::BlinkingBlock,
            2 => Self::Block,
            3 => Self::BlinkingUnderline,
            4 => Self::Underline,
            5 => Self::BlinkingBar,
            6 => Self::Bar,
            _ => unreachable!("invalid cursor-style choice"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ModeKeys, VisualAlert};

    #[test]
    fn mode_keys_follow_the_c_values() {
        assert_eq!(ModeKeys::from(0), ModeKeys::Emacs);
        assert_eq!(ModeKeys::from(1), ModeKeys::Vi);
    }

    mod action_choices {
        use super::VisualAlert;

        /// Given stored visual choices, when decoded, then off, on and both retain their option numbers.
        #[test]
        fn visual_choices_keep_the_option_mapping() {
            // When / Then
            for (number, expected) in [(0, VisualAlert::Off), (1, VisualAlert::On), (2, VisualAlert::Both)] {
                assert_eq!(VisualAlert::from(number), expected);
                assert_eq!(expected as i64, number);
            }
        }
    }
}

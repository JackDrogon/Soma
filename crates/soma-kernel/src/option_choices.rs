//! Configuration choices shared by option definitions and their interpreters.

/// The key table copy mode uses (the `mode-keys` option), which decides whether
/// a selection covers the cell under the cursor. Mirrors tmux's `MODEKEY_*` choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeKeys {
    /// Uses Emacs bindings and excludes the cursor cell from a forward selection.
    Emacs,
    /// Uses vi bindings and includes the cursor cell in a forward selection.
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
    /// Suppresses the alert action for every window link.
    Off,
    /// Allows the alert action for any window linked to the session.
    Any,
    /// Allows the alert action only for the session's current window.
    Current,
    /// Allows the alert action only for windows other than the session's current window.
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
    /// Rings the terminal bell without displaying a status message.
    Off,
    /// Displays a status message instead of ringing the terminal bell.
    On,
    /// Rings the terminal bell and displays a status message.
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
    /// Chooses the largest eligible client dimensions.
    Largest = 0,
    /// Chooses the smallest eligible client dimensions.
    Smallest = 1,
    /// Keeps the explicitly configured window dimensions instead of following clients.
    Manual = 2,
    /// Follows the most recently active eligible client.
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

/// The `pane-border-indicators` choice that marks the active pane with colour rather than arrows.
pub const BORDER_COLOUR_INDICATOR: i32 = 1;

/// Whether applications may enable extended key reporting, or must retain mode one after reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtendedKeys {
    /// Ignores application requests to enable extended key reporting.
    Off,
    /// Enables extended key reporting only when an application requests it.
    On,
    /// Keeps extended key mode one enabled even after an application resets it.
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
    /// Encodes modified keys as CSI codepoint and modifier parameters ending in `u`.
    CsiU,
    /// Encodes modified keys using xterm's CSI 27 form ending in `~`.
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
    /// Does not answer application clipboard queries.
    Off,
    /// Answers queries from the top paste buffer without asking the outer terminal.
    Buffer,
    /// Forwards queries to the outer terminal without storing its replies as paste buffers.
    Request,
    /// Forwards queries to the outer terminal and stores its replies as paste buffers.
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
    /// Disables writes to the outer terminal clipboard and rejects application clipboard writes.
    Off,
    /// Allows tmux clipboard writes but rejects application OSC 52 writes.
    External,
    /// Also accepts application OSC 52 writes as clipboard updates and paste buffers.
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
    /// Discards application DCS passthrough sequences.
    Off,
    /// Forwards passthrough output only where the pane is visible.
    On,
    /// Forwards passthrough output even where the pane is not visible.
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
    /// Leaves the shape to the terminal's default cursor style.
    Default,
    /// Selects a blinking block, corresponding to DECSCUSR value 1.
    BlinkingBlock,
    /// Selects a steady block, corresponding to DECSCUSR value 2.
    Block,
    /// Selects a blinking underline, corresponding to DECSCUSR value 3.
    BlinkingUnderline,
    /// Selects a steady underline, corresponding to DECSCUSR value 4.
    Underline,
    /// Selects a blinking vertical bar, corresponding to DECSCUSR value 5.
    BlinkingBar,
    /// Selects a steady vertical bar, corresponding to DECSCUSR value 6.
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

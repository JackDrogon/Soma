//! Option choices the emulator interprets: extended keys, clipboard, passthrough and cursor style.
//! The option table stores them as numbers; these enums decode the schema-validated values.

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

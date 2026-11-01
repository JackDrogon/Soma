//! Shared option kind, scope and validation flags.

/// What value an option holds, which decides how it is parsed, stored and printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionKind {
    /// Raw text, optionally checked as a style, colour or pattern by schema flags.
    String,
    /// An integer constrained by the definition's inclusive numeric bounds.
    Number,
    /// A key name parsed into the stored key-code bits.
    Key,
    /// A colour name or literal parsed into the numeric colour representation.
    Colour,
    /// An on/off value that can be toggled without supplying text.
    Flag,
    /// An index into the definition's ordered list of choice names.
    Choice,
    /// A parsed command list shared with queued hook or binding execution.
    Command,
}

impl OptionKind {
    /// Whether this kind is stored as a number.
    pub const fn stores_number(self) -> bool {
        matches!(self, Self::Number | Self::Key | Self::Colour | Self::Flag | Self::Choice)
    }

    /// Whether this kind stores a command list.
    pub const fn is_command(self) -> bool {
        matches!(self, Self::Command)
    }

    /// Whether this kind stores byte text.
    pub const fn is_string(self) -> bool {
        matches!(self, Self::String)
    }
}

bitflags::bitflags! {
    /// The option trees an option can be set in; a window option that can also be set on
    /// a single pane has both `WINDOW` and `PANE`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OptionScope: u32 {
        /// The single role-global server option tree.
        const SERVER = 0x1;
        /// Session option trees and their global defaults.
        const SESSION = 0x2;
        /// Window option trees and their global defaults.
        const WINDOW = 0x4;
        /// Per-pane overrides of window-scoped options.
        const PANE = 0x8;
    }
}

bitflags::bitflags! {
    /// Rules an option follows on top of its kind.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OptionFlags: u32 {
        /// The value is an indexed array of items rather than a single value.
        const ARRAY = 0x1;
        /// The option is a hook: an array of commands run when its event happens.
        const HOOK = 0x2;
        /// A string value must parse as a style.
        const STYLE = 0x4;
        /// A string value must parse as a colour.
        const COLOUR = 0x8;
    }
}

use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use bstr::{BStr, BString};
use nix::errno::Errno;
use std::fmt;

/// Why an option could not be set, found or scoped: the text tmux shows the user.
///
/// Owned bytes rather than `String`: the text quotes the user's value, which need not be UTF-8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionError(pub(super) BString);

impl OptionError {
    /// The message, as tmux prints it.
    #[inline]
    #[must_use]
    pub fn message(&self) -> &BStr {
        self.0
            .as_ref()
    }

    /// Builds one message under the allocation policy of the `xasprintf` it replaces.
    pub(crate) fn new(build: impl FnOnce(&mut ByteWriter)) -> Self {
        let mut message = try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "xvasprintf"));
        message.truncate(c_string_bytes(&message).len());
        Self(BString::from(message))
    }

    /// `what: value`, the shape of most option errors.
    pub(crate) fn quoting(what: &str, value: &[u8]) -> Self {
        Self::new(|message| {
            message.bytes(what.as_bytes());
            message.bytes(b": ");
            message.bytes(value);
        })
    }
}

impl From<&str> for OptionError {
    fn from(message: &str) -> Self {
        Self::new(|writer| writer.bytes(message.as_bytes()))
    }
}

impl fmt::Display for OptionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.message(), formatter)
    }
}

impl std::error::Error for OptionError {}

/// Why resolving option text names no option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionMatchError {
    /// No option has this name or prefix, or the array key is malformed.
    Unknown,
    /// The text is a prefix of more than one option name.
    Ambiguous,
}

impl fmt::Display for OptionMatchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => formatter.write_str("unknown option"),
            Self::Ambiguous => formatter.write_str("ambiguous option"),
        }
    }
}

impl std::error::Error for OptionMatchError {}

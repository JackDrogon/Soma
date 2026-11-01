use core::cell::Cell;
use core::fmt;

use super::log_bytes::LogBytes;

/// One explicit sink shared by the formatter and its raw-byte arguments.
#[derive(Default)]
pub struct LogMessage(Cell<Vec<u8>>);

/// Autoref dispatch binds only raw-byte arguments; ordinary arguments retain
/// all of their native formatting traits and format specifications.
pub struct LogValue<T>(T);

impl<T> LogValue<T> {
    /// Wraps an argument for autoref dispatch without formatting it.
    pub const fn new(value: T) -> Self {
        Self(value)
    }
}

/// Autoref-selected adapter binding raw bytes to a message sink while preserving native format traits.
pub trait BindLogArgument<'message> {
    /// Formatter input, possibly borrowing the message sink for byte-preserving output.
    type Argument;
    /// Binds an argument to this sink without formatting it; formatting later determines output order.
    fn bind(self, message: &'message LogMessage) -> Self::Argument;
}

impl<'value, 'message, T> BindLogArgument<'message> for &&LogValue<&'value T> {
    /// Borrowed ordinary value retaining its native formatting, rather than a raw-byte sink binding.
    type Argument = LogFormatArgument<'value, T>;

    fn bind(self, _: &'message LogMessage) -> Self::Argument {
        LogFormatArgument(self.0)
    }
}

/// Delegates formatting to the original value, including pointer formatting
/// (formatting a reference instead would print the reference's address).
pub struct LogFormatArgument<'value, T>(&'value T);

macro_rules! delegate_log_format {
    ($($trait:ident),+ $(,)?) => {
        $(impl<T: fmt::$trait> fmt::$trait for LogFormatArgument<'_, T> {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::$trait::fmt(self.0, formatter)
            }
        })+
    };
}
delegate_log_format!(Display, Debug, Binary, Octal, LowerHex, UpperHex, LowerExp, UpperExp, Pointer);

/// Borrows binary bytes and their destination; Display writes to that sink, not the UTF-8 formatter.
pub struct LogByteArgument<'bytes, 'message> {
    bytes: &'bytes [u8],
    message: &'message LogMessage,
}

impl fmt::Display for LogByteArgument<'_, '_> {
    /// Appends all raw bytes to the bound sink, deliberately ignoring formatter width and precision.
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message
            .bytes(self.bytes);
        Ok(())
    }
}

impl<'bytes, 'message> BindLogArgument<'message> for &LogValue<&LogBytes<'bytes>> {
    /// Raw-byte argument borrowing both its source bytes and the destination message until formatting ends.
    type Argument = LogByteArgument<'bytes, 'message>;

    /// Binds raw bytes to the explicit message sink so Display can bypass UTF-8 conversion.
    fn bind(self, message: &'message LogMessage) -> Self::Argument {
        LogByteArgument {
            bytes: self
                .0
                .into_inner(),
            message,
        }
    }
}

impl<'message> BindLogArgument<'message> for &LogValue<&usize> {
    /// Copied dynamic width or precision accepted by Rust's formatter, not a reference wrapper.
    type Argument = usize;

    fn bind(self, _: &'message LogMessage) -> usize {
        // Dynamic format widths and precisions require a value, not a reference.
        *self.0
    }
}

impl LogMessage {
    /// Appends binary argument bytes to the shared formatter sink, restoring the cell before returning.
    fn bytes(&self, bytes: &[u8]) {
        // No callback runs while the buffer is out of the cell. Formatting arguments
        // share this sink because fmt::Formatter itself only accepts UTF-8.
        let mut message = self
            .0
            .take();
        message.extend_from_slice(bytes);
        self.0
            .set(message);
    }

    /// Appends literals and arguments in the formatter's output order.
    pub fn format(&self, args: fmt::Arguments<'_>) {
        let _ = fmt::write(&mut &*self, args);
    }

    /// Finishes the message before the logger takes its file lock.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
            .into_inner()
    }
}

impl fmt::Write for &LogMessage {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        Ok(())
    }
}

/// Builds a byte-preserving message for the three log macros. Raw-byte values
/// must be explicit arguments rather than implicit format-string captures.
#[doc(hidden)]
#[macro_export]
macro_rules! log_message {
    ($format:expr $(,)?) => {{
        let message = $crate::log::log_message::LogMessage::default();
        message.format(::core::format_args!($format));
        message.into_bytes()
    }};
    ($format:expr, $($arguments:tt)+) => {{
        use $crate::log::log_message::BindLogArgument as _;
        let message = $crate::log::log_message::LogMessage::default();
        $crate::log_message!(@arguments message, $format, [] $($arguments)+);
        message.into_bytes()
    }};
    (@arguments $message:ident, $format:expr,[$($bound:tt)*]) => {
        $message.format(::core::format_args!($format, $($bound)*));
    };
    (@arguments $message:ident, $format:expr,[$($bound:tt)*] $name:ident = $value:expr $(, $($rest:tt)*)?) => {
        $crate::log_message!(@arguments $message, $format,
            [$($bound)* $name = (&$crate::log::log_message::LogValue::new(&$value)).bind(&$message),] $($($rest)*)?);
    };
    (@arguments $message:ident, $format:expr,[$($bound:tt)*] $argument:expr $(, $($rest:tt)*)?) => {
        $crate::log_message!(@arguments $message, $format,
            [$($bound)* (&$crate::log::log_message::LogValue::new(&$argument)).bind(&$message),] $($($rest)*)?);
    };
}

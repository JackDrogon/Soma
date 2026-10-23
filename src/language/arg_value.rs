use super::CmdList;
use super::{ArgString, ArgumentParseKind};
use crate::kernel::error::{CommandError, Result};
use bstr::BStr;
use std::rc::Rc;

/// One argument value: a word, or a `{ }` block the command parser has
/// already turned into a command list. Text borrows last as long as the value is borrowed.
/// Mirrors `struct args_value`; command blocks retain shared ownership of their list.
#[derive(Clone, Default)]
pub enum ArgValue {
    /// A value of no kind, which C left in zeroed slots; it prints as nothing.
    #[default]
    None,
    String(ArgString),
    /// A block shares its list with whatever else holds it, such as the key
    /// binding `bind-key` makes from it. The list caches its text for string readers.
    Commands(Rc<CmdList>),
}

impl ArgValue {
    /// The bytes of a string value, borrowed for as long as this value.
    #[inline]
    #[must_use]
    pub fn string(&self) -> Option<&BStr> {
        match self {
            Self::String(string) => Some(BStr::new(string.as_slice())),
            _ => None,
        }
    }

    /// The value as text: the word, the command block printed back, or
    /// nothing. The printed block is kept so the text can be borrowed.
    /// Port of `args_value_as_string()`; block rendering may populate the list's text cache.
    pub fn text(&self) -> &BStr {
        match self {
            Self::None => BStr::new(b""),
            Self::String(string) => BStr::new(string.as_slice()),
            Self::Commands(list) => list.printed_text(),
        }
    }

    /// The kind as the parse log names it.
    /// Port of `args_type_to_string()`; it does not render the value's contents.
    #[inline]
    pub(super) fn kind_name(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::String(_) => "STRING",
            Self::Commands(_) => "COMMANDS",
        }
    }

    /// Checks the command's positional kind before transferring the parser-owned value.
    /// Ports `args_parse()`'s value-kind switch, preserving one-based refusal positions and block ownership.
    // Keep conversion separate so the caller moves the whole value instead of rebuilding its fields.
    #[inline(never)]
    pub(super) fn parsed_as(self, kind: ArgumentParseKind, number: usize) -> Result<Self> {
        match kind {
            ArgumentParseKind::ARGS_PARSE_INVALID => crate::fatalx!("unexpected argument type"),
            ArgumentParseKind::ARGS_PARSE_STRING if !matches!(self, Self::String(_)) => {
                Err(CommandError::ArgumentsStringRequired {
                    position: number,
                }
                .into())
            }
            ArgumentParseKind::ARGS_PARSE_COMMANDS if !matches!(self, Self::Commands(_)) => {
                Err(CommandError::ArgumentsCommandsRequired {
                    position: number,
                }
                .into())
            }
            ArgumentParseKind::ARGS_PARSE_STRING
            | ArgumentParseKind::ARGS_PARSE_COMMANDS
            | ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING => Ok(self),
            _ => Ok(Self::None),
        }
    }
}

impl From<Rc<CmdList>> for ArgValue {
    #[inline]
    fn from(list: Rc<CmdList>) -> Self {
        Self::Commands(list)
    }
}

impl<T: AsRef<[u8]> + ?Sized> From<&T> for ArgValue {
    /// Copies a word's raw bytes without requiring UTF-8 or discarding embedded NULs.
    fn from(string: &T) -> Self {
        Self::String(ArgString::from(string.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::{ArgString, ArgValue, ArgumentParseKind, BStr, CmdList, Rc};
    use crate::command::test_support::parse_command;
    use crate::kernel::error::Message;

    /// Given a cached block and its clone, when the sole owner's list is appended, then text is refreshed.
    #[test]
    fn cache_refresh() {
        let core = crate::app::core::test_support::test_core();
        let mut value = ArgValue::from(
            crate::command::parser::parse(core.command_borrow(), b"send-keys first", None).unwrap(),
        );
        assert_eq!(value.text(), b"send-keys first");
        let clone = value.clone();
        assert_eq!(
            value
                .text()
                .as_ptr(),
            clone
                .text()
                .as_ptr()
        );
        drop(clone);

        let ArgValue::Commands(list) = &mut value else {
            panic!("command block retained");
        };
        let command = parse_command(&mut [ArgValue::from("kill-server")], None, 0, Default::default()).unwrap();
        Rc::get_mut(list)
            .unwrap()
            .append(command);
        assert_eq!(value.text(), b"send-keys first ;; kill-server");
    }

    #[test]
    fn numbered_errors_keep_blocks_shared() {
        let _core = crate::app::core::test_support::test_core();
        let string = ArgValue::String(ArgString::from(b"\xff"));
        assert_eq!(
            string
                .clone()
                .parsed_as(ArgumentParseKind::ARGS_PARSE_COMMANDS, 2)
                .err()
                .map(|error| error.message()),
            Some(b"argument 2 must be { commands }".to_vec())
        );
        let list = Rc::new(CmdList::new(
            _core
                .client_borrow()
                .queue()
                .list_groups(),
            _core
                .mux_borrow()
                .widths(),
        ));
        let commands = ArgValue::from(Rc::clone(&list));
        assert_eq!(
            commands
                .clone()
                .parsed_as(ArgumentParseKind::ARGS_PARSE_STRING, 3)
                .err()
                .map(|error| error.message()),
            Some(b"argument 3 must be \"string\"".to_vec())
        );
        let copied = commands
            .parsed_as(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING, 1)
            .ok()
            .unwrap();
        let ArgValue::Commands(copied) = copied else {
            panic!("command block lost its kind")
        };
        assert!(Rc::ptr_eq(&list, &copied));
        let accepted = string
            .parsed_as(ArgumentParseKind::ARGS_PARSE_STRING, 1)
            .ok()
            .unwrap();
        assert_eq!(accepted.string(), Some(BStr::new(b"\xff")));
    }
}

use std::rc::Rc;

use bstr::{BStr, BString};
use soma_kernel::error::{Code, CommandError, Error, Result};
use soma_text::width::width_table::WidthTable;

use super::arg_value::ArgValue;
use super::args::Args;
use super::cmd_parse_flags::CmdParseFlags;
use super::command_printer::CommandPrinter;
use super::command_spec::CommandSpec;
use super::flag_rules::FlagRules;

/// One parsed command: its table entry, its arguments and where it was read.
///
/// Queue items retain its [`super::CmdList`] and lend immutable commands to handlers;
/// a shared list is never changed (see [`super::CmdList`]).
/// Corresponds to `struct cmd` in tmux's `cmd.c`.
pub struct Command {
    entry: &'static CommandSpec,
    args: Args,
    /// The group of the list the command was appended to.
    group: u32,
    /// Shared by the commands read from one source and by their copies.
    file: Option<Rc<[u8]>>,
    line: u32,
    parse_flags: CmdParseFlags,
}

impl Command {
    /// A command that is in no list yet.
    pub(crate) fn new(
        entry: &'static CommandSpec,
        args: Args,
        file: Option<Rc<[u8]>>,
        line: u32,
        parse_flags: CmdParseFlags,
    ) -> Self {
        Command {
            entry,
            args,
            group: 0,
            file,
            line,
            parse_flags,
        }
    }

    /// The pure spec defining this command's identity, canonical name and argument grammar.
    #[inline]
    #[must_use]
    pub fn entry(&self) -> &'static CommandSpec {
        self.entry
    }

    /// Borrows parsed flags and positional values; block values share their retained command lists.
    pub fn args(&self) -> &Args {
        &self.args
    }

    /// Borrows arguments while a uniquely owned command list is built or drained.
    pub(crate) fn args_mut(&mut self) -> &mut Args {
        &mut self.args
    }

    /// Parse-origin policy retained for handler decisions, such as inherited verbose source echoing.
    pub fn parse_flags(&self) -> CmdParseFlags {
        self.parse_flags
    }

    /// The queue error-pruning group assigned by its list; zero until the command is appended.
    pub fn group(&self) -> u32 {
        self.group
    }

    /// Assigns the list's error-pruning group when this command is appended.
    pub(crate) fn set_group(&mut self, group: u32) {
        self.group = group;
    }

    /// The file the command was read from, as raw bytes.
    #[inline]
    #[must_use]
    pub fn file(&self) -> Option<&BStr> {
        self.file
            .as_deref()
            .map(BStr::new)
    }

    /// Shares ownership of the source filename without copying its bytes.
    pub fn shared_file(&self) -> Option<Rc<[u8]>> {
        self.file
            .clone()
    }

    /// The line the command was read from.
    #[inline]
    #[must_use]
    pub fn line(&self) -> u32 {
        self.line
    }

    /// The command as it is typed: the name, then the arguments if any.
    pub fn print(&self, utf8: &WidthTable) -> Vec<u8> {
        CommandPrinter::command(self, utf8)
    }

    /// Parses values into this command using rules derived from its entry, moving accepted arguments.
    /// Usage errors pass through; other argument errors are wrapped with the canonical command name.
    pub(crate) fn parse_arguments(&mut self, values: &mut [ArgValue], rules: &FlagRules) -> Result<()> {
        let entry = self.entry;
        let name = entry
            .name
            .as_bytes();
        entry
            .args
            .parse_into(
                rules,
                &mut self.args,
                values,
                name,
                entry
                    .usage
                    .as_bytes(),
            )
            .map_err(|cause| {
                if matches!(cause.code(), Code::Command(CommandError::ArgumentsUsage { .. })) {
                    cause
                } else {
                    Error::from(CommandError::ArgumentsCommand {
                        name: BString::from(name),
                        cause: Box::new(cause),
                    })
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use bstr::BStr;

    use super::Command;
    use crate::catalogue::registration::CMD_TABLE;
    use crate::cmd_parse_flags::CmdParseFlags;

    #[test]
    fn source_accessors_borrow_empty_non_utf8_and_nul_cut_bytes() {
        use std::rc;

        use soma_text::c_string;

        let source = c_string::c_string_bytes(b"file-\xff\0ignored");
        let command = Command::new(
            CMD_TABLE[0],
            Default::default(),
            Some(rc::Rc::from(source)),
            17,
            CmdParseFlags::empty(),
        );
        assert_eq!(command.file(), Some(BStr::new(b"file-\xff")));
        assert_eq!(command.line(), 17);

        let empty =
            Command::new(CMD_TABLE[0], Default::default(), Some(rc::Rc::from([])), 0, CmdParseFlags::empty());
        assert_eq!(empty.file(), Some(BStr::new(b"")));
        assert_eq!(empty.line(), 0);

        let unknown = Command::new(CMD_TABLE[0], Default::default(), None, 9, CmdParseFlags::empty());
        assert_eq!(unknown.file(), None);
        assert_eq!(unknown.line(), 9);
    }
}

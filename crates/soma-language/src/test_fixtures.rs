//! Crate-local command-list resources and commands parsed from argv words.

use std::rc::Rc;

use soma_kernel::error::Result;
use soma_text::width::width_table::WidthTable;

use crate::arg_value::ArgValue;
use crate::args::Args;
use crate::catalogue::registration::parse_entry;
use crate::cmd_list::CmdList;
use crate::cmd_parse_flags::CmdParseFlags;
use crate::command::Command;
use crate::list_group_issuer::ListGroupIssuer;

/// The list-group issuer and width table a role owns for its command lists, as a composition root holds them.
pub(crate) struct LanguageFixture {
    groups: ListGroupIssuer,
    widths: Rc<WidthTable>,
}

impl LanguageFixture {
    /// A fresh issuer and the default width table, the state a new role starts with.
    pub(crate) fn new() -> Self {
        Self {
            groups: ListGroupIssuer::new(),
            widths: Rc::new(WidthTable::default()),
        }
    }

    /// The issuer that numbers this role's list groups.
    pub(crate) fn groups(&self) -> &ListGroupIssuer {
        &self.groups
    }

    /// The width table this role's lists share.
    pub(crate) fn widths(&self) -> &Rc<WidthTable> {
        &self.widths
    }

    /// A one-group list holding the command that `words` spell, parsed with [`parse_command`]'s rules and
    /// finished as the parser finishes a built list: later appends start a new group.
    ///
    /// # Panics
    ///
    /// When the words do not name a command with valid arguments.
    pub(crate) fn command_list(&self, words: &mut [ArgValue]) -> Rc<CmdList> {
        let mut list = CmdList::new(&self.groups, &self.widths);
        list.append(parse_command(words, None, 0, CmdParseFlags::empty()).expect("fixture command parses"));
        list.start_group(&self.groups);
        Rc::new(list)
    }
}

impl Default for LanguageFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// A command parsed outside any list, with [`CmdList::append_parsed`]'s rules, for tests and benchmarks that
/// assemble lists bottom-up.
pub(crate) fn parse_command(
    values: &mut [ArgValue],
    file: Option<Rc<[u8]>>,
    line: u32,
    parse_flags: CmdParseFlags,
) -> Result<Command> {
    let (entry, rules) = parse_entry(values)?;
    let mut command = Command::new(entry, Args::default(), file, line, parse_flags);
    command.parse_arguments(values, rules)?;
    Ok(command)
}

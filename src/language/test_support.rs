//! Language-layer fixtures for this crate's tests and, through the `test-support` feature, the layers above: the
//! role-local state a command list is built with, without a composition root, and commands parsed from argv words.

use std::rc::Rc;

use crate::kernel::error::Result;
use crate::language::catalogue::registration::parse_entry;
use crate::language::{ArgValue, Args, CmdList, CmdParseFlags, Command, CommandSpec, ListGroupIssuer};
use crate::text::width::WidthTable;

// Specs of crate-private command families, for upper tests that derive test-only specs from them or check their
// argument grammar.
pub use crate::language::catalogue::display::{CMD_DISPLAY_MESSAGE_ENTRY, CMD_DISPLAY_POPUP_ENTRY};
pub use crate::language::catalogue::flow::CMD_IF_SHELL_ENTRY;
pub use crate::language::catalogue::key::CMD_LIST_KEYS_ENTRY;

/// The list-group issuer and width table a role owns for its command lists, as a composition root holds them.
pub struct LanguageFixture {
    groups: ListGroupIssuer,
    widths: Rc<WidthTable>,
}

impl LanguageFixture {
    /// A fresh issuer and the default width table, the state a new role starts with.
    pub fn new() -> Self {
        Self {
            groups: ListGroupIssuer::new(),
            widths: Rc::new(WidthTable::default()),
        }
    }

    /// The issuer that numbers this role's list groups.
    pub fn groups(&self) -> &ListGroupIssuer {
        &self.groups
    }

    /// The width table this role's lists share.
    pub fn widths(&self) -> &Rc<WidthTable> {
        &self.widths
    }

    /// A one-group list holding the command that `words` spell, parsed with [`parse_command`]'s rules and
    /// finished as the parser finishes a built list: later appends start a new group.
    ///
    /// # Panics
    ///
    /// When the words do not name a command with valid arguments.
    pub fn command_list(&self, words: &mut [ArgValue]) -> Rc<CmdList> {
        let mut list = CmdList::new(&self.groups, &self.widths);
        list.append(parse_command(words, None, 0, CmdParseFlags::empty()).expect("fixture command parses"));
        list.start_group(&self.groups);
        Rc::new(list)
    }
}

/// A command in no list, built from `entry` and already-parsed `args` without reading argv words, for tests that
/// queue test-only specs.
pub fn command_from_spec(
    entry: &'static CommandSpec,
    args: Args,
    file: Option<Rc<[u8]>>,
    line: u32,
    parse_flags: CmdParseFlags,
) -> Command {
    Command::new(entry, args, file, line, parse_flags)
}

/// Consumes `issuer`'s next group serial, for tests that check which role state owns the counter.
pub fn take_group(issuer: &ListGroupIssuer) -> u32 {
    issuer.take()
}

/// A command parsed outside any list, with [`CmdList::append_parsed`]'s rules, for tests and benchmarks that
/// assemble lists bottom-up.
pub fn parse_command(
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

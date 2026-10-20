use std::cell::OnceCell;
use std::mem;
use std::rc::Rc;
use std::slice;

use bstr::{BStr, BString};
use smallvec::SmallVec;

use super::args_copy_frame::ArgsCopyFrame;
use super::command_printer::CommandPrinter;
use super::{ArgValue, Args, CmdEntryFlags, CmdParseFlags, CommandSpec, FlagRules, ListGroupIssuer};
use crate::kernel::error::Result;
use crate::platform::log::LogBytes;
use crate::text::width::WidthTable;

use super::command::Command;

/// A list being copied: how far its source has been read, and the copy so far.
struct ListCopy<'a> {
    commands: slice::Iter<'a, Command>,
    previous_group: u32,
    copy: Rc<CmdList>,
}

impl<'a> ListCopy<'a> {
    /// Starts a unique list copy with capacity for the source, retaining its command iterator and
    /// initial group marker so later copying allocates fresh groups at the original boundaries.
    fn new(groups: &ListGroupIssuer, widths: &Rc<WidthTable>, source: &'a CmdList) -> Self {
        crate::log_debug!("cmd_list_copy: {}", LogBytes::new(&source.print(CmdListPrint::empty())));
        let mut copy = Rc::new(CmdList::new(groups, widths));
        let destination = Rc::get_mut(&mut copy).expect("a new list copy has one owner");
        destination
            .commands
            .reserve(
                source
                    .commands
                    .len(),
            );
        Self {
            commands: source
                .commands
                .iter(),
            previous_group: source.group,
            copy,
        }
    }

    /// The active command was appended before copying its arguments or descending into a child.
    fn args_mut(&mut self) -> &mut Args {
        let copy = Rc::get_mut(&mut self.copy).expect("a list copy is unique until handed to its parent");
        let command = copy
            .commands
            .last_mut()
            .expect("the active command is the list copy's last command");
        command.args_mut()
    }

    /// Starts `cmd_list_copy()`'s next command, issuing its group before traversing any child blocks.
    /// The copy preserves source location but intentionally clears parse flags, as in `cmd_copy()`.
    /// # Panics
    /// The active list must uniquely own its copy until it is handed to its parent.
    fn start_command(&mut self, groups: &ListGroupIssuer, words: &[BString]) -> Option<CommandCopy<'a>> {
        let command = self
            .commands
            .next()?;
        let copy = Rc::get_mut(&mut self.copy).expect("a list copy is unique until handed to its parent");
        if command.group() != self.previous_group {
            copy.group = groups.take();
            self.previous_group = command.group();
        }
        copy.append(Command::new(
            command.entry(),
            Args::default(),
            command.shared_file(),
            command.line(),
            CmdParseFlags::empty(),
        ));
        Some(CommandCopy {
            args: ArgsCopyFrame::new(command.args(), self.args_mut(), words),
        })
    }
}

/// A command whose arguments are being copied, suspended at each `{ }` block.
struct CommandCopy<'a> {
    args: ArgsCopyFrame<'a>,
}

/// DFS preorder allocates groups; a suspended Args copy receives each finished child.
///
/// Every list but the innermost waits on exactly one command, so `commands` is as long as
/// `lists` while the innermost list has a command in progress and one shorter otherwise.
/// Command frame `i` belongs to list frame `i` and writes to its last command's arguments.
/// Each list copy has one owner until it is finished and handed to its parent command.
/// Two small stacks keep each level's push and pop to the state it needs.
struct TemplateCopier<'a> {
    groups: &'a ListGroupIssuer,
    widths: &'a Rc<WidthTable>,
    words: &'a [BString],
    lists: Vec<ListCopy<'a>>,
    commands: Vec<CommandCopy<'a>>,
}

impl<'a> TemplateCopier<'a> {
    /// Borrows substitution words and the group-ID allocator for a fresh explicit-stack copy traversal.
    fn new(groups: &'a ListGroupIssuer, widths: &'a Rc<WidthTable>, words: &'a [BString]) -> Self {
        Self {
            groups,
            widths,
            words,
            lists: Vec::new(),
            commands: Vec::new(),
        }
    }

    /// Ports `cmd_list_copy()` from `cmd.c` using explicit DFS frames instead of recursive block copies.
    /// Substitutes argument templates, allocates new group IDs in preorder, and delivers completed
    /// children to their parent command; source locations survive but parse flags are cleared.
    /// # Panics
    /// List/command stack depths must match their parent relation and finished list copies must be unique.
    fn copy(mut self, source: &'a CmdList) -> CmdList {
        self.lists
            .push(ListCopy::new(self.groups, self.widths, source));
        loop {
            // Step 1: the innermost command goes on to its next block, or is complete.
            if self
                .commands
                .len()
                == self
                    .lists
                    .len()
            {
                let command = self
                    .commands
                    .last_mut()
                    .expect("the innermost list has a command in progress");
                let list = self
                    .lists
                    .last_mut()
                    .expect("the command's list is active");
                if let Some(child) = command
                    .args
                    .next_child(list.args_mut(), self.words)
                {
                    self.lists
                        .push(ListCopy::new(self.groups, self.widths, child));
                    continue;
                }
                self.commands
                    .pop()
                    .expect("active command just finished");
                continue;
            }

            // Step 2: the innermost list starts its next command, in a new group where the source's changes.
            let list = self
                .lists
                .last_mut()
                .expect("copy has an active list");
            if let Some(command) = list.start_command(self.groups, self.words) {
                self.commands
                    .push(command);
                continue;
            }

            // Step 3: the finished list returns to the command waiting on it, if any.
            let finished = self
                .lists
                .pop()
                .expect("active list just finished")
                .copy;
            crate::log_debug!("cmd_list_copy: {}", LogBytes::new(&finished.print(CmdListPrint::empty())));
            let Some(parent) = self
                .commands
                .last_mut()
            else {
                return Rc::try_unwrap(finished)
                    .ok()
                    .expect("the root list copy was never shared");
            };
            let list = self
                .lists
                .last_mut()
                .expect("the parent command's list is active");
            parent
                .args
                .accept(list.args_mut(), ArgValue::from(finished));
        }
    }
}

/// A parsed command list. Commands appended together share a group, which is
/// what stops the rest of a group when one of its commands fails.
///
/// Lists are shared through `Rc`: a key binding, a command option, a `{ }`
/// argument and every queue item made from the list each hold one. A list is
/// only changed while it is being built, before anything else holds it.
/// Corresponds to `struct cmd_list` in tmux's `cmd.c`, with iterative teardown of nested list edges.
pub struct CmdList {
    group: u32,
    commands: SmallVec<[Command; 1]>,
    utf8: Rc<WidthTable>,
    /// Unflagged text shared by argument readers; exclusive mutators clear it whenever commands change.
    printed: OnceCell<BString>,
}

impl CmdList {
    /// Creates an empty, uniquely mutable list with a freshly issued role-local group and shared byte-width policy.
    #[must_use]
    pub fn new(issuer: &ListGroupIssuer, widths: &Rc<WidthTable>) -> Self {
        CmdList {
            group: issuer.take(),
            commands: SmallVec::new(),
            utf8: Rc::clone(widths),
            printed: OnceCell::new(),
        }
    }

    /// Borrows commands in execution order; each command's group identifies its error-pruning boundary.
    #[inline]
    #[must_use]
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// Borrows the width policy retained for byte-preserving printing throughout this list's lifetime.
    pub(super) fn widths(&self) -> &WidthTable {
        &self.utf8
    }

    /// Starts a fresh group for future appends without changing any existing command's group.
    pub fn start_group(&mut self, issuer: &ListGroupIssuer) {
        self.group = issuer.take();
    }

    /// Adds `command` to the end, in this list's group.
    pub fn append(&mut self, mut command: Command) {
        self.printed = OnceCell::new();
        command.set_group(self.group);
        self.commands
            .push(command);
    }

    /// Parses into the final command slot, publishing it and clearing cached text only on success.
    /// A refusal removes the unfinished slot without changing existing commands or their group;
    /// refusals keep the command and argument error kinds.
    ///
    /// `file` is shared by all the commands read from one source and is already
    /// cut at its first NUL, as the parse input defines it.
    /// Argument parsing moves accepted values out of `values`; the name and flag words stay borrowed.
    pub(crate) fn append_parsed(
        &mut self,
        entry: &'static CommandSpec,
        rules: &FlagRules,
        values: &mut [ArgValue],
        file: Option<Rc<[u8]>>,
        line: u32,
        parse_flags: CmdParseFlags,
    ) -> Result<()> {
        let index = self
            .commands
            .len();
        self.commands
            .push(Command::new(entry, Args::default(), file, line, parse_flags));
        let command = &mut self.commands[index];
        command.set_group(self.group);
        if let Err(cause) = command.parse_arguments(values, rules) {
            self.commands
                .truncate(index);
            return Err(cause);
        }
        self.printed = OnceCell::new();
        Ok(())
    }

    /// Moves every command of `from` to the end, into this list's group.
    pub fn append_all(&mut self, from: &mut CmdList) {
        for command in &mut from.commands {
            command.set_group(self.group);
        }
        self.take_commands(from);
    }

    /// Moves `from`'s commands to the end. A list that is still empty takes
    /// over `from`'s buffer instead of copying into its own.
    fn take_commands(&mut self, from: &mut CmdList) {
        self.printed = OnceCell::new();
        from.printed = OnceCell::new();
        if self
            .commands
            .is_empty()
        {
            mem::swap(&mut self.commands, &mut from.commands);
        } else {
            self.commands
                .append(&mut from.commands);
        }
    }

    /// A copy with `%1`, `%2`… replaced by `words`. The copy's groups are new
    /// but split the commands where the original's did.
    pub fn copy_with_template(
        &self,
        issuer: &ListGroupIssuer,
        widths: &Rc<WidthTable>,
        words: &[BString],
    ) -> CmdList {
        TemplateCopier::new(issuer, widths, words).copy(self)
    }

    /// The commands joined by ` ; `, or by ` ;; ` where the group changes
    /// unless [`CmdListPrint::NO_GROUPS`] is given;
    /// [`CmdListPrint::ESCAPED`] escapes the semicolons.
    pub fn print(&self, flags: CmdListPrint) -> Vec<u8> {
        CommandPrinter::list(self, flags)
    }

    /// The unflagged printed bytes, retained so argument values can borrow the same text.
    pub(crate) fn printed_text(&self) -> &BStr {
        BStr::new(
            self.printed
                .get_or_init(|| BString::from(self.print(CmdListPrint::empty())))
                .as_slice(),
        )
    }

    /// Whether every command's entry has all of `flag`; true for an empty list.
    #[must_use]
    pub fn all_have(&self, flag: CmdEntryFlags) -> bool {
        self.commands
            .iter()
            .all(|command| {
                command
                    .entry()
                    .flags
                    .contains(flag)
            })
    }

    /// Whether any command's entry has any of `flag`.
    #[must_use]
    pub fn any_have(&self, flag: CmdEntryFlags) -> bool {
        self.commands
            .iter()
            .any(|command| {
                command
                    .entry()
                    .flags
                    .intersects(flag)
            })
    }

    /// Detaches every nested command-list edge into `pending` before clearing this list's commands.
    /// Invalidates printed text and prevents recursive destruction while the caller drains unique children.
    fn drain_commands(&mut self, pending: &mut Vec<Rc<CmdList>>) {
        self.printed = OnceCell::new();
        // Step 1: detach child lists without moving the commands themselves.
        for command in self
            .commands
            .iter_mut()
        {
            command
                .args_mut()
                .drain_command_lists(pending);
        }
        // Step 2: all list edges are pending now, so clearing commands cannot recurse.
        self.commands
            .clear();
    }
}

impl Drop for CmdList {
    /// Destroys uniquely owned nested lists iteratively, retaining children still shared elsewhere.
    /// Weak observers prevent mutable access but not extraction when only one strong owner remains.
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.drain_commands(&mut pending);
        while let Some(mut list) = pending.pop() {
            if let Some(list) = Rc::get_mut(&mut list) {
                list.drain_commands(&mut pending);
            } else if Rc::strong_count(&list) == 1 {
                // Weak observers forbid in-place access but do not prevent extraction.
                let mut list = Rc::try_unwrap(list)
                    .ok()
                    .expect("the pending list has one strong owner");
                list.drain_commands(&mut pending);
            }
            // Empty shells cannot descend; shared edges only lose this strong reference.
        }
    }
}

bitflags::bitflags! {
    /// How [`CmdList::print`] joins the commands.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CmdListPrint: u8 {
        /// Escape the separating semicolons (`\;`), as `list-keys` prints them.
        const ESCAPED = 0x1;
        /// Join every command with ` ; `, ignoring group boundaries.
        const NO_GROUPS = 0x2;
    }
}
#[cfg(test)]
pub(crate) mod tests {
    //! Captured `log_argv_bytes` lines: prefix, indices, and raw argv bytes.
    //!
    //! Logging writes a timestamped file rather than a return value, so the case
    //! re-runs this binary as a child in a private directory and reads that file.

    use std::ffi::CString;
    use std::path::{Path, PathBuf};
    use std::process::Command as ProcessCommand;

    use crate::kernel::error::{Message, Result};
    use crate::language::CmdParseFlags;
    use crate::platform::log::{log_add_level, log_argv_bytes, log_open};
    use crate::text::vis::{VisFlags, strvisx_into};

    use bstr::{BStr, BString};

    use super::{ArgValue, Args, Command, Rc};
    use crate::language::catalogue::registration::{CMD_TABLE, cmd_find, parse_entry};
    use crate::language::{CommandSpec, CommandTargetSpec};

    /// A command parsed outside any list, with [`super::CmdList::append_parsed`]'s rules, for tests and
    /// benchmarks that assemble lists bottom-up.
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

    const CHILD_ENV: &str = "SOMA_CMD_LOG_ARGV_CHILD";
    const CHILD_TEST: &str = "language::cmd_list::tests::capture_child";
    const LOG_PREFIX: &str = "tmux-cmd-log-argv-";

    mod stored_lists {
        use super::super::{CmdListPrint, Rc};
        use crate::app::core::test_support::test_core;
        use crate::command::parser::CommandParseInput;

        #[test]
        fn print_modes_preserve_separator_and_group_bytes() {
            let core = test_core();
            let list = crate::command::parser::parse_config(
                core.command_borrow(),
                b"bind-key x { send-keys 'one;two' }; send-keys second\nsend-keys third",
                &mut CommandParseInput::default(),
            )
            .unwrap();
            assert_eq!(
                list.print(CmdListPrint::empty()),
                b"bind-key x { send-keys \"one;two\" } ; send-keys second ;; send-keys third"
            );
            assert_eq!(
                list.print(CmdListPrint::ESCAPED),
                b"bind-key x { send-keys \"one;two\" } \\; send-keys second \\;\\; send-keys third"
            );
            assert_eq!(
                list.print(CmdListPrint::NO_GROUPS),
                b"bind-key x { send-keys \"one;two\" } ; send-keys second ; send-keys third"
            );
            assert_eq!(
                list.print(CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS),
                b"bind-key x { send-keys \"one;two\" } \\; send-keys second \\; send-keys third"
            );
        }

        #[test]
        fn stored_share_keeps_the_original_allocation_and_admission_only_borrows() {
            let core = test_core();
            let list = crate::command::parser::parse(core.command_borrow(), b"switch-client", None).unwrap();
            let value = list.clone();
            assert_eq!(Rc::strong_count(&list), 2);
            assert!(value.all_have(crate::language::CmdEntryFlags::READ_ONLY));
            assert_eq!(Rc::strong_count(&list), 2, "admission must only borrow");
            let recovered = value;
            assert!(Rc::ptr_eq(&list, &recovered));
            assert_eq!(Rc::strong_count(&list), 2, "recovery must only move");
            drop(recovered);
            assert_eq!(Rc::strong_count(&list), 1);
        }
    }

    /// Given cached target lists, when parsing fails at any stage, then commands, groups and cache stay intact.
    #[test]
    fn parse_errors() {
        use {
            super::{CmdList, Rc},
            crate::kernel::error::{Code, CommandError},
            crate::language::ArgValue,
        };

        let core = crate::app::core::test_support::test_core();
        let clients = core.client_borrow();
        let block = Rc::new(CmdList::new(
            clients
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        let cases: Vec<(Vec<ArgValue>, Vec<u8>)> = vec![
            (vec![], b"no command".to_vec()),
            (
                vec![ArgValue::from(c"missing-command"), ArgValue::from(c"-!")],
                b"unknown command: missing-command".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(c"-!")],
                b"command kill-server: invalid flag -!".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(c"-z")],
                b"command kill-server: unknown flag -z".to_vec(),
            ),
            (
                vec![ArgValue::from(c"list-keys"), ArgValue::from(c"-T")],
                b"command list-keys: -T expects an argument".to_vec(),
            ),
            (
                vec![ArgValue::from(c"list-keys"), ArgValue::from(c"-T"), ArgValue::from(Rc::clone(&block))],
                b"command list-keys: -T argument must be a string".to_vec(),
            ),
            (
                vec![ArgValue::from(c"if-shell"), ArgValue::from(Rc::clone(&block))],
                b"command if-shell: argument 1 must be \"string\"".to_vec(),
            ),
            (
                vec![ArgValue::from(c"if-shell")],
                b"command if-shell: too few arguments (need at least 2)".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(c"extra")],
                b"command kill-server: too many arguments (need at most 0)".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(Rc::clone(&block))],
                b"command kill-server: argument 1 must be \"string\"".to_vec(),
            ),
            (
                vec![ArgValue::from(c"if"), ArgValue::from(c"-?")],
                b"usage: if-shell [-bF] [-t target-pane] shell-command command [command]".to_vec(),
            ),
        ];
        for count in [0, 1, 2] {
            let mut list = CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            for _ in 0..count {
                list.append(
                    parse_command(&mut [ArgValue::from(c"kill-server")], None, 7, Default::default()).unwrap(),
                );
            }
            let printed = list
                .printed_text()
                .to_vec();
            let cache = list
                .printed
                .get()
                .unwrap()
                .as_ptr();
            let group = list.group;
            for (values, expected) in &cases {
                let mut values = values.clone();
                let result = crate::language::catalogue::registration::append_parsed(
                    &mut list,
                    &mut values,
                    None,
                    11,
                    Default::default(),
                );
                let error = result.unwrap_err();
                assert_eq!(error.message(), *expected);
                if expected.starts_with(b"usage:") {
                    assert!(matches!(error.code(), Code::Command(CommandError::ArgumentsUsage { .. })));
                } else if expected.starts_with(b"command ") {
                    assert!(matches!(error.code(), Code::Command(CommandError::ArgumentsCommand { .. })));
                }
                assert_eq!(
                    list.commands()
                        .len(),
                    count
                );
                assert_eq!(list.group, group);
                assert!(
                    list.commands()
                        .iter()
                        .all(|command| command.group() == group && command.line() == 7)
                );
                assert_eq!(
                    list.printed
                        .get()
                        .unwrap()
                        .as_ptr(),
                    cache
                );
                assert_eq!(list.printed_text(), printed);
            }
            list.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            assert_eq!(
                list.printed
                    .get()
                    .unwrap()
                    .as_ptr(),
                cache
            );
            crate::language::catalogue::registration::append_parsed(
                &mut list,
                &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"tail")],
                Some(Rc::from(b"origin.conf".as_slice())),
                13,
                CmdParseFlags::NO_ALIAS,
            )
            .unwrap();
            assert!(
                list.printed
                    .get()
                    .is_none()
            );
            let command = &list.commands()[count];
            assert_eq!(command.group(), list.group);
            assert_ne!(command.group(), group);
            assert_eq!(command.file(), Some(BStr::new(b"origin.conf")));
            assert_eq!(command.line(), 13);
            assert_eq!(command.parse_flags(), CmdParseFlags::NO_ALIAS);
            let expected = if count == 0 {
                b"send-keys tail".to_vec()
            } else {
                [printed.as_slice(), b" ;; send-keys tail"].concat()
            };
            assert_eq!(list.printed_text(), expected);
        }
    }

    /// Given cached lists, when appending or moving all commands, then both caches refresh on either Vec path.
    #[test]
    fn cache_transfers() {
        use {super::CmdList, crate::language::ArgValue};
        let core = crate::app::core::test_support::test_core();
        let clients = core.client_borrow();
        for new_group in [false, true] {
            for empty in [false, true] {
                let mut target = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                if !empty {
                    target.append(
                        parse_command(&mut [ArgValue::from(c"kill-server")], None, 0, Default::default())
                            .unwrap(),
                    );
                }
                let mut source = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                source.append(
                    parse_command(&mut [ArgValue::from(c"list-sessions")], None, 0, Default::default()).unwrap(),
                );
                assert_eq!(target.printed_text(), if empty { b"".as_slice() } else { b"kill-server" });
                assert_eq!(source.printed_text(), b"list-sessions");
                if new_group {
                    target.start_group(
                        clients
                            .queue()
                            .list_groups(),
                    );
                }
                target.append_all(&mut source);
                let expected: &[u8] = match (empty, new_group) {
                    (true, _) => b"list-sessions",
                    (false, false) => b"kill-server ; list-sessions",
                    (false, true) => b"kill-server ;; list-sessions",
                };
                assert_eq!(target.printed_text(), expected);
                assert_eq!(source.printed_text(), b"");
            }
        }
    }

    /// Given empty, singleton and larger lists, when appended with or without a new group, then command order
    /// and groups survive.
    #[test]
    fn list_sizes() {
        use super::CmdList;
        use crate::language::catalogue::pane::CMD_SEND_KEYS_ENTRY;
        let core = crate::app::core::test_support::test_core();
        let clients = core.client_borrow();
        let command =
            |line| Command::new(&CMD_SEND_KEYS_ENTRY, Default::default(), None, line, Default::default());
        for target_count in [0, 1, 2, 32] {
            for source_count in [0, 1, 2, 32] {
                for new_group in [false, true] {
                    let mut target = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                    );
                    let mut source = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                    );
                    let target_group = target.group;
                    let source_group = source.group;
                    for line in 0..target_count {
                        target.append(command(line));
                    }
                    for line in 100..100 + source_count {
                        source.append(command(line));
                    }

                    if new_group {
                        target.start_group(
                            clients
                                .queue()
                                .list_groups(),
                        );
                        assert_ne!(target.group, target_group);
                        assert_ne!(target.group, source_group);
                    }
                    let appended_group = target.group;
                    target.append_all(&mut source);
                    assert!(
                        source
                            .commands()
                            .is_empty()
                    );
                    for moved in target.commands() {
                        let expected = if moved.line() < 100 {
                            target_group
                        } else {
                            appended_group
                        };
                        assert_eq!(moved.group(), expected);
                    }
                    let next_group = target.group;
                    target.append(command(999));
                    let commands = target.commands();
                    let lines: Vec<_> = commands
                        .iter()
                        .map(Command::line)
                        .collect();
                    let expected: Vec<_> = (0..target_count)
                        .chain(100..100 + source_count)
                        .chain([999])
                        .collect();
                    assert_eq!(lines, expected);
                    let tail = commands
                        .last()
                        .unwrap();
                    assert_eq!(tail.group(), next_group);
                    source.append(command(1000));
                    assert_eq!(source.commands()[0].group(), source_group);
                }
            }
        }
    }

    mod deep_stack {
        use super::super::*;
        use crate::app::core::CoreState;
        use crate::command::test_support::{parse_command, run_deep_stack};
        use crate::kernel::error::Message;
        use crate::language::ArgString;

        const DEPTH: usize = 10_000;
        const PREFIX: &[u8] = b"bind-key x { ";
        const SUFFIX: &[u8] = b" }";
        const SOURCE: &[u8] = b"deep-\xfe.conf";
        const FLAGS: CmdParseFlags = CmdParseFlags::PARSE_ONLY.union(CmdParseFlags::NO_ALIAS);

        fn singleton(core: &CoreState, values: &mut [ArgValue], line: u32) -> CmdList {
            let command = parse_command(values, Some(Rc::from(SOURCE)), line, FLAGS)
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            list.append(command);
            list
        }

        fn wrap(core: &CoreState, child: Rc<CmdList>) -> Rc<CmdList> {
            Rc::new(singleton(
                core,
                &mut [ArgValue::from(c"bind-key"), ArgValue::from(c"x"), ArgValue::from(child)],
                17,
            ))
        }

        // Bottom-up construction keeps parser building out of print/copy/drop failures.
        fn chain(core: &CoreState, depth: usize, leaf: &[u8]) -> Rc<CmdList> {
            let mut list = Rc::new(singleton(
                core,
                &mut [ArgValue::from(c"send-keys"), ArgValue::String(ArgString::from(leaf))],
                23,
            ));
            for _ in 0..depth {
                list = wrap(core, list);
            }
            list
        }

        fn owned(list: Rc<CmdList>) -> CmdList {
            match Rc::try_unwrap(list) {
                Ok(list) => list,
                Err(_) => panic!("fixture list has one owner"),
            }
        }

        fn child(list: &CmdList) -> &CmdList {
            let Some(ArgValue::Commands(list)) = list.commands()[0]
                .args()
                .value(1)
            else {
                panic!("nested command argument retained");
            };
            list
        }

        /// Given moderately nested commands and groups, when printing all flags, then byte shape is unchanged.
        #[test]
        fn nested_print_shape() {
            run_deep_stack(concat!(module_path!(), "::nested_print_shape"), || {
                let core = crate::app::core::test_support::test_core();
                let mut list = owned(chain(&core, 64, b"leaf"));
                let mut same =
                    singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"same")], 24);
                list.append_all(&mut same);
                let mut other =
                    singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"other")], 25);
                list.start_group(
                    core.client_borrow()
                        .queue()
                        .list_groups(),
                );
                list.append_all(&mut other);
                let nested = [PREFIX.repeat(64), b"send-keys leaf".to_vec(), SUFFIX.repeat(64)].concat();
                for (flags, single, boundary) in [
                    (CmdListPrint::empty(), b" ; ".as_slice(), b" ;; ".as_slice()),
                    (CmdListPrint::ESCAPED, b" \\; ", b" \\;\\; "),
                    (CmdListPrint::NO_GROUPS, b" ; ", b" ; "),
                    (CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS, b" \\; ", b" \\; "),
                ] {
                    eprintln!("TRACE moderate print before flags={flags:?}");
                    let printed = list.print(flags);
                    eprintln!("TRACE moderate print after bytes={}", printed.len());
                    let expected =
                        [nested.as_slice(), single, b"send-keys same", boundary, b"send-keys other"].concat();
                    assert!(printed == expected, "moderate byte shape flags={flags:?}");
                }
            });
        }

        fn print_deep(flags: CmdListPrint) {
            let core = crate::app::core::test_support::test_core();
            eprintln!("TRACE list construct before depth={DEPTH}");
            let list = chain(&core, DEPTH, b"leaf");
            eprintln!("TRACE list construct after");
            eprintln!("TRACE deep print before flags={flags:?}");
            let printed = list.print(flags);
            eprintln!("TRACE deep print after bytes={}", printed.len());
            let leaf = b"send-keys leaf";
            assert_eq!(printed.len(), DEPTH * (PREFIX.len() + SUFFIX.len()) + leaf.len());
            assert!(printed.starts_with(&PREFIX.repeat(3)), "deep output prefix");
            assert!(printed.ends_with(&SUFFIX.repeat(3)), "deep output suffix");
            assert!(
                &printed[DEPTH * PREFIX.len()..DEPTH * PREFIX.len() + leaf.len()] == leaf,
                "deep output leaf"
            );
            eprintln!("TRACE printed list drop before");
            drop(list);
            eprintln!("TRACE printed list drop after");
        }

        /// Given a bottom-up deep list, when printing plainly, then output and cleanup fit the worker stack.
        #[test]
        fn deep_print_plain() {
            run_deep_stack(concat!(module_path!(), "::deep_print_plain"), || print_deep(CmdListPrint::empty()));
        }

        /// Given a bottom-up deep list, when printing escaped, then nested braces retain their byte shape.
        #[test]
        fn deep_print_escaped() {
            run_deep_stack(concat!(module_path!(), "::deep_print_escaped"), || {
                print_deep(CmdListPrint::ESCAPED)
            });
        }

        /// Given a bottom-up deep list, when ignoring groups, then the entire tree prints without recursion failure.
        #[test]
        fn deep_print_no_groups() {
            run_deep_stack(concat!(module_path!(), "::deep_print_no_groups"), || {
                print_deep(CmdListPrint::NO_GROUPS)
            });
        }

        /// Given a deep template tree, when copying, then substitutions, source metadata and group splits survive.
        #[test]
        fn deep_template_copy() {
            run_deep_stack(concat!(module_path!(), "::deep_template_copy"), || {
                let core = crate::app::core::test_support::test_core();
                eprintln!("TRACE copy construct before depth={DEPTH}");
                let mut original = owned(chain(&core, DEPTH, b"%1"));
                let mut same = singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"%1")], 24);
                original.append_all(&mut same);
                let mut other =
                    singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"tail")], 25);
                original.start_group(
                    core.client_borrow()
                        .queue()
                        .list_groups(),
                );
                original.append_all(&mut other);
                eprintln!("TRACE copy construct after");
                eprintln!("TRACE template copy before");
                let copy = original.copy_with_template(
                    core.client_borrow()
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                    &[BString::from(b"changed")],
                );
                eprintln!("TRACE template copy after");
                assert_eq!(
                    copy.commands()
                        .len(),
                    3
                );
                assert_eq!(copy.commands()[0].group(), copy.commands()[1].group());
                assert_ne!(copy.commands()[1].group(), copy.commands()[2].group());
                for (before, after) in original
                    .commands()
                    .iter()
                    .zip(copy.commands())
                {
                    assert_ne!(before.group(), after.group());
                    assert_eq!(before.file(), after.file());
                    assert_eq!(before.line(), after.line());
                    assert_eq!(after.parse_flags(), CmdParseFlags::empty());
                }
                let (mut before, mut after) = (&original, &copy);
                for _ in 0..DEPTH {
                    let (source, copied) = (&before.commands()[0], &after.commands()[0]);
                    assert_eq!(source.parse_flags(), FLAGS);
                    assert_eq!(copied.parse_flags(), CmdParseFlags::empty());
                    assert_eq!(copied.file(), Some(BStr::new(SOURCE)));
                    assert_eq!(copied.line(), 17);
                    assert_ne!(source.group(), copied.group());
                    assert_eq!(
                        source
                            .entry()
                            .name,
                        copied
                            .entry()
                            .name
                    );
                    (before, after) = (child(before), child(after));
                }
                assert_eq!(
                    before.commands()[0]
                        .args()
                        .string(0),
                    Some(BStr::new(b"%1"))
                );
                assert_eq!(
                    after.commands()[0]
                        .args()
                        .string(0),
                    Some(BStr::new(b"changed"))
                );
                assert_eq!(after.commands()[0].file(), Some(BStr::new(SOURCE)));
                assert_eq!(after.commands()[0].line(), 23);
                assert_eq!(after.commands()[0].parse_flags(), CmdParseFlags::empty());
                assert_eq!(
                    copy.commands()[1]
                        .args()
                        .string(0),
                    Some(BStr::new(b"changed"))
                );
                eprintln!("TRACE copied list drop before");
                drop(copy);
                drop(original);
                eprintln!("TRACE copied list drop after");
            });
        }

        /// Given an owned deep list, when dropping outside Rc, then nested argument destruction is stack safe.
        #[test]
        fn deep_owned_drop() {
            run_deep_stack(concat!(module_path!(), "::deep_owned_drop"), || {
                let core = crate::app::core::test_support::test_core();
                let list = owned(chain(&core, DEPTH, b"leaf"));
                eprintln!("TRACE owned drop before depth={DEPTH}");
                drop(list);
                eprintln!("TRACE owned drop after");
            });
        }

        /// Given a shared deep root and a Weak observer, when the final Rc drops, then the Weak is invalidated.
        #[test]
        fn deep_final_rc_drop() {
            run_deep_stack(concat!(module_path!(), "::deep_final_rc_drop"), || {
                let core = crate::app::core::test_support::test_core();
                let list = chain(&core, DEPTH, b"leaf");
                let weak = Rc::downgrade(&list);
                let other = Rc::clone(&list);
                eprintln!("TRACE nonfinal rc drop before depth={DEPTH}");
                drop(other);
                eprintln!("TRACE nonfinal rc drop after");
                assert!(
                    weak.upgrade()
                        .is_some()
                );
                assert_eq!(Rc::strong_count(&list), 1);
                eprintln!("TRACE final rc drop before");
                drop(list);
                eprintln!("TRACE final rc drop after");
                assert!(
                    weak.upgrade()
                        .is_none()
                );
            });
        }

        /// Given a deep bound list, removing its last binding releases the original allocation iteratively.
        #[test]
        fn deep_final_binding_drop() {
            run_deep_stack(concat!(module_path!(), "::deep_final_binding_drop"), || {
                let core = crate::app::core::test_support::test_core();
                let list = chain(&core, DEPTH, b"leaf");
                let weak = Rc::downgrade(&list);
                let key = crate::kernel::key::Key::from_char('x');
                core.client_borrow()
                    .bindings()
                    .add(
                        core.format_borrow()
                            .characters(),
                        b"deep",
                        key,
                        None,
                        false,
                        Some(list),
                    );
                assert_eq!(weak.strong_count(), 1);
                eprintln!("TRACE final binding drop before depth={DEPTH}");
                core.client_borrow()
                    .bindings()
                    .remove_binding(
                        core.format_borrow()
                            .characters(),
                        b"deep",
                        key,
                    );
                eprintln!("TRACE final binding drop after");
                assert!(
                    weak.upgrade()
                        .is_none()
                );
            });
        }

        /// Given diamond branches sharing an externally retained subtree, when roots drop, then only the last owner frees it.
        #[test]
        fn deep_shared_drop() {
            run_deep_stack(concat!(module_path!(), "::deep_shared_drop"), || {
                let core = crate::app::core::test_support::test_core();
                let retained = chain(&core, DEPTH, b"leaf");
                let weak = Rc::downgrade(&retained);
                let left = wrap(&core, Rc::clone(&retained));
                let right = wrap(&core, Rc::clone(&retained));
                let left_weak = Rc::downgrade(&left);
                let right_weak = Rc::downgrade(&right);
                let diamond = Rc::new(singleton(
                    &core,
                    &mut [
                        ArgValue::from(c"if-shell"),
                        ArgValue::from(c"-F"),
                        ArgValue::from(c"1"),
                        ArgValue::from(left),
                        ArgValue::from(right),
                    ],
                    29,
                ));
                eprintln!("TRACE diamond root drop before depth={DEPTH}");
                drop(diamond);
                eprintln!("TRACE diamond root drop after");
                assert!(
                    left_weak
                        .upgrade()
                        .is_none()
                );
                assert!(
                    right_weak
                        .upgrade()
                        .is_none()
                );
                assert!(
                    weak.upgrade()
                        .is_some()
                );
                assert_eq!(Rc::strong_count(&retained), 1);
                let mut node = retained.as_ref();
                for _ in 0..DEPTH {
                    assert_eq!(
                        node.commands()[0]
                            .entry()
                            .name,
                        c"bind-key"
                    );
                    node = child(node);
                }
                assert_eq!(node.print(CmdListPrint::empty()), b"send-keys leaf");
                eprintln!("TRACE retained subtree usable");
                eprintln!("TRACE retained final drop before");
                drop(retained);
                eprintln!("TRACE retained final drop after");
                assert!(
                    weak.upgrade()
                        .is_none()
                );
            });
        }
    }

    mod registered_commands {
        use crate::language::catalogue::registration::{CMD_TABLE, cmd_find};

        /// Given the command registry, when listing its names, then the fixed tmux order is unchanged.
        #[test]
        fn listing_keeps_the_registered_command_order() {
            // Given
            let expected = concat!(
                "attach-session bind-key break-pane capture-pane choose-buffer choose-client choose-tree ",
                "clear-history clear-prompt-history clock-mode command-prompt confirm-before copy-mode ",
                "customize-mode delete-buffer detach-client display-menu display-message display-popup ",
                "display-panes find-window has-session if-shell join-pane kill-pane kill-server kill-session ",
                "kill-window last-pane last-window link-window list-buffers list-clients list-commands ",
                "list-keys list-panes list-sessions list-windows load-buffer lock-client lock-server ",
                "lock-session move-pane move-window new-pane new-session new-window next-layout next-window ",
                "paste-buffer pipe-pane previous-layout previous-window refresh-client rename-session ",
                "rename-window resize-pane resize-window respawn-pane respawn-window rotate-window run-shell ",
                "save-buffer select-layout select-pane select-window send-keys send-prefix server-access ",
                "set-buffer set-environment set-hook set-option set-window-option show-buffer show-environment ",
                "show-hooks show-messages show-options show-prompt-history show-window-options source-file ",
                "split-window start-server suspend-client swap-pane swap-window switch-client switch-mode ",
                "unbind-key unlink-window wait-for",
            );

            // When
            let names: Vec<_> = CMD_TABLE
                .iter()
                .map(|entry| {
                    entry
                        .name
                        .to_bytes()
                })
                .collect();

            // Then
            let expected: Vec<_> = expected
                .as_bytes()
                .split(|byte| *byte == b' ')
                .collect();
            assert_eq!(names, expected, "command registry order changed");
        }

        /// Given the registered command table, when names and aliases are looked up,
        /// then each resolves to its original entry rather than an ambiguous prefix.
        #[test]
        fn names_and_aliases_resolve_to_every_registered_entry() {
            // Given
            for entry in CMD_TABLE {
                for name in [Some(entry.name), entry.alias]
                    .into_iter()
                    .flatten()
                {
                    // When
                    let found = cmd_find(name.to_bytes()).expect("registered command resolves");
                    // Then
                    assert!(std::ptr::eq(found, entry), "wrong entry for {name:?}");
                }
            }
        }
    }

    /// Given a raw source name with a NUL, when its text is parsed, then each command keeps the name up to the NUL.
    #[test]
    fn raw_source_and_nul_cut() {
        let core = crate::app::core::test_support::test_core();
        let mut input = crate::command::parser::CommandParseInput {
            file: Some(BString::from(b"file-\xff\0ignored")),
            line: 17,
            ..Default::default()
        };
        let list =
            crate::command::parser::parse_config(core.command_borrow(), b"list-keys ; list-keys", &mut input)
                .unwrap_or_else(|cause| {
                    panic!(
                        "command was rejected: {}",
                        cause
                            .message()
                            .escape_ascii()
                    )
                });
        for command in list.commands() {
            assert_eq!(command.file(), Some(BStr::new(b"file-\xff")));
            assert_eq!(command.line(), 17);
        }
    }

    #[test]
    fn captured_log_prefix_indices_and_raw_bytes() {
        let run_root = new_run_root();
        let output = run_child(&run_root);
        let log = child_log_bytes(&run_root);

        assert_eq!(
            output
                .status
                .code(),
            Some(0),
            "capture child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&log),
        );
        assert_eq!(log_messages(&log), expected_messages());

        std::fs::remove_dir_all(&run_root).expect("failed to clean cmd_log_argv capture directory");
    }

    #[test]
    fn capture_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        log_add_level();
        log_open(b"cmd-log-argv");
        log_fixture_argv();
    }

    fn log_fixture_argv() {
        let ascii = CString::new("foo").unwrap();
        let raw = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();
        let words = [ascii.as_bytes(), raw.as_bytes()];
        log_argv_bytes(words, c"cmd_pack_argv");
        log_argv_bytes(words, c"job_run:");
        log_argv_bytes([], c"args_copy");
    }

    fn expected_messages() -> Vec<Vec<u8>> {
        let ascii = b"foo".as_slice();
        let raw = b"caf\xe9 \xff".as_slice();
        [
            vis_line(b"cmd_pack_argv", 0, ascii),
            vis_line(b"cmd_pack_argv", 1, raw),
            vis_line(b"job_run:", 0, ascii),
            vis_line(b"job_run:", 1, raw),
        ]
        .into()
    }

    fn vis_line(prefix: &[u8], index: i32, value: &[u8]) -> Vec<u8> {
        let mut formatted = prefix.to_vec();
        formatted.extend_from_slice(b": argv[");
        formatted.extend_from_slice(
            index
                .to_string()
                .as_bytes(),
        );
        formatted.extend_from_slice(b"]=");
        formatted.extend_from_slice(value);
        vis_bytes(&formatted)
    }

    fn vis_bytes(src: &[u8]) -> Vec<u8> {
        assert!(!src.contains(&0), "fixture bytes must not contain NUL");
        let mut encoded = Vec::with_capacity(src.len());
        strvisx_into(&mut encoded, src, VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL);
        encoded
    }

    fn log_messages(log: &[u8]) -> Vec<Vec<u8>> {
        log.split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| {
                let space = line
                    .iter()
                    .position(|&byte| byte == b' ')
                    .expect("log line has no timestamp");
                line[space + 1..].to_vec()
            })
            .collect()
    }

    fn new_run_root() -> PathBuf {
        let run_root = Path::new(env!("SOMA_REPO_ROOT"))
            .join("_ref/tmp")
            .join(format!("cmd-log-argv-{}", std::process::id()));
        std::fs::create_dir_all(&run_root).expect("failed to create cmd_log_argv capture directory");
        run_root
    }

    fn run_child(run_root: &Path) -> std::process::Output {
        let executable = std::env::current_exe().expect("missing current unit-test executable");
        ProcessCommand::new("/usr/bin/timeout")
            .args(["--signal=TERM", "--kill-after=1s", "5s"])
            .arg(executable)
            .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .env("LC_ALL", "C")
            .current_dir(run_root)
            .output()
            .expect("failed to launch cmd_log_argv capture child")
    }

    fn child_log_bytes(run_root: &Path) -> Vec<u8> {
        std::fs::read_dir(run_root)
            .expect("failed to inspect cmd_log_argv capture directory")
            .map(|entry| {
                entry
                    .expect("failed to inspect cmd_log_argv capture artifact")
                    .path()
            })
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(LOG_PREFIX))
            })
            .map(|path| std::fs::read(path).expect("failed to read cmd_log_argv capture log"))
            .unwrap_or_default()
    }

    /// Template, lookup and argv cases kept from the differential run
    /// against the C-shaped `cmd_template_replace`, `cmd_find` and
    /// `cmd_pack_argv`/`cmd_unpack_argv`/`cmd_stringify_argv`.
    mod replaced_algorithms {
        use super::cmd_find;
        use crate::kernel::error::Message;

        #[test]
        fn command_lookup() {
            let name = |name: &[u8]| {
                cmd_find(name)
                    .map(|entry| {
                        entry
                            .name
                            .to_bytes()
                    })
                    .map_err(|error| error.message())
            };
            assert_eq!(name(b"list-k"), Ok(&b"list-keys"[..]));
            assert_eq!(name(b"splitw"), Ok(&b"split-window"[..]));
            assert_eq!(name(b"new-window"), Ok(&b"new-window"[..]));
            assert_eq!(name(b"nothing"), Err(b"unknown command: nothing".to_vec()));
            assert_eq!(
                name(b"list-c"),
                Err(b"ambiguous command: list-c, could be: list-clients, list-commands".to_vec())
            );
            let everything = name(b"").expect_err("an empty name matches every command");
            assert!(everything.starts_with(b"ambiguous command: , could be: attach-session, "));
            assert!(everything.ends_with(b", wait-for"));
        }
    }

    /// Behaviour pinned across the change of the command and command-list
    /// representation.
    ///
    /// Command strings and argvs go through the real parser (aliases, `;`,
    /// newlines, nested `{ }` blocks, argv `\;`), and every result is written
    /// down: each print form, every command's name, group, source, parse flags
    /// and printed text, the flag queries, and a template copy. Direct
    /// parser errors and the append / append-all / move operations follow.
    /// Group numbers come from a process-wide counter, so they are recorded as
    /// the order in which each group was first seen. The transcript is long, so
    /// only its hash is kept; a mismatch prints it.
    mod snapshot {
        use std::collections::HashMap;
        use std::ffi::CStr;
        use std::fmt::Write as _;
        use std::rc::Rc;

        use super::super::*;
        use crate::app::core::CoreState;
        use crate::app::role::server::tests::message::global_options_guard;
        use crate::command::parser::CommandParseInput;
        use crate::command::test_support::parse_command;
        use crate::config::options::{OPTIONS_TABLE, OptionStore};
        use crate::kernel::error::Message;
        use crate::language::ArgString;

        /// Recorded from the TAILQ-based `Command`/`CmdList` implementation.
        const SNAPSHOT_HASH: u64 = 7_502_695_116_266_572_114;

        const SOURCES: &[&CStr] = &[
            c"",
            c"display-message hi",
            c"display-message a ; display-message b",
            c"display-message a\ndisplay-message b ; list-keys\n\nkill-server",
            c"bind-key -n x { display-message hi ; list-keys }",
            c"bind x { if-shell -F 1 { display-message a ; display-message b } { run-shell -C { list-keys } } }",
            c"if-shell -F 1 { display-message yes } { display-message no } ; list-keys",
            c"new-window -n name 'echo hi' ; select-window -t0",
            c"splitp -h",
            c"info",
            c"choose-window -Z ; server-info",
            c"multi ; kill-server",
            c"multi\nmulti",
            c"lsk -T root",
            c"list-k",
            c"s",
            c"unknown-command",
            c"display-message -Q",
            c"kill-server extra",
            c"confirm-before -p 'ok?' 'kill-server'",
            c"set-option -g @x \"a b\" ; set-option -g @y 'it''s'",
            c"display-message '%1' %2 \"%%\" '%%%'",
            c"display-message {",
            c"start-server ; lock-server ; list-keys",
            c"attach-session ; detach-client",
        ];

        /// Parse input variants: file and line, one group, and no aliases.
        const INPUTS: &[(CmdParseFlags, Option<&CStr>, u32)] = &[
            (CmdParseFlags::empty(), Some(c"test.conf"), 7),
            (CmdParseFlags::ONE_GROUP, None, 0),
            (CmdParseFlags::NO_ALIAS, None, 3),
        ];

        enum Word {
            Text(&'static [u8]),
            Commands(&'static CStr),
        }
        use Word::{Commands, Text};

        const ARGVS: &[&[Word]] = &[
            &[Text(b"display-message"), Text(b"a;"), Text(b"list-keys")],
            &[Text(b"display-message"), Text(b"a\\;"), Text(b"b")],
            &[Text(b"display-message"), Text(b"a"), Text(b";"), Text(b"kill-server")],
            &[Text(b"new-window"), Text(b";"), Text(b";")],
            &[Text(b"splitp"), Text(b";"), Text(b"multi")],
            &[Text(b"if-shell"), Text(b"-F"), Text(b"1"), Commands(c"display-message x ; list-keys")],
            &[Text(b"bind-key"), Text(b"x"), Commands(c"display-message '%1'"), Text(b";"), Text(b"list-keys")],
        ];

        /// Every command-entry flag the queue and client ask lists about.
        const FLAGS: &[CmdEntryFlags] = &[
            CmdEntryFlags::START_SERVER,
            CmdEntryFlags::READ_ONLY,
            CmdEntryFlags::AFTER_HOOK,
            CmdEntryFlags::CLIENT_C_FLAG,
            CmdEntryFlags::CLIENT_T_FLAG,
            CmdEntryFlags::CLIENT_CAN_FAIL,
        ];

        /// FNV-1a: a fixed, dependency-free digest of the transcript.
        fn digest(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // Wraps like C: FNV-1a multiplies modulo 2^64.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        fn shown(text: &[u8]) -> String {
            text.escape_ascii()
                .to_string()
        }

        /// Group numbers in the order they were first seen.
        #[derive(Default)]
        struct Groups(HashMap<u32, usize>);

        impl Groups {
            fn name(&mut self, group: u32) -> usize {
                let next = self
                    .0
                    .len();
                *self
                    .0
                    .entry(group)
                    .or_insert(next)
            }
        }

        /// Server options holding the default `command-alias` plus one alias
        /// that expands to two commands.
        fn alias_options(options: &mut OptionStore) {
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "command-alias")
                .expect("command-alias is in the options table");
            options
                .set_default(table, None)
                .array_set(b"100", b"multi=display-message m1 ; display-message m2", false)
                .expect("the test alias is accepted");
        }

        // --- the representation-specific half of the harness ---

        /// A single parsed command, or the parse error.
        fn parse_one(words: &[&CStr]) -> std::result::Result<Command, String> {
            let mut values: Vec<ArgValue> = words
                .iter()
                .map(|word| ArgValue::from(*word))
                .collect();
            let file = Some(Rc::from(b"one.conf".as_slice()));
            parse_command(&mut values, file, 11, CmdParseFlags::empty()).map_err(|cause| {
                cause
                    .message()
                    .escape_ascii()
                    .to_string()
            })
        }

        // --- end of the representation-specific half ---

        fn describe(out: &mut String, list: &CmdList, groups: &mut Groups) {
            for flags in [
                CmdListPrint::empty(),
                CmdListPrint::ESCAPED,
                CmdListPrint::NO_GROUPS,
                CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS,
            ] {
                // The transcript digest keeps the numeric flag values.
                writeln!(out, "  print {}: {}", flags.bits(), shown(&list.print(flags))).unwrap();
            }
            for command in list.commands() {
                let file = command
                    .file()
                    .map_or_else(|| "(null)".to_owned(), |file| shown(file));
                writeln!(
                    out,
                    "  command {} group {} source {}:{} flags {}: {}",
                    shown(
                        command
                            .entry()
                            .name
                            .to_bytes()
                    ),
                    groups.name(command.group()),
                    file,
                    command.line(),
                    command
                        .parse_flags()
                        .bits(),
                    shown(&command.print(&list.utf8)),
                )
                .unwrap();
            }
            let all: Vec<_> = FLAGS
                .iter()
                .map(|&flag| i32::from(list.all_have(flag)))
                .collect();
            let any: Vec<_> = FLAGS
                .iter()
                .map(|&flag| i32::from(list.any_have(flag)))
                .collect();
            writeln!(out, "  all {all:?} any {any:?}").unwrap();
        }

        /// The list, then its template copy, then the list again to show the
        /// copy left it alone.
        fn describe_with_copy(core: &CoreState, out: &mut String, list: &CmdList) {
            let mut groups = Groups::default();
            describe(out, list, &mut groups);
            let template = [BString::from(b"X"), BString::from(b"Y'")];
            let copy = list.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &template,
            );
            writeln!(out, " copy:").unwrap();
            describe(out, &copy, &mut groups);
            writeln!(out, " after copy:").unwrap();
            describe(out, list, &mut groups);
        }

        fn record_result(core: &CoreState, out: &mut String, result: Result<Rc<CmdList>>) {
            match result {
                Ok(list) => describe_with_copy(core, out, &list),
                Err(error) => writeln!(
                    out,
                    " error: {}",
                    error
                        .message()
                        .escape_ascii()
                )
                .unwrap(),
            }
        }

        fn record_sources(core: &CoreState, out: &mut String) {
            for &(flags, file, line) in INPUTS {
                for source in SOURCES {
                    let mut input = CommandParseInput {
                        flags,
                        file: file.map(|file| BString::from(file.to_bytes())),
                        line,
                        ..Default::default()
                    };
                    let result = crate::command::parser::parse(
                        core.command_borrow(),
                        source.to_bytes(),
                        Some(&mut input),
                    );
                    writeln!(out, "source {} {:?}:", flags.bits(), source).unwrap();
                    record_result(core, out, result);
                }
            }
        }

        fn record_argvs(core: &CoreState, out: &mut String) {
            for argv in ARGVS {
                let mut shown = Vec::new();
                let mut values = Vec::new();
                for word in *argv {
                    match word {
                        Text(bytes) => {
                            shown.push(
                                bytes
                                    .escape_ascii()
                                    .to_string(),
                            );
                            values.push(ArgValue::String(ArgString::from(*bytes)));
                        }
                        Commands(source) => {
                            shown.push(format!(
                                "{{ {} }}",
                                source
                                    .to_str()
                                    .unwrap()
                            ));
                            values.push(ArgValue::from(parsed(core, source)));
                        }
                    }
                }
                writeln!(out, "argv {shown:?}:").unwrap();
                let result = crate::command::parser::parse_arguments(core.command_borrow(), &values, None);
                drop(values);
                record_result(core, out, result);
            }
        }

        fn record_single_commands(core: &CoreState, out: &mut String) {
            let cases: &[&[&CStr]] = &[
                &[],
                &[c"s"],
                &[c"nothing-like-this"],
                &[c"display-message", c"-Q"],
                &[c"kill-server", c"extra"],
                &[c"bind-key", c"-T"],
                &[c"list-keys", c"-T", c"root"],
                &[c"splitp", c"-h"],
            ];
            for words in cases {
                match parse_one(words) {
                    Err(cause) => writeln!(out, "one {words:?}: error {cause}").unwrap(),
                    Ok(command) => {
                        let mut list = CmdList::new(
                            core.client_borrow()
                                .queue()
                                .list_groups(),
                            core.mux_borrow()
                                .widths(),
                        );
                        list.append(command);
                        writeln!(out, "one {words:?}:").unwrap();
                        describe_with_copy(core, out, &list);
                    }
                }
            }
        }

        fn parsed(core: &CoreState, source: &CStr) -> Rc<CmdList> {
            let Ok(list) = crate::command::parser::parse(core.command_borrow(), source.to_bytes(), None) else {
                panic!("the test source parses");
            };
            list
        }

        fn parsed_owned(core: &CoreState, source: &CStr) -> CmdList {
            match Rc::try_unwrap(parsed(core, source)) {
                Ok(list) => list,
                Err(_) => panic!("the parsed list has no other owner"),
            }
        }

        fn record_list_operations(core: &CoreState, out: &mut String) {
            let mut groups = Groups::default();
            let clients = core.client_borrow();

            // append-all takes the commands into the target's group.
            let mut target = parsed_owned(core, c"display-message t1\ndisplay-message t2");
            let mut from = parsed_owned(core, c"list-keys\nkill-server ; lock-server");
            target.append_all(&mut from);
            writeln!(out, "append-all target:").unwrap();
            describe(out, &target, &mut groups);
            writeln!(out, "append-all source:").unwrap();
            describe(out, &from, &mut groups);

            // A move of a one-group list: its commands get a group of their own, then
            // the target starts another for whatever is appended next.
            let mut moved = parsed_owned(core, c"display-message m1\ndisplay-message m2");
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            target.append_all(&mut moved);
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            target.append(parse_one(&[c"list-buffers"]).unwrap());
            writeln!(out, "move target:").unwrap();
            describe(out, &target, &mut groups);
            writeln!(out, "move source:").unwrap();
            describe(out, &moved, &mut groups);

            // Appending to an emptied source uses the source's own group.
            let mut emptied = parsed_owned(core, c"display-message e");
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            target.append_all(&mut emptied);
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            emptied.append(parse_one(&[c"list-sessions"]).unwrap());
            emptied.append(parse_one(&[c"list-windows"]).unwrap());
            writeln!(out, "emptied source:").unwrap();
            describe(out, &emptied, &mut groups);

            writeln!(out, "final target:").unwrap();
            describe_with_copy(core, out, &target);
        }

        fn transcript() -> String {
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
            let mut out = String::new();
            {
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                alias_options(&mut options);
            }
            record_sources(&core, &mut out);
            record_argvs(&core, &mut out);
            record_single_commands(&core, &mut out);
            record_list_operations(&core, &mut out);
            out
        }

        #[test]
        fn parse_print_copy_and_list_operations_match_the_recorded_transcript() {
            let transcript = transcript();
            assert_eq!(
                digest(transcript.as_bytes()),
                SNAPSHOT_HASH,
                "command transcript changed:\n{transcript}"
            );
        }
    }

    /// Every registry entry, in table order, pinned across the change of the
    /// entry and table representation: name, description, alias, argument spec, usage,
    /// source and target specs, flags, and whether it has a handler.
    mod registry {
        use super::{CMD_TABLE, CommandSpec, CommandTargetSpec};
        use std::ffi::CStr;
        use std::fmt::Write as _;

        /// The recorded registry with command descriptions and help syntax.
        const REGISTRY_HASH: u64 = 16_566_029_194_851_152_694;

        fn digest(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // Wraps like C: FNV-1a multiplies modulo 2^64.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        fn text(value: Option<&CStr>) -> String {
            value.map_or_else(
                || "(null)".to_owned(),
                |value| {
                    value
                        .to_bytes()
                        .escape_ascii()
                        .to_string()
                },
            )
        }

        fn describe_flag(out: &mut String, label: &str, flag: &CommandTargetSpec) {
            write!(
                out,
                " {label}={}/{}/{:#x}",
                flag.flag
                    .unwrap_or(0),
                flag.r#type as u32,
                flag.flags
                    .bits()
            )
            .unwrap();
        }

        /// Every catalogue identity has a handler in the exhaustive dispatch match.
        fn describe(out: &mut String, entry: &CommandSpec) {
            // The recorded digest predates the unsigned bound; an unbounded count stays `-1` in the transcript.
            let upper = match entry
                .args
                .upper
            {
                u32::MAX => -1,
                bound => i64::from(bound),
            };
            write!(
                out,
                "{} alias={} template={} lower={} upper={} cb={} usage={} description={}",
                text(Some(entry.name)),
                text(entry.alias),
                text(Some(
                    entry
                        .args
                        .template
                )),
                entry
                    .args
                    .lower,
                upper,
                entry
                    .args
                    .cb
                    .is_some(),
                text(Some(entry.usage)),
                text(Some(entry.description)),
            )
            .unwrap();
            describe_flag(out, "source", &entry.source);
            describe_flag(out, "target", &entry.target);
            writeln!(
                out,
                " flags={:#x} exec=true",
                entry
                    .flags
                    .bits()
            )
            .unwrap();
        }

        fn transcript() -> String {
            let mut out = String::new();
            for entry in CMD_TABLE {
                describe(&mut out, entry);
            }
            out
        }

        #[test]
        fn every_entry_matches_the_recorded_registry() {
            let transcript = transcript();
            let hash = digest(transcript.as_bytes());
            assert_eq!(hash, REGISTRY_HASH, "registry changed ({hash}):\n{transcript}");
        }
    }

    mod copy_edges {
        use super::*;
        use crate::platform::log::log_close;
        use std::rc::Rc;
        use {
            super::super::{CmdList, CmdListPrint, TemplateCopier},
            crate::language::ArgValue,
            crate::queue::QueueStore,
        };

        fn singleton(core: &crate::app::core::CoreState, values: &mut [ArgValue]) -> CmdList {
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            list.append(parse_command(values, None, 0, CmdParseFlags::empty()).unwrap());
            list
        }

        /// Given two groups and a child block, when copied, then group allocation retains DFS preorder.
        #[test]
        fn group_order() {
            let core = crate::app::core::test_support::test_core();
            let clients = core.client_borrow();
            let child = Rc::new(singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"%1")]));
            let mut source = singleton(
                &core,
                &mut [ArgValue::from(c"bind-key"), ArgValue::from(c"x"), ArgValue::from(child)],
            );
            source.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            source.append(
                parse_command(&mut [ArgValue::from(c"kill-server")], None, 0, CmdParseFlags::empty()).unwrap(),
            );
            let before = clients
                .queue()
                .list_groups()
                .take();
            let copy = source.copy_with_template(
                clients
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &[BString::from(b"changed")],
            );
            // The list's initial id precedes the first command's differing group.
            assert_eq!(copy.commands()[0].group(), before + 2);
            let Some(ArgValue::Commands(child)) = copy.commands()[0]
                .args()
                .value(1)
            else {
                panic!("copied child block")
            };
            assert_eq!(child.commands()[0].group(), before + 3);
            assert_eq!(copy.commands()[1].group(), before + 4);
            assert_eq!(
                clients
                    .queue()
                    .list_groups()
                    .take(),
                before + 5
            );
            assert_eq!(copy.print(CmdListPrint::empty()), b"bind-key x { send-keys changed } ;; kill-server");
        }

        /// A slot-free copier and the queue state must consume the same group sequence.
        #[test]
        fn copier_shares_queue_store_issuer() {
            let core = crate::app::core::test_support::test_core();
            let state = QueueStore::new();
            let mut source = CmdList::new(
                state.list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            source.append(
                parse_command(&mut [ArgValue::from(c"kill-server")], None, 0, CmdParseFlags::empty()).unwrap(),
            );
            assert_eq!(source.group, 1);
            assert_eq!(
                state
                    .list_groups()
                    .take(),
                2
            );

            let copy = TemplateCopier::new(
                state.list_groups(),
                core.mux_borrow()
                    .widths(),
                &[],
            )
            .copy(&source);
            assert_eq!(copy.group, 3);
            assert_eq!(copy.commands()[0].group(), 3);
            assert_eq!(
                state
                    .list_groups()
                    .take(),
                4
            );
            assert_eq!(
                state
                    .list_groups()
                    .take(),
                5
            );
        }

        /// Every copied list retains the copying role's width table, not the source role's table.
        #[test]
        fn width_identity() {
            let source_core = crate::app::core::test_support::test_core();
            let child =
                Rc::new(singleton(&source_core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"%1")]));
            let source = singleton(
                &source_core,
                &mut [ArgValue::from(c"bind-key"), ArgValue::from(c"x"), ArgValue::from(child)],
            );
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let shares = Rc::strong_count(mux.widths());
            let copy = source.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                mux.widths(),
                &[BString::from(b"changed")],
            );
            assert!(Rc::ptr_eq(&copy.utf8, mux.widths()));
            let Some(ArgValue::Commands(child)) = copy.commands()[0]
                .args()
                .value(1)
            else {
                panic!("copied child block")
            };
            assert!(Rc::ptr_eq(&child.utf8, mux.widths()));
            assert_eq!(Rc::strong_count(mux.widths()), shares + 2);
            drop(copy);
            assert_eq!(Rc::strong_count(mux.widths()), shares);
        }

        /// Given enabled logging, when nested templates copy, then list entry and exit logs bracket Args logs.
        #[test]
        fn log_order() {
            let run_root = new_run_root();
            let output = ProcessCommand::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "language::cmd_list::tests::copy_edges::log_child",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("SOMA_CMD_COPY_LOG_CHILD", "1")
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .output()
                .unwrap();
            assert!(
                output
                    .status
                    .success(),
                "copy log child failed: {output:?}"
            );
            let log = child_log_bytes(&run_root);
            let expected: &[&[u8]] = &[
                b"cmd_list_copy: bind-key x { display-message \"%1\" ; kill-server }",
                b"args_copy: argv[0]=changed",
                b"cmd_list_copy: display-message \"%1\" ; kill-server",
                b"args_copy: argv[0]=changed",
                b"cmd_template_replace: %1 -> changed",
                b"args_copy: argv[0]=changed",
                b"cmd_list_copy: display-message changed ; kill-server",
                b"cmd_list_copy: bind-key x { display-message changed ; kill-server }",
            ];
            let expected: Vec<_> = expected
                .iter()
                .map(|line| vis_bytes(line))
                .collect();
            assert_eq!(log_messages(&log), expected);
            std::fs::remove_dir_all(run_root).unwrap();
        }

        /// Given the isolated logging child, when invoked, then only template-copy logs are captured.
        #[test]
        fn log_child() {
            if std::env::var_os("SOMA_CMD_COPY_LOG_CHILD").is_none() {
                return;
            }
            let core = crate::app::core::test_support::test_core();
            let source = crate::command::parser::parse(
                core.command_borrow(),
                b"bind-key x { display-message '%1' ; kill-server }",
                None,
            )
            .unwrap();
            log_add_level();
            log_open(b"cmd-log-argv");
            let copy = source.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &[BString::from(b"changed")],
            );
            log_close();
            assert_eq!(
                copy.print(CmdListPrint::empty()),
                b"bind-key x { display-message changed ; kill-server }"
            );
        }
    }
}

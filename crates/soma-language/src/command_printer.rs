use std::slice;

use soma_platform::command_words::args_escape_into;
use soma_text::width::width_table::WidthTable;

use super::arg_value::ArgValue;
use super::args::{ArgEntry, Args};
use super::cmd_list::{CmdList, CmdListPrint};
use super::command::Command;

/// One Args scope owns its C-string boundary, never the bytes of a nested list.
/// A resumable `args_print()` walk borrowing values and tracking only its own output's first NUL.
struct ArgsPrintFrame<'a> {
    utf8: &'a WidthTable,
    start: usize,
    first_nul: Option<usize>,
    command_space: bool,
    flags: slice::Iter<'a, ArgEntry>,
    flag_values: slice::Iter<'a, ArgValue>,
    flag: u8,
    last_optional: bool,
    flags_done: bool,
    values: slice::Iter<'a, ArgValue>,
}

impl<'a> ArgsPrintFrame<'a> {
    /// Ports `args_print()`'s first flag pass: groups valueless, non-optional flags with their repeats.
    /// Appends before any valued flags, preserving the original byte-order grouping.
    fn bare_flags(&mut self, args: &Args, out: &mut Vec<u8>) {
        // The bare group precedes valued flags, regardless of byte order.
        for entry in args.flag_entries() {
            if entry.optional_value()
                || !entry
                    .values()
                    .is_empty()
            {
                continue;
            }
            if self.is_empty(out) {
                out.push(b'-');
            }
            for _ in 0..entry.count() {
                self.bytes(out, &[entry.flag()]);
            }
        }
    }

    /// Ports `args_print()`'s valued/optional flag pass, then lends positional values in order.
    /// Emits flag prefixes and the optional-value closing `--`; `None` ends this argument scope.
    fn next_value(&mut self, out: &mut Vec<u8>) -> Option<&'a ArgValue> {
        while !self.flags_done {
            if let Some(value) = self
                .flag_values
                .next()
            {
                self.print_flag(out, self.flag);
                return Some(value);
            }
            match self
                .flags
                .next()
            {
                Some(entry) if entry.optional_value() => {
                    self.print_flag(out, entry.flag());
                    self.last_optional = true;
                }
                Some(entry)
                    if !entry
                        .values()
                        .is_empty() =>
                {
                    self.flag = entry.flag();
                    self.flag_values = entry
                        .values()
                        .iter();
                    self.last_optional = false;
                }
                Some(_) => {}
                None => {
                    self.flags_done = true;
                    if self.last_optional {
                        out.extend_from_slice(b" --");
                    }
                }
            }
        }
        self.values
            .next()
    }

    /// Restores `args_print()`'s C-string boundary, then removes an unused command/argument separator.
    /// Truncation belongs only to this scope, after all of its child frames have finished.
    fn finish(&self, out: &mut Vec<u8>) {
        if let Some(end) = self.first_nul {
            out.truncate(end);
        }
        if self.command_space && out.len() == self.start {
            out.pop();
        }
    }

    fn separate(&self, out: &mut Vec<u8>) {
        if !self.is_empty(out) {
            out.push(b' ');
        }
    }

    fn is_empty(&self, out: &[u8]) -> bool {
        matches!(out.get(self.start), None | Some(0))
    }

    /// Appends scope-owned bytes while remembering its first C-string terminator for final truncation.
    /// Nested lists append outside this method so their NUL boundaries stay independent.
    fn bytes(&mut self, out: &mut Vec<u8>, bytes: &[u8]) {
        if self
            .first_nul
            .is_none()
            && let Some(index) = bytes
                .iter()
                .position(|&byte| byte == 0)
        {
            self.first_nul = Some(out.len() + index);
        }
        out.extend_from_slice(bytes);
    }

    fn print_flag(&mut self, out: &mut Vec<u8>, flag: u8) {
        self.separate(out);
        self.bytes(out, &[b'-', flag]);
    }
}

/// Pending list/argument work or a closing brace in the iterative command-tree printer.
/// Borrowed list frames retain independent group flags; argument frames own their NUL boundary state.
enum PrintFrame<'a> {
    List {
        list: &'a CmdList,
        flags: CmdListPrint,
        index: usize,
    },
    Args(ArgsPrintFrame<'a>),
    CloseBlock,
}

/// All three print entry points share one buffer and a heap-backed path stack.
/// Ports the `cmd_list_print()`/`cmd_print()`/`args_print()` traversal without recursive child calls.
#[derive(Default)]
pub(super) struct CommandPrinter<'a> {
    out: Vec<u8>,
    frames: Vec<PrintFrame<'a>>,
}

impl<'a> CommandPrinter<'a> {
    /// Port of `cmd_list_print()`: renders an entire list with the requested group/separator flags.
    /// Nested lists use their own default flags, and rendering does not change command ownership.
    pub(super) fn list(list: &'a CmdList, flags: CmdListPrint) -> Vec<u8> {
        let mut printer = Self::default();
        printer
            .frames
            .push(PrintFrame::List {
                list,
                flags,
                index: 0,
            });
        printer.finish()
    }

    /// Port of `cmd_print()`: renders the canonical name and its escaped arguments into owned bytes.
    pub(super) fn command(command: &'a Command, utf8: &'a WidthTable) -> Vec<u8> {
        let mut printer = Self::default();
        printer.start_command(command, utf8);
        printer.finish()
    }

    /// Port of `args_print()`: renders only arguments, without a leading command-name separator.
    pub(super) fn arguments(args: &'a Args, utf8: &'a WidthTable) -> Vec<u8> {
        let mut printer = Self::default();
        printer.start_args(args, utf8, false);
        printer.finish()
    }

    /// Starts an `args_print()` scope at the current buffer end and emits its valueless flag group.
    /// `command_space` marks the preceding name separator for removal if this scope prints nothing.
    ///
    /// # Panics
    /// Panics if the newly pushed frame is not the argument scope, an internal stack invariant.
    fn start_args(&mut self, args: &'a Args, utf8: &'a WidthTable, command_space: bool) {
        // Establish the frame in its slot before output mutates its scope state.
        self.frames
            .push(PrintFrame::Args(ArgsPrintFrame {
                utf8,
                start: self
                    .out
                    .len(),
                first_nul: None,
                command_space,
                flags: args
                    .flag_entries()
                    .iter(),
                flag_values: [].iter(),
                flag: 0,
                last_optional: false,
                flags_done: false,
                values: args
                    .values()
                    .iter(),
            }));
        let PrintFrame::Args(scope) = self
            .frames
            .last_mut()
            .expect("a frame was just pushed")
        else {
            unreachable!("the newly pushed frame is an Args scope");
        };
        scope.bare_flags(args, &mut self.out);
    }

    /// Starts `cmd_print()`'s name-then-arguments traversal, appending the canonical name unchanged.
    fn start_command(&mut self, command: &'a Command, utf8: &'a WidthTable) {
        self.out
            .extend_from_slice(
                command
                    .entry()
                    .name
                    .as_bytes(),
            );
        self.out
            .push(b' ');
        self.start_args(command.args(), utf8, true);
    }

    /// Emits `cmd_list_print()`'s separator, doubling group boundaries unless `NO_GROUPS` suppresses them.
    /// `ESCAPED` affects only this list's separator bytes, not nested lists' contents.
    fn separator(&mut self, flags: CmdListPrint, group_changes: bool) {
        let double = group_changes && !flags.contains(CmdListPrint::NO_GROUPS);
        let separator: &[u8] = match (flags.contains(CmdListPrint::ESCAPED), double) {
            (false, false) => b" ; ",
            (false, true) => b" ;; ",
            (true, false) => b" \\; ",
            (true, true) => b" \\;\\; ",
        };
        self.out
            .extend_from_slice(separator);
    }

    /// Completes the print worklist depth-first, preserving `args_print_add_value()`'s separator order.
    /// Finishes each argument scope before its closing brace; all frames borrow the unchanged source tree.
    fn finish(mut self) -> Vec<u8> {
        // Step 1: resume the innermost scope, keeping parent state in place while children print.
        while let Some(frame) = self
            .frames
            .last_mut()
        {
            match frame {
                PrintFrame::List {
                    list,
                    flags,
                    index,
                } => {
                    let commands = list.commands();
                    let Some(command) = commands.get(*index) else {
                        self.frames
                            .pop();
                        continue;
                    };
                    let previous = *index;
                    *index += 1;
                    let (flags, utf8) = (*flags, list.widths());
                    if previous != 0 {
                        self.separator(flags, commands[previous - 1].group() != command.group());
                    }
                    self.start_command(command, utf8);
                }
                PrintFrame::Args(scope) => {
                    let Some(value) = scope.next_value(&mut self.out) else {
                        scope.finish(&mut self.out);
                        self.frames
                            .pop();
                        continue;
                    };
                    // Even None receives its separator before its kind is inspected.
                    scope.separate(&mut self.out);
                    let utf8 = scope.utf8;
                    self.print_value(value, utf8);
                }
                PrintFrame::CloseBlock => {
                    self.out
                        .extend_from_slice(b" }");
                    self.frames
                        .pop();
                }
            }
        }
        // Step 2: return only after each scope has applied its own NUL and separator boundary.
        self.out
    }

    /// Emits one `args_print_add_value()` payload after its separator, or schedules its borrowed block.
    /// Child scopes retain their own NUL boundaries; no completed child output is scanned or recopied.
    fn print_value(&mut self, value: &'a ArgValue, utf8: &'a WidthTable) {
        match value {
            ArgValue::String(string) => {
                // Escaping encodes NUL; quoting and complete UTF-8 characters cannot introduce it.
                args_escape_into(utf8, string, &mut self.out);
            }
            ArgValue::None => {}
            ArgValue::Commands(list) => {
                self.out
                    .extend_from_slice(b"{ ");
                self.frames
                    .push(PrintFrame::CloseBlock);
                self.frames
                    .push(PrintFrame::List {
                        list,
                        flags: CmdListPrint::empty(),
                        index: 0,
                    });
            }
        }
    }
}

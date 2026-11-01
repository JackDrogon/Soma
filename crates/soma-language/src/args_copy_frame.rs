use bstr::BString;
use soma_platform::command_words::template_replace;
use soma_platform::log::logger::log_argv_bytes;

use super::arg_string::ArgString;
use super::arg_value::ArgValue;
use super::args::{ArgEntry, Args};
use super::cmd_list::CmdList;

/// Where an Args copy has got to: each flag's values in byte order, then the positional values.
/// The explicit cursor replaces `args_copy()`'s local iterators and only borrows the source entries.
enum CopyCursor<'a> {
    Flag {
        index: usize,
        entry: &'a ArgEntry,
        next: usize,
    },
    Value(usize),
}

/// Suspends an Args copy at a block edge; the list copier supplies that child's copy.
///
/// The list copier pushes and pops one of these for every nested block, so it
/// holds only its source and cursor; the destination Args stays in its command.
/// Implements the resumable part of `args_copy()` without recursively copying child lists.
pub(super) struct ArgsCopyFrame<'a> {
    source: &'a Args,
    cursor: CopyCursor<'a>,
}

impl<'a> ArgsCopyFrame<'a> {
    /// Starts copying into an empty destination, reserving its positional storage once.
    /// Port of `args_copy()`'s setup; logs replacement words before rebuilding flags.
    pub(super) fn new(args: &'a Args, copy: &mut Args, words: &[BString]) -> Self {
        log_argv_bytes(
            words
                .iter()
                .map(|word| word.as_slice()),
            "args_copy",
        );
        copy.values_mut()
            .reserve(
                args.values()
                    .len(),
            );
        let mut frame = Self {
            source: args,
            cursor: CopyCursor::Value(0),
        };
        frame.enter_flag(copy, 0);
        frame
    }

    /// Ports `args_copy_copy_value()`: expands and stores words until a command block needs its own copy.
    /// Returns the borrowed child for the list copier, or `None` when this argument scope is complete.
    pub(super) fn next_child(&mut self, copy: &mut Args, words: &[BString]) -> Option<&'a CmdList> {
        // Step 1: copy scalar values in source order, suspending only at a block edge.
        while let Some(value) = self.next_value(copy) {
            let copied = match value {
                ArgValue::None => ArgValue::None,
                ArgValue::String(string) => ArgValue::String(expand_template_word(string, words)),
                ArgValue::Commands(list) => return Some(list),
            };
            self.accept(copy, copied);
        }
        // Step 2: signal completion only after all flag and positional destinations are filled.
        None
    }

    /// Stores the copy of the value `next_value` last returned.
    /// The cursor selects its destination; flag copies record one occurrence per stored value.
    pub(super) fn accept(&mut self, copy: &mut Args, value: ArgValue) {
        match self.cursor {
            CopyCursor::Flag {
                entry,
                ..
            } => copy.set(entry.flag(), Some(value), false),
            CopyCursor::Value(_) => copy
                .values_mut()
                .push(value),
        }
    }

    /// Moves on to `next`, rebuilding a valueless flag's count at once, or to
    /// the positional values once no flag is left.
    /// Ports `args_copy()`'s flag walk; rebuilt flags intentionally discard the optional-value mark.
    fn enter_flag(&mut self, copy: &mut Args, index: usize) {
        let Some(entry) = self
            .source
            .flag_entries()
            .get(index)
        else {
            self.cursor = CopyCursor::Value(0);
            return;
        };
        if entry
            .values()
            .is_empty()
        {
            for _ in 0..entry.count() {
                copy.set(entry.flag(), None, false);
            }
        }
        self.cursor = CopyCursor::Flag {
            index,
            entry,
            next: 0,
        };
    }

    /// Advances `args_copy()`'s ordered flag/value walk, rebuilding valueless flag counts on entry.
    /// Returns `None` after the last positional value; the returned borrow belongs to the source.
    fn next_value(&mut self, copy: &mut Args) -> Option<&'a ArgValue> {
        loop {
            match self.cursor {
                CopyCursor::Flag {
                    index,
                    entry,
                    ref mut next,
                } => {
                    if let Some(value) = entry
                        .values()
                        .get(*next)
                    {
                        *next += 1;
                        return Some(value);
                    }
                    self.enter_flag(copy, index + 1);
                }
                CopyCursor::Value(ref mut next) => {
                    let value = self
                        .source
                        .values()
                        .get(*next)?;
                    *next += 1;
                    return Some(value);
                }
            }
        }
    }
}

/// Applies `args_copy_copy_value()`'s numbered substitutions to a shared word in replacement order.
/// Each result may introduce the next placeholder, so absence is checked again for every replacement.
fn expand_template_word(string: &ArgString, words: &[BString]) -> ArgString {
    let mut expanded = string.clone();
    for (index, word) in (1..).zip(words) {
        if !expanded.contains(&b'%') {
            continue;
        }
        expanded = ArgString::from(template_replace(&expanded, word, index));
    }
    expanded
}

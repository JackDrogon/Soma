//! Command-context adapters for pure argument values.

use crate::command::CommandBorrow;
use crate::kernel::error::NumberRefusal;
use crate::kernel::number::{parse_number, parse_number_or_percentage};
use crate::kernel::queue_item::QueueItemId;
use crate::language::Args;
use crate::mux::layout::LayoutArguments;

/// Port of `args_strtonum_and_expand()`: expands the last flag value against the queued target.
/// Missing/valueless flags return `Missing` before expansion; invalid or out-of-range results are refused.
pub(crate) fn number_and_expand(
    args: &Args,
    command: CommandBorrow<'_>,
    item: QueueItemId,
    flag: u8,
    min_value: i64,
    max_value: i64,
) -> std::result::Result<i64, NumberRefusal> {
    let value = args.number_text(flag, NumberRefusal::Missing)?;
    let expanded = crate::format::format_single_from_target(command.formats(), item, value);
    parse_number(&expanded, min_value, max_value)
}

/// Expands the number (after removing a trailing `%`) against the queued target.
/// Unlike `Args::percentage`, an empty value keeps the legacy "invalid" error.
/// Port of `args_percentage_and_expand()`; absence/valueless flags are refused before format expansion.
pub(crate) fn percentage_and_expand(
    args: &Args,
    command: CommandBorrow<'_>,
    item: QueueItemId,
    flag: u8,
    min_value: i64,
    max_value: i64,
    current_value: i64,
) -> std::result::Result<i64, NumberRefusal> {
    let value = args.number_text(flag, NumberRefusal::Empty)?;
    parse_number_or_percentage(value, min_value, max_value, current_value, |text| {
        crate::format::format_single_from_target(command.formats(), item, text).into()
    })
}

/// Borrowed command context for layout argument expansion at the layout's original read points.
pub(crate) struct CommandLayoutArguments<'a> {
    args: &'a Args,
    command: CommandBorrow<'a>,
    item: QueueItemId,
}

impl<'a> CommandLayoutArguments<'a> {
    /// Captures the command context without reading or expanding any argument values.
    pub(crate) fn new(args: &'a Args, command: CommandBorrow<'a>, item: QueueItemId) -> Self {
        Self {
            args,
            command,
            item,
        }
    }
}

impl LayoutArguments for CommandLayoutArguments<'_> {
    fn has_flag(&self, flag: u8) -> bool {
        self.args
            .flag_count(flag)
            != 0
    }

    fn percentage(
        &self,
        flag: u8,
        min_value: i64,
        max_value: i64,
        current_value: i64,
    ) -> std::result::Result<i64, NumberRefusal> {
        percentage_and_expand(self.args, self.command, self.item, flag, min_value, max_value, current_value)
    }

    fn number(&self, flag: u8, min_value: i64, max_value: i64) -> std::result::Result<i64, NumberRefusal> {
        number_and_expand(self.args, self.command, self.item, flag, min_value, max_value)
    }
}

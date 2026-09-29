use crate::app::server::server_messages_newest_first;
pub use crate::app::server_client::Client;
use crate::command::cmd_queue::CmdCtx;
use std::ptr::NonNull;

use crate::command::arguments::Args;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
pub use crate::format::FormatTree;
use crate::process::job::job_print_summary;
use crate::terminal::tty_term::{TERM_CAPABILITY_COUNT, TtyCode, tty_term_describe};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub const SHOW_MESSAGES_TEMPLATE: &[u8] = b"#{t/p:message_time}: #{message_text}";
pub static cmd_show_messages_entry: CommandEntry = CommandEntry {
    name: c"show-messages",
    alias: Some(c"showmsgs"),
    args: ArgumentParseSpec {
        template: c"JTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-JT] [-t target-client]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_show_messages_exec,
};
unsafe fn cmd_show_messages_terminals(arguments: &Args, ctx: &CmdCtx<'_, '_>, mut blank: i32) -> i32 {
    let mut tc: *mut Client = ctx.target_client();
    let mut n: u32 = 0;
    let target_term = if tc.is_null() {
        None
    } else {
        (*tc)
            .tty
            .term
            .as_deref()
            .map(NonNull::from)
    };
    n = 0 as u32;
    for term in ctx
        .core()
        .terms_newest_first()
    {
        if !(arguments.flag_count(b't') != 0 && !tc.is_null() && Some(term) != target_term) {
            let term = term.as_ref();
            if blank != 0 {
                ctx.print_data(b"");
                blank = 0 as i32;
            }
            let client_name = (&*term.tty).client_name();
            ctx.print_fmt(|message| {
                write!(message, "Terminal {n}: ");
                message.bytes(
                    term.name
                        .as_slice(),
                );
                message.bytes(b" for ");
                message.bytes(&client_name);
                write!(
                    message,
                    ", flags=0x{:x}:",
                    term.flags
                        .bits()
                );
            });
            n += 1;
            for code in 0..TERM_CAPABILITY_COUNT as u32 {
                ctx.print_data(&tty_term_describe(term, TtyCode(code)));
            }
        }
    }
    return (n != 0 as u32) as i32;
}
unsafe fn cmd_show_messages_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let mut done: i32 = 0;
    let mut blank: i32 = 0;
    blank = 0 as i32;
    done = blank;
    if arguments.flag_count(b'T') != 0 {
        blank = cmd_show_messages_terminals(arguments, ctx, blank);
        done = 1 as i32;
    }
    if arguments.flag_count(b'J') != 0 {
        let item = ctx.item_id();
        job_print_summary(ctx.io(), item, blank);
        done = 1 as i32;
    }
    if done != 0 {
        return Ok(CmdFlow::Normal);
    }
    let mut tree = FormatTree::from_target(ctx.core_handle(), ctx.item_id());
    // Formatting may run callbacks, so iterate an owned snapshot without borrowing server state.
    for message in server_messages_newest_first() {
        tree.add(b"message_text", |value| {
            value.bytes(
                message
                    .text
                    .as_slice(),
            )
        });
        tree.add(b"message_number", |value| write!(value, "{}", message.number));
        tree.add_time(
            b"message_time",
            message
                .time
                .tv_sec,
        );
        let expanded = tree.expand(SHOW_MESSAGES_TEMPLATE);
        ctx.print_data(&expanded);
    }
    Ok(CmdFlow::Normal)
}

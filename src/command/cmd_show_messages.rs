use crate::app::server::server_messages_newest_first;
pub use crate::app::server_client::client;
use crate::command::cmd_queue::{cmdq_get_target_client, cmdq_print_c_str, cmdq_print_data, cmdq_print_fmt};
use crate::format::{format_add, format_add_time, format_create_from_target, format_expand, format_free};
use crate::platform::libc_bindings::free;

use crate::command::arguments::Args;
use crate::command::arguments::args_has;
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::process::job::job_print_summary;
use crate::terminal::tty_term::{TERM_CAPABILITY_COUNT, terms_newest_first, tty_code_code, tty_term_describe};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const SHOW_MESSAGES_TEMPLATE: [::core::ffi::c_char; 37] = unsafe {
    ::core::mem::transmute::<[u8; 37], [::core::ffi::c_char; 37]>(*b"#{t/p:message_time}: #{message_text}\0")
};
pub static cmd_show_messages_entry: cmd_entry = cmd_entry {
    name: c"show-messages",
    alias: Some(c"showmsgs"),
    args: args_parse {
        template: c"JTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-JT] [-t target-client]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: legacy_exec!(cmd_show_messages_exec),
};
unsafe extern "C" fn cmd_show_messages_terminals(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut blank: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut n: u_int = 0;
    n = 0 as u_int;
    for term in terms_newest_first() {
        if !(args_has(args, 't' as u_char) != 0
            && !tc.is_null()
            && term
                != (*tc)
                    .tty
                    .term)
        {
            if blank != 0 {
                cmdq_print_data(item, b"");
                blank = 0 as ::core::ffi::c_int;
            }
            cmdq_print_fmt(item, |message| {
                write!(message, "Terminal {n}: ");
                message.c_str(
                    (*term)
                        .name
                        .as_ptr(),
                );
                message.bytes(b" for ");
                message.c_str((*(*(*term).tty).client).name);
                write!(
                    message,
                    ", flags=0x{:x}:",
                    (*term)
                        .flags
                        .bits()
                );
            });
            n = n.wrapping_add(1);
            for code in 0..TERM_CAPABILITY_COUNT as u32 {
                cmdq_print_data(item, &tty_term_describe(&*term, tty_code_code(code)));
            }
        }
    }
    return (n != 0 as u_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_show_messages_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut done: ::core::ffi::c_int = 0;
    let mut blank: ::core::ffi::c_int = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    blank = 0 as ::core::ffi::c_int;
    done = blank;
    if args_has(args, 'T' as u_char) != 0 {
        blank = cmd_show_messages_terminals(self_0, item, blank);
        done = 1 as ::core::ffi::c_int;
    }
    if args_has(args, 'J' as u_char) != 0 {
        job_print_summary(io, item, blank);
        done = 1 as ::core::ffi::c_int;
    }
    if done != 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    ft = format_create_from_target(io.core_handle(), item);
    // Formatting only reads the log, so borrowing it for the whole loop is safe.
    for message in server_messages_newest_first() {
        format_add(ft, c"message_text".as_ptr(), |value| {
            value.c_str(
                message
                    .text
                    .as_ptr(),
            )
        });
        format_add(ft, c"message_number".as_ptr(), |value| write!(value, "{}", message.number));
        format_add_time(
            ft,
            b"message_time\0".as_ptr() as *const ::core::ffi::c_char,
            message
                .time
                .tv_sec,
        );
        s = format_expand(ft, SHOW_MESSAGES_TEMPLATE.as_ptr());
        cmdq_print_c_str(item, s);
        free(s as *mut ::core::ffi::c_void);
    }
    format_free(ft);
    return cmd_retval::CMD_RETURN_NORMAL;
}

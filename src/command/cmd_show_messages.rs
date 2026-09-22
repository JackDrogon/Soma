use crate::app::server::server_messages_newest_first;
pub use crate::app::server_client::client;
use crate::command::cmd_queue::{
    cmdq_get_target_client, cmdq_print_c_str, cmdq_print_data, cmdq_print_fmt,
};
use crate::format::{
    format_add, format_add_tv, format_create_from_target, format_expand, format_free,
};
use crate::platform::libc_bindings::free;

pub use crate::command::arguments::args;
use crate::command::arguments::args_has;
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::process::job::job_print_summary;
use crate::terminal::tty_term::{
    tty_code_code, tty_term, tty_term_describe, tty_term_ncodes, tty_terms,
};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{u_char, u_int};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CMD_CLIENT_CANFAIL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const SHOW_MESSAGES_TEMPLATE: [::core::ffi::c_char; 37] = unsafe {
    ::core::mem::transmute::<[u8; 37], [::core::ffi::c_char; 37]>(
        *b"#{t/p:message_time}: #{message_text}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_show_messages_entry: cmd_entry = cmd_entry {
    name: b"show-messages\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"showmsgs\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"JTt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-JT] [-t target-client]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_AFTERHOOK | CMD_CLIENT_TFLAG | CMD_CLIENT_CANFAIL,
    exec: Some(
        cmd_show_messages_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_show_messages_terminals(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut blank: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut term: *mut tty_term = ::core::ptr::null_mut::<tty_term>();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    n = 0 as u_int;
    term = tty_terms.lh_first;
    while !term.is_null() {
        if !(args_has(args, 't' as u_char) != 0
            && !tc.is_null()
            && term != (*tc).tty.term as *mut tty_term)
        {
            if blank != 0 {
                cmdq_print_data(item, b"");
                blank = 0 as ::core::ffi::c_int;
            }
            cmdq_print_fmt(item, |message| {
                write!(message, "Terminal {n}: ");
                message.c_str((*term).name);
                message.bytes(b" for ");
                message.c_str((*(*(*term).tty).client).name);
                // Terminal flags are a signed `int` that `%x` printed unsigned.
                write!(message, ", flags=0x{:x}:", (*term).flags as u32);
            });
            n = n.wrapping_add(1);
            i = 0 as u_int;
            while i < tty_term_ncodes() {
                cmdq_print_c_str(item, tty_term_describe(term, tty_code_code(i)));
                i = i.wrapping_add(1);
            }
        }
        term = (*term).entry.le_next;
    }
    return (n != 0 as u_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_show_messages_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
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
        format_add(
            ft,
            b"message_text\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            message.text.as_ptr(),
        );
        format_add(
            ft,
            b"message_number\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            message.number,
        );
        // `format_add_tv` only reads the timestamp, so the log keeps its own.
        let mut time = message.time;
        format_add_tv(
            ft,
            b"message_time\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut time,
        );
        s = format_expand(ft, SHOW_MESSAGES_TEMPLATE.as_ptr());
        cmdq_print_c_str(item, s);
        free(s as *mut ::core::ffi::c_void);
    }
    format_free(ft);
    return cmd_retval::CMD_RETURN_NORMAL;
}

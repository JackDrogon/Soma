pub use crate::app::server_client::{client, key_event};
pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_event};
pub use crate::mux::session::session;
use crate::mux::window::window_pane_set_mode;
pub use crate::mux::window::{window_pane, winlink};
use crate::terminal::tty::tty_window_offset;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::mux::window::window_mode;
use crate::ui::window_clock::window_clock_mode;
use crate::ui::window_copy::{
    window_copy_mode, window_copy_pagedown, window_copy_pageup, window_copy_scroll,
    window_copy_set_line_numbers, window_copy_start_drag,
};

const _: [*const window_mode; 2] = [&raw const window_clock_mode, &raw const window_copy_mode];

use crate::command::arguments::args_has;
use crate::command::cmd::{cmd_get_args, cmd_get_entry, cmd_mouse_pane};
use crate::command::cmd_queue::{cmdq_get_source, cmdq_get_target};
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::key_code_type;
use crate::mux::window::window_pane_reset_mode_all;
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const CMD_READONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_TARGET_PANE_USAGE: [::core::ffi::c_char; 17] = unsafe {
    ::core::mem::transmute::<[u8; 17], [::core::ffi::c_char; 17]>(*b"[-t target-pane]\0")
};
#[unsafe(no_mangle)]
pub static mut cmd_copy_mode_entry: cmd_entry = cmd_entry {
    name: b"copy-mode\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"dekHMqSs:t:u\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-dekHMqSu] [-s src-pane] [-t target-pane]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 's' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK | CMD_READONLY,
    exec: Some(
        cmd_copy_mode_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_clock_mode_entry: cmd_entry = cmd_entry {
    name: b"clock-mode\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: CMD_TARGET_PANE_USAGE.as_ptr(),
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_copy_mode_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_copy_mode_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wp: *mut window_pane = (*target).wp;
    let mut swp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut tty_ox: u_int = 0;
    let mut tty_oy: u_int = 0;
    let mut tty_sx: u_int = 0;
    let mut tty_sy: u_int = 0;
    let mut line_numbers: ::core::ffi::c_int = 0;
    if args_has(args, 'q' as u_char) != 0 {
        window_pane_reset_mode_all(wp);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'M' as u_char) != 0 {
        wp = cmd_mouse_pane(
            &raw mut (*event).m,
            &raw mut s,
            ::core::ptr::null_mut::<*mut winlink>(),
        );
        if wp.is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if c.is_null() || (*c).session != s {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    if cmd_get_entry(self_0) == &raw const cmd_clock_mode_entry {
        window_pane_set_mode(
            wp,
            ::core::ptr::null_mut::<window_pane>(),
            &raw const window_clock_mode,
            item,
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<args>(),
        );
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 's' as u_char) != 0 {
        swp = (*source).wp;
    } else {
        swp = wp;
    }
    line_numbers = 1 as ::core::ffi::c_int;
    if !event.is_null()
        && ((*event).key & KEYC_MASK_KEY
            == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
            || (*event).key & KEYC_MASK_TYPE
                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
                && (*event).key & KEYC_MASK_TYPE
                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int)
    {
        line_numbers = 0 as ::core::ffi::c_int;
    }
    if window_pane_set_mode(
        wp,
        swp,
        &raw const window_copy_mode,
        item,
        ::core::ptr::null_mut::<cmd_find_state>(),
        args,
    ) == 0
    {
        window_copy_set_line_numbers(wp, line_numbers);
        if args_has(args, 'M' as u_char) != 0 {
            window_copy_start_drag(c, &raw mut (*event).m);
        }
    } else {
        window_copy_set_line_numbers(wp, line_numbers);
    }
    if args_has(args, 'u' as u_char) != 0 {
        window_copy_pageup(wp, 0 as ::core::ffi::c_int);
    }
    if args_has(args, 'd' as u_char) != 0 {
        window_copy_pagedown(wp, 0 as ::core::ffi::c_int, args_has(args, 'e' as u_char));
    }
    if args_has(args, 'S' as u_char) != 0 {
        tty_window_offset(
            &raw mut (*c).tty,
            &raw mut tty_ox,
            &raw mut tty_oy,
            &raw mut tty_sx,
            &raw mut tty_sy,
        );
        window_copy_scroll(
            wp,
            (*c).tty.mouse_slider_mpos,
            (*event).m.y,
            tty_oy,
            args_has(args, 'e' as u_char),
        );
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}

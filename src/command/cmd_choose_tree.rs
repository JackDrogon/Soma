use crate::app::server_client::server_client_how_many;
pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_set_mode;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::mux::window::window_mode;
use crate::ui::window_buffer::window_buffer_mode;
use crate::ui::window_client::window_client_mode;
use crate::ui::window_customize::window_customize_mode;
use crate::ui::window_panes::window_panes_mode;
use crate::ui::window_switch::window_switch_mode;
use crate::ui::window_tree::window_tree_mode;

const _: [*const window_mode; 6] = [
    &raw const window_buffer_mode,
    &raw const window_tree_mode,
    &raw const window_switch_mode,
    &raw const window_panes_mode,
    &raw const window_client_mode,
    &raw const window_customize_mode,
];

use crate::app::paste::paste_is_empty;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
pub use crate::platform::libc_bindings::{u_char, u_int};
use crate::ui::sort::{sort_order, sort_order_from_string};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_choose_tree_entry: cmd_entry = cmd_entry {
    name: b"choose-tree\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"F:f:GhK:kNO:rst:wyZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: Some(
            cmd_choose_tree_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-GhkNrswZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]\0"
        .as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(cmd_choose_tree_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
#[unsafe(no_mangle)]
pub static mut cmd_choose_client_entry: cmd_entry = cmd_entry {
    name: b"choose-client\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"F:f:hiK:kNO:rt:yZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: Some(
            cmd_choose_tree_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-hikNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]\0"
        .as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(cmd_choose_tree_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
#[unsafe(no_mangle)]
pub static mut cmd_choose_buffer_entry: cmd_entry = cmd_entry {
    name: b"choose-buffer\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"F:f:K:kNO:rt:yZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: Some(
            cmd_choose_tree_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-kNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]\0"
        .as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(cmd_choose_tree_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
#[unsafe(no_mangle)]
pub static mut cmd_customize_mode_entry: cmd_entry = cmd_entry {
    name: b"customize-mode\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"F:f:kNt:yZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-kNZ] [-F format] [-f filter] [-t target-pane]\0".as_ptr()
        as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_choose_tree_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_switch_mode_entry: cmd_entry = cmd_entry {
    name: b"switch-mode\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"F:kst:wZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: Some(
            cmd_choose_tree_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-kswZ] [-F format] [-t target-pane] [command]\0".as_ptr()
        as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_choose_tree_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_display_panes_entry: cmd_entry = cmd_entry {
    name: b"display-panes\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"displayp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"d:kNs:t:Z\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: Some(
            cmd_choose_tree_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-kNZ] [-d duration] [-s source-window] [-t target-pane] [template]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 's' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_choose_tree_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_choose_tree_args_parse(
    _args: *mut args,
    _idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe extern "C" fn cmd_choose_tree_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut mode: *const window_mode = ::core::ptr::null::<window_mode>();
    let mut order: sort_order = sort_order::SORT_ACTIVITY;
    order = sort_order_from_string(args_get(args, 'O' as u_char));
    if order.0 == sort_order::SORT_END.0 && args_has(args, 'O' as u_char) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if cmd_get_entry(self_0) == &raw const cmd_choose_buffer_entry {
        if paste_is_empty() != 0 {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        mode = &raw const window_buffer_mode;
    } else if cmd_get_entry(self_0) == &raw const cmd_choose_client_entry {
        if server_client_how_many() == 0 as u_int {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        mode = &raw const window_client_mode;
    } else if cmd_get_entry(self_0) == &raw const cmd_customize_mode_entry {
        mode = &raw const window_customize_mode;
    } else if cmd_get_entry(self_0) == &raw const cmd_switch_mode_entry {
        mode = &raw const window_switch_mode;
    } else if cmd_get_entry(self_0) == &raw const cmd_display_panes_entry {
        mode = &raw const window_panes_mode;
    } else {
        mode = &raw const window_tree_mode;
    }
    window_pane_set_mode(
        wp,
        ::core::ptr::null_mut::<window_pane>(),
        mode,
        item,
        target,
        args,
    );
    return cmd_retval::CMD_RETURN_NORMAL;
}

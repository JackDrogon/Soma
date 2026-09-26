use crate::app::core::CoreHandle;
use crate::app::server_client::server_client_remove_pane;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_fn::{
    server_kill_window, server_redraw_session, server_redraw_window, server_redraw_window_borders,
    server_status_session, server_unzoom_window,
};
use crate::command::arguments::args_percentage_and_expand;
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::config::options::options_set_parent;
use crate::events::events_fire_window;
use crate::mux::layout::{
    layout_assign_pane, layout_close_pane, layout_fix_offsets, layout_fix_panes, layout_get_tiled_cell,
    layout_insert_tile,
};
use crate::mux::resize::recalculate_sizes;
use crate::mux::session::session_select;
use crate::mux::window::{
    window_count_panes, window_fire_pane_moved, window_lost_pane, window_pane_get_pane_lines,
    window_pane_is_floating, window_redraw_active_switch, window_set_active_pane,
};
use crate::platform::libc_bindings::strtonum;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::screen_redraw::redraw_invalidate_scene;

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry, cmd_mouse_pane};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_current, cmdq_get_event, cmdq_get_source, cmdq_get_target,
};
pub use crate::mux::session::session;
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::{pane_lines, window, window_pane, window_panes_zindex, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub use crate::platform::libc_bindings::{INT_MAX, INT_MIN, UINT_MAX, u_char, u_int};
use crate::platform::libc_bindings::{free, strcmp};
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SPAWN_BEFORE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const SPAWN_FULLSIZE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const SPAWN_HORIZONTAL: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub static cmd_join_pane_entry: cmd_entry = cmd_entry {
    name: c"join-pane",
    alias: Some(c"joinp"),
    args: args_parse {
        template: c"bdfhvp:l:s:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhv] [-l size] [-s src-pane] [-t dst-pane]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: legacy_exec!(cmd_join_pane_exec),
};
pub static cmd_move_pane_entry: cmd_entry = cmd_entry {
    name: c"move-pane",
    alias: Some(c"movep"),
    args: args_parse {
        template: c"bdD::fhMvl:L::P:R::s:t:U::X:Y:z:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhMv] [-D lines] [-l size] [-L columns] [-P position] [-R columns] [-s src-pane] [-t dst-pane] [-U lines] [-X x-position] [-Y y-position] [-z z-index]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: legacy_exec!(cmd_join_pane_exec),
};
unsafe extern "C" fn cmd_join_pane_place(
    mut item: *mut cmdq_item,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut position: *const ::core::ffi::c_char,
) -> cmd_retval {
    let mut w: *mut window = (*wl).window;
    let mut lc: *mut layout_cell = (*wp).layout_cell;
    let mut owp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wx: ::core::ffi::c_int = (*w).sx as ::core::ffi::c_int;
    let mut wy: ::core::ffi::c_int = (*w).sy as ::core::ffi::c_int;
    let mut px: ::core::ffi::c_int = (*lc)
        .g
        .sx as ::core::ffi::c_int;
    let mut py: ::core::ffi::c_int = (*lc)
        .g
        .sy as ::core::ffi::c_int;
    let mut xoff: ::core::ffi::c_int = (*lc)
        .g
        .xoff;
    let mut yoff: ::core::ffi::c_int = (*lc)
        .g
        .yoff;
    let mut border: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
        border = 0 as ::core::ffi::c_int;
    }
    if strcmp(position, b"top-left\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xoff = border;
        yoff = border;
    } else if strcmp(position, b"top-centre\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strcmp(position, b"top-center\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xoff = (wx - px) / 2 as ::core::ffi::c_int;
        yoff = border;
    } else if strcmp(position, b"top-right\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xoff = wx - px - border;
        yoff = border;
    } else if strcmp(position, b"centre-left\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcmp(position, b"center-left\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xoff = border;
        yoff = (wy - py) / 2 as ::core::ffi::c_int;
    } else if strcmp(position, b"centre\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strcmp(position, b"center\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xoff = (wx - px) / 2 as ::core::ffi::c_int;
        yoff = (wy - py) / 2 as ::core::ffi::c_int;
    } else if strcmp(position, b"centre-right\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcmp(position, b"center-right\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xoff = wx - px - border;
        yoff = (wy - py) / 2 as ::core::ffi::c_int;
    } else if strcmp(position, b"bottom-left\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        xoff = border;
        yoff = wy - py - border;
    } else if strcmp(position, b"bottom-centre\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcmp(position, b"bottom-center\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xoff = (wx - px) / 2 as ::core::ffi::c_int;
        yoff = wy - py - border;
    } else if strcmp(position, b"bottom-right\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        xoff = wx - px - border;
        yoff = wy - py - border;
    } else if strcmp(position, b"top-left-centre\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcmp(position, b"top-left-center\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        xoff = wx / 4 as ::core::ffi::c_int - px / 2 as ::core::ffi::c_int;
        yoff = wy / 4 as ::core::ffi::c_int - py / 2 as ::core::ffi::c_int;
    } else if strcmp(position, b"top-right-centre\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcmp(position, b"top-right-center\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        xoff = 3 as ::core::ffi::c_int * wx / 4 as ::core::ffi::c_int - px / 2 as ::core::ffi::c_int;
        yoff = wy / 4 as ::core::ffi::c_int - py / 2 as ::core::ffi::c_int;
    } else if strcmp(position, b"bottom-left-centre\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcmp(position, b"bottom-left-center\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        xoff = wx / 4 as ::core::ffi::c_int - px / 2 as ::core::ffi::c_int;
        yoff = 3 as ::core::ffi::c_int * wy / 4 as ::core::ffi::c_int - py / 2 as ::core::ffi::c_int;
    } else if strcmp(position, b"bottom-right-centre\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcmp(position, b"bottom-right-center\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        xoff = 3 as ::core::ffi::c_int * wx / 4 as ::core::ffi::c_int - px / 2 as ::core::ffi::c_int;
        yoff = 3 as ::core::ffi::c_int * wy / 4 as ::core::ffi::c_int - py / 2 as ::core::ffi::c_int;
    } else if strcmp(position, b"front\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        if !(*wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*wp)
                .zentry
                .tqe_next)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_prev;
        } else {
            (*w).z_index
                .tqh_last = (*wp)
                .zentry
                .tqe_prev;
        }
        *(*wp)
            .zentry
            .tqe_prev = (*wp)
            .zentry
            .tqe_next;
        (*wp)
            .zentry
            .tqe_next = (*w)
            .z_index
            .tqh_first;
        if !(*wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*w)
                .z_index
                .tqh_first)
                .zentry
                .tqe_prev = &raw mut (*wp)
                .zentry
                .tqe_next;
        } else {
            (*w).z_index
                .tqh_last = &raw mut (*wp)
                .zentry
                .tqe_next;
        }
        (*w).z_index
            .tqh_first = wp;
        (*wp)
            .zentry
            .tqe_prev = &raw mut (*w)
            .z_index
            .tqh_first;
    } else if strcmp(position, b"back\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        if !(*wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*wp)
                .zentry
                .tqe_next)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_prev;
        } else {
            (*w).z_index
                .tqh_last = (*wp)
                .zentry
                .tqe_prev;
        }
        *(*wp)
            .zentry
            .tqe_prev = (*wp)
            .zentry
            .tqe_next;
        owp = (*w)
            .z_index
            .tqh_first;
        while !owp.is_null() {
            if window_pane_is_floating(owp) == 0 {
                break;
            }
            owp = (*owp)
                .zentry
                .tqe_next;
        }
        if !owp.is_null() {
            (*wp)
                .zentry
                .tqe_prev = (*owp)
                .zentry
                .tqe_prev;
            (*wp)
                .zentry
                .tqe_next = owp;
            *(*owp)
                .zentry
                .tqe_prev = wp;
            (*owp)
                .zentry
                .tqe_prev = &raw mut (*wp)
                .zentry
                .tqe_next;
        } else {
            (*wp)
                .zentry
                .tqe_next = ::core::ptr::null_mut::<window_pane>();
            (*wp)
                .zentry
                .tqe_prev = (*w)
                .z_index
                .tqh_last;
            *(*w)
                .z_index
                .tqh_last = wp;
            (*w).z_index
                .tqh_last = &raw mut (*wp)
                .zentry
                .tqe_next;
        }
    } else if strcmp(position, b"forward\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        owp = *(*((*wp)
            .zentry
            .tqe_prev as *mut window_panes_zindex))
            .tqh_last;
        if !owp.is_null() {
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = (*wp)
                    .zentry
                    .tqe_prev;
            } else {
                (*w).z_index
                    .tqh_last = (*wp)
                    .zentry
                    .tqe_prev;
            }
            *(*wp)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_next;
            (*wp)
                .zentry
                .tqe_prev = (*owp)
                .zentry
                .tqe_prev;
            (*wp)
                .zentry
                .tqe_next = owp;
            *(*owp)
                .zentry
                .tqe_prev = wp;
            (*owp)
                .zentry
                .tqe_prev = &raw mut (*wp)
                .zentry
                .tqe_next;
        }
    } else if strcmp(position, b"backward\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        owp = (*wp)
            .zentry
            .tqe_next;
        if !owp.is_null() && window_pane_is_floating(owp) != 0 {
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = (*wp)
                    .zentry
                    .tqe_prev;
            } else {
                (*w).z_index
                    .tqh_last = (*wp)
                    .zentry
                    .tqe_prev;
            }
            *(*wp)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_next;
            (*wp)
                .zentry
                .tqe_next = (*owp)
                .zentry
                .tqe_next;
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            } else {
                (*w).z_index
                    .tqh_last = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            }
            (*owp)
                .zentry
                .tqe_next = wp;
            (*wp)
                .zentry
                .tqe_prev = &raw mut (*owp)
                .zentry
                .tqe_next;
        }
    } else if strcmp(position, b"forward-loop\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        owp = *(*((*wp)
            .zentry
            .tqe_prev as *mut window_panes_zindex))
            .tqh_last;
        if !(*wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*wp)
                .zentry
                .tqe_next)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_prev;
        } else {
            (*w).z_index
                .tqh_last = (*wp)
                .zentry
                .tqe_prev;
        }
        *(*wp)
            .zentry
            .tqe_prev = (*wp)
            .zentry
            .tqe_next;
        if !owp.is_null() {
            (*wp)
                .zentry
                .tqe_prev = (*owp)
                .zentry
                .tqe_prev;
            (*wp)
                .zentry
                .tqe_next = owp;
            *(*owp)
                .zentry
                .tqe_prev = wp;
            (*owp)
                .zentry
                .tqe_prev = &raw mut (*wp)
                .zentry
                .tqe_next;
        } else {
            owp = (*w)
                .z_index
                .tqh_first;
            while !owp.is_null() {
                if window_pane_is_floating(owp) == 0 {
                    break;
                }
                owp = (*owp)
                    .zentry
                    .tqe_next;
            }
            if !owp.is_null() {
                (*wp)
                    .zentry
                    .tqe_prev = (*owp)
                    .zentry
                    .tqe_prev;
                (*wp)
                    .zentry
                    .tqe_next = owp;
                *(*owp)
                    .zentry
                    .tqe_prev = wp;
                (*owp)
                    .zentry
                    .tqe_prev = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            } else {
                (*wp)
                    .zentry
                    .tqe_next = ::core::ptr::null_mut::<window_pane>();
                (*wp)
                    .zentry
                    .tqe_prev = (*w)
                    .z_index
                    .tqh_last;
                *(*w)
                    .z_index
                    .tqh_last = wp;
                (*w).z_index
                    .tqh_last = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            }
        }
    } else if strcmp(position, b"backward-loop\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        owp = (*wp)
            .zentry
            .tqe_next;
        if !owp.is_null() && window_pane_is_floating(owp) != 0 {
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = (*wp)
                    .zentry
                    .tqe_prev;
            } else {
                (*w).z_index
                    .tqh_last = (*wp)
                    .zentry
                    .tqe_prev;
            }
            *(*wp)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_next;
            (*wp)
                .zentry
                .tqe_next = (*owp)
                .zentry
                .tqe_next;
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            } else {
                (*w).z_index
                    .tqh_last = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            }
            (*owp)
                .zentry
                .tqe_next = wp;
            (*wp)
                .zentry
                .tqe_prev = &raw mut (*owp)
                .zentry
                .tqe_next;
        } else {
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = (*wp)
                    .zentry
                    .tqe_prev;
            } else {
                (*w).z_index
                    .tqh_last = (*wp)
                    .zentry
                    .tqe_prev;
            }
            *(*wp)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_next;
            (*wp)
                .zentry
                .tqe_next = (*w)
                .z_index
                .tqh_first;
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*w)
                    .z_index
                    .tqh_first)
                    .zentry
                    .tqe_prev = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            } else {
                (*w).z_index
                    .tqh_last = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            }
            (*w).z_index
                .tqh_first = wp;
            (*wp)
                .zentry
                .tqe_prev = &raw mut (*w)
                .z_index
                .tqh_first;
        }
    } else {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown position: ");
            message.c_str(position);
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if xoff
        != (*lc)
            .g
            .xoff
        || yoff
            != (*lc)
                .g
                .yoff
    {
        (*lc)
            .g
            .xoff = xoff;
        (*lc)
            .g
            .yoff = yoff;
        layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    }
    redraw_invalidate_scene(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_join_pane_move(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) -> cmd_retval {
    let mut w: *mut window = (*wl).window;
    let mut lc: *mut layout_cell = (*wp).layout_cell;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut argval: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let flags: [::core::ffi::c_char; 4] = [
        'U' as ::core::ffi::c_char,
        'D' as ::core::ffi::c_char,
        'L' as ::core::ffi::c_char,
        'R' as ::core::ffi::c_char,
    ];
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: ::core::ffi::c_char = 0;
    let mut xoff: ::core::ffi::c_int = (*lc)
        .g
        .xoff;
    let mut yoff: ::core::ffi::c_int = (*lc)
        .g
        .yoff;
    let mut adjust: ::core::ffi::c_int = 0;
    let mut i: u_int = 0;
    let mut lines: pane_lines = window_pane_get_pane_lines(wp);
    if args_has(args, 'X' as u_char) != 0 {
        xoff = args_percentage_and_expand(
            core,
            args,
            'X' as u_char,
            -((*w).sx as ::core::ffi::c_int) as ::core::ffi::c_longlong,
            (*w).sx as ::core::ffi::c_longlong,
            (*w).sx as ::core::ffi::c_longlong,
            item,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"position ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if lines.0 != pane_lines::PANE_LINES_NONE.0 {
            xoff += 1 as ::core::ffi::c_int;
        }
    }
    if args_has(args, 'Y' as u_char) != 0 {
        yoff = args_percentage_and_expand(
            core,
            args,
            'Y' as u_char,
            -((*w).sy as ::core::ffi::c_int) as ::core::ffi::c_longlong,
            (*w).sy as ::core::ffi::c_longlong,
            (*w).sy as ::core::ffi::c_longlong,
            item,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"position ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if lines.0 != pane_lines::PANE_LINES_NONE.0 {
            yoff += 1 as ::core::ffi::c_int;
        }
    }
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[::core::ffi::c_char; 4]>()
            .wrapping_div(::core::mem::size_of::<::core::ffi::c_char>())
    {
        flag = flags[i as usize];
        if args_has(args, flag as u_char) != 0 {
            argval = args_get(args, flag as u_char);
            if argval.is_null() {
                argval = b"1\0".as_ptr() as *const ::core::ffi::c_char;
            }
            adjust = strtonum(
                argval,
                INT_MIN as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as ::core::ffi::c_int;
            if !errstr.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"offset ");
                    message.c_str(errstr);
                });
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if flag as ::core::ffi::c_int == 'U' as ::core::ffi::c_int {
                yoff -= adjust;
            } else if flag as ::core::ffi::c_int == 'D' as ::core::ffi::c_int {
                yoff += adjust;
            } else if flag as ::core::ffi::c_int == 'L' as ::core::ffi::c_int {
                xoff -= adjust;
            } else {
                xoff += adjust;
            }
        }
        i = i.wrapping_add(1);
    }
    if xoff
        != (*lc)
            .g
            .xoff
        || yoff
            != (*lc)
                .g
                .yoff
    {
        (*lc)
            .g
            .xoff = xoff;
        (*lc)
            .g
            .yoff = yoff;
        layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
        events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
        server_redraw_window(w);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_join_pane_mouse_update(mut item: *mut cmdq_item) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if !(*event)
        .m
        .valid
    {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    wp = cmd_mouse_pane(&raw mut (*event).m, &raw mut s, &raw mut wl);
    if wp.is_null() || c.is_null() || (*c).session != s {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if window_pane_is_floating(wp) == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    w = (*wl).window;
    window_redraw_active_switch(w, wp);
    window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
    (*c).tty
        .mouse_drag_update =
        Some(cmd_join_pane_mouse_move as unsafe extern "C" fn(*mut client, *mut MouseEvent) -> ())
            as Option<unsafe extern "C" fn(*mut client, *mut MouseEvent) -> ()>;
    cmd_join_pane_mouse_move(c, &raw mut (*event).m);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_join_pane_mouse_move(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut y: ::core::ffi::c_int = 0;
    let mut ly: ::core::ffi::c_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut lx: ::core::ffi::c_int = 0;
    wp = cmd_mouse_pane(m, ::core::ptr::null_mut::<*mut session>(), &raw mut wl);
    if wp.is_null() {
        (*c).tty
            .mouse_drag_update = None;
        return;
    }
    w = (*wl).window;
    lc = (*wp).layout_cell as *mut layout_cell;
    y = (*m)
        .y
        .wrapping_add((*m).offset_y) as ::core::ffi::c_int;
    x = (*m)
        .x
        .wrapping_add((*m).offset_x) as ::core::ffi::c_int;
    if (*m).status_at == 0 as ::core::ffi::c_int && y >= (*m).status_lines as ::core::ffi::c_int {
        y = (y as u_int).wrapping_sub((*m).status_lines) as ::core::ffi::c_int;
    } else if (*m).status_at > 0 as ::core::ffi::c_int && y >= (*m).status_at {
        y = (*m).status_at - 1 as ::core::ffi::c_int;
    }
    ly = (*m)
        .last_y
        .wrapping_add((*m).offset_y) as ::core::ffi::c_int;
    lx = (*m)
        .last_x
        .wrapping_add((*m).offset_x) as ::core::ffi::c_int;
    if (*m).status_at == 0 as ::core::ffi::c_int && ly >= (*m).status_lines as ::core::ffi::c_int {
        ly = (ly as u_int).wrapping_sub((*m).status_lines) as ::core::ffi::c_int;
    } else if (*m).status_at > 0 as ::core::ffi::c_int && ly >= (*m).status_at {
        ly = (*m).status_at - 1 as ::core::ffi::c_int;
    }
    if x != lx || y != ly {
        (*lc)
            .g
            .xoff += x - lx;
        (*lc)
            .g
            .yoff += y - ly;
        layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
        server_redraw_window(w);
        server_redraw_window_borders(w);
    }
}
unsafe extern "C" fn cmd_join_pane_zindex(
    mut item: *mut cmdq_item,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut s: *const ::core::ffi::c_char,
) -> cmd_retval {
    let mut w: *mut window = (*wl).window;
    let mut owp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut n: u_int = 0;
    let mut z: u_int = 0;
    z = strtonum(s, 0 as ::core::ffi::c_longlong, UINT_MAX as ::core::ffi::c_longlong, &raw mut errstr) as u_int;
    if !errstr.is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"z-index ");
            message.c_str(errstr);
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if !(*wp)
        .zentry
        .tqe_next
        .is_null()
    {
        (*(*wp)
            .zentry
            .tqe_next)
            .zentry
            .tqe_prev = (*wp)
            .zentry
            .tqe_prev;
    } else {
        (*w).z_index
            .tqh_last = (*wp)
            .zentry
            .tqe_prev;
    }
    *(*wp)
        .zentry
        .tqe_prev = (*wp)
        .zentry
        .tqe_next;
    n = 0 as u_int;
    owp = (*w)
        .z_index
        .tqh_first;
    while !owp.is_null() {
        if window_pane_is_floating(owp) == 0 {
            break;
        }
        if n >= z {
            break;
        }
        n = n.wrapping_add(1);
        owp = (*owp)
            .zentry
            .tqe_next;
    }
    if !owp.is_null() {
        (*wp)
            .zentry
            .tqe_prev = (*owp)
            .zentry
            .tqe_prev;
        (*wp)
            .zentry
            .tqe_next = owp;
        *(*owp)
            .zentry
            .tqe_prev = wp;
        (*owp)
            .zentry
            .tqe_prev = &raw mut (*wp)
            .zentry
            .tqe_next;
    } else {
        (*wp)
            .zentry
            .tqe_next = ::core::ptr::null_mut::<window_pane>();
        (*wp)
            .zentry
            .tqe_prev = (*w)
            .z_index
            .tqh_last;
        *(*w)
            .z_index
            .tqh_last = wp;
        (*w).z_index
            .tqh_last = &raw mut (*wp)
            .zentry
            .tqe_next;
    }
    redraw_invalidate_scene(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_join_pane_tile(
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut w: *mut window,
    mut wp: *mut window_pane,
) -> cmd_retval {
    let mut lc: *mut layout_cell = (*wp).layout_cell;
    if window_pane_is_floating(wp) == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is not floating"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if (*w).flags & WINDOW_ZOOMED != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"can't tile a pane while window is zoomed"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    (*lc)
        .fg
        .sx = (*lc)
        .g
        .sx;
    (*lc)
        .fg
        .sy = (*lc)
        .g
        .sy;
    (*lc)
        .fg
        .xoff = (*lc)
        .g
        .xoff;
    (*lc)
        .fg
        .yoff = (*lc)
        .g
        .yoff;
    if layout_insert_tile(w, lc) != 0 as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| message.bytes(b"no space for a new pane"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    (*lc).flags &= !LAYOUT_CELL_FLOATING;
    if !(*wp)
        .zentry
        .tqe_next
        .is_null()
    {
        (*(*wp)
            .zentry
            .tqe_next)
            .zentry
            .tqe_prev = (*wp)
            .zentry
            .tqe_prev;
    } else {
        (*w).z_index
            .tqh_last = (*wp)
            .zentry
            .tqe_prev;
    }
    *(*wp)
        .zentry
        .tqe_prev = (*wp)
        .zentry
        .tqe_next;
    (*wp)
        .zentry
        .tqe_next = ::core::ptr::null_mut::<window_pane>();
    (*wp)
        .zentry
        .tqe_prev = (*w)
        .z_index
        .tqh_last;
    *(*w)
        .z_index
        .tqh_last = wp;
    (*w).z_index
        .tqh_last = &raw mut (*wp)
        .zentry
        .tqe_next;
    if args_has(args, 'd' as u_char) == 0 {
        window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    redraw_invalidate_scene(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_join_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut dst_s: *mut session = ::core::ptr::null_mut::<session>();
    let mut src_wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut dst_wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut src_w: *mut window = ::core::ptr::null_mut::<window>();
    let mut dst_w: *mut window = ::core::ptr::null_mut::<window>();
    let mut src_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut dst_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut dst_idx: ::core::ffi::c_int = 0;
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    dst_s = (*target).s;
    dst_wl = (*target).wl;
    dst_wp = (*target).wp;
    dst_w = (*dst_wl).window;
    dst_idx = (*dst_wl).idx;
    if cmd_get_entry(self_0) == &raw const cmd_move_pane_entry {
        if args_has(args, 'M' as u_char) != 0 {
            return cmd_join_pane_mouse_update(item);
        }
        if args_has(args, 'P' as u_char) != 0
            || args_has(args, 'z' as u_char) != 0
            || args_has(args, 'X' as u_char) != 0
            || args_has(args, 'Y' as u_char) != 0
            || args_has(args, 'U' as u_char) != 0
            || args_has(args, 'D' as u_char) != 0
            || args_has(args, 'L' as u_char) != 0
            || args_has(args, 'R' as u_char) != 0
        {
            if window_pane_is_floating(dst_wp) == 0 {
                cmdq_error_fmt(item, |message| message.bytes(b"pane is not floating"));
                return cmd_retval::CMD_RETURN_ERROR;
            }
            server_unzoom_window(dst_w);
            s = args_get(args, 'P' as u_char);
            if !s.is_null() {
                return cmd_join_pane_place(item, dst_wl, dst_wp, s);
            }
            s = args_get(args, 'z' as u_char);
            if !s.is_null() {
                return cmd_join_pane_zindex(item, dst_wl, dst_wp, s);
            }
            return cmd_join_pane_move(io.core_handle(), item, args, dst_wl, dst_wp);
        }
    }
    src_wl = (*source).wl;
    src_wp = (*source).wp;
    src_w = (*src_wl).window;
    if src_wp == (*src_w).modal || dst_wp == (*dst_w).modal {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is modal"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    server_unzoom_window(dst_w);
    server_unzoom_window(src_w);
    if src_wp == dst_wp {
        if window_pane_is_floating(src_wp) != 0 {
            return cmd_join_pane_tile(item, args, src_w, src_wp);
        }
        cmdq_error_fmt(item, |message| message.bytes(b"source and target panes must be different"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'h' as u_char) != 0 {
        flags |= SPAWN_HORIZONTAL;
    }
    if args_has(args, 'b' as u_char) != 0 {
        flags |= SPAWN_BEFORE;
    }
    if args_has(args, 'f' as u_char) != 0 {
        flags |= SPAWN_FULLSIZE;
    }
    lc = layout_get_tiled_cell(item, args, dst_w, dst_wp, flags, &raw mut cause);
    if !cause.is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"size or position ");
            message.c_str(cause);
        });
        free(cause as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    layout_close_pane(src_wp);
    server_client_remove_pane(src_wp);
    window_lost_pane(src_w, src_wp);
    if !(*src_wp)
        .entry
        .tqe_next
        .is_null()
    {
        (*(*src_wp)
            .entry
            .tqe_next)
            .entry
            .tqe_prev = (*src_wp)
            .entry
            .tqe_prev;
    } else {
        (*src_w)
            .panes
            .tqh_last = (*src_wp)
            .entry
            .tqe_prev;
    }
    *(*src_wp)
        .entry
        .tqe_prev = (*src_wp)
        .entry
        .tqe_next;
    if !(*src_wp)
        .zentry
        .tqe_next
        .is_null()
    {
        (*(*src_wp)
            .zentry
            .tqe_next)
            .zentry
            .tqe_prev = (*src_wp)
            .zentry
            .tqe_prev;
    } else {
        (*src_w)
            .z_index
            .tqh_last = (*src_wp)
            .zentry
            .tqe_prev;
    }
    *(*src_wp)
        .zentry
        .tqe_prev = (*src_wp)
        .zentry
        .tqe_next;
    (*src_wp).window = dst_w as *mut window;
    options_set_parent((*src_wp).options, (*dst_w).options);
    (*src_wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
    if flags & SPAWN_BEFORE != 0 {
        (*src_wp)
            .entry
            .tqe_prev = (*dst_wp)
            .entry
            .tqe_prev;
        (*src_wp)
            .entry
            .tqe_next = dst_wp;
        *(*dst_wp)
            .entry
            .tqe_prev = src_wp;
        (*dst_wp)
            .entry
            .tqe_prev = &raw mut (*src_wp)
            .entry
            .tqe_next;
        (*src_wp)
            .zentry
            .tqe_prev = (*dst_wp)
            .zentry
            .tqe_prev;
        (*src_wp)
            .zentry
            .tqe_next = dst_wp;
        *(*dst_wp)
            .zentry
            .tqe_prev = src_wp;
        (*dst_wp)
            .zentry
            .tqe_prev = &raw mut (*src_wp)
            .zentry
            .tqe_next;
    } else {
        (*src_wp)
            .entry
            .tqe_next = (*dst_wp)
            .entry
            .tqe_next;
        if !(*src_wp)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*src_wp)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = &raw mut (*src_wp)
                .entry
                .tqe_next;
        } else {
            (*dst_w)
                .panes
                .tqh_last = &raw mut (*src_wp)
                .entry
                .tqe_next;
        }
        (*dst_wp)
            .entry
            .tqe_next = src_wp;
        (*src_wp)
            .entry
            .tqe_prev = &raw mut (*dst_wp)
            .entry
            .tqe_next;
        (*src_wp)
            .zentry
            .tqe_next = (*dst_wp)
            .zentry
            .tqe_next;
        if !(*src_wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*src_wp)
                .zentry
                .tqe_next)
                .zentry
                .tqe_prev = &raw mut (*src_wp)
                .zentry
                .tqe_next;
        } else {
            (*dst_w)
                .z_index
                .tqh_last = &raw mut (*src_wp)
                .zentry
                .tqe_next;
        }
        (*dst_wp)
            .zentry
            .tqe_next = src_wp;
        (*src_wp)
            .zentry
            .tqe_prev = &raw mut (*dst_wp)
            .zentry
            .tqe_next;
    }
    layout_assign_pane(lc, src_wp, 0 as ::core::ffi::c_int);
    (*src_wp)
        .palette
        .update_from_options((*src_wp).options);
    recalculate_sizes();
    server_redraw_window(src_w);
    server_redraw_window(dst_w);
    if args_has(args, 'd' as u_char) == 0 {
        window_set_active_pane(dst_w, src_wp, 1 as ::core::ffi::c_int);
        session_select(dst_s, dst_idx);
        cmd_find_from_session(current, dst_s, FindFlags::empty());
        server_redraw_session(dst_s);
    } else {
        server_status_session(dst_s);
    }
    window_fire_pane_moved(src_wp, src_w, (*src_wl).idx, dst_w, dst_idx);
    if window_count_panes(src_w, 1 as ::core::ffi::c_int) == 0 as u_int {
        server_kill_window(src_w, 1 as ::core::ffi::c_int);
    } else {
        events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, src_w);
    }
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, dst_w);
    return cmd_retval::CMD_RETURN_NORMAL;
}

use crate::app::core::CoreHandle;
use crate::app::log::log_debug;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{server_client_clear_overlay, server_client_get_cwd};
use crate::app::tmux::checkshell;
pub use crate::command::cmd_find::cmd_find_state;
use crate::config::key_string::key_string_lookup_string;
use crate::environment::{environ, environ_create, environ_free, environ_put};
use crate::platform::xmalloc::xstrdup;
pub use crate::terminal::tty::tty;
use crate::terminal::tty::tty_window_offset;

pub use crate::command::arguments::args;
use crate::command::arguments::{
    args_count, args_first_value, args_get, args_has, args_next_value, args_percentage,
    args_string, args_strtonum, args_to_vector, args_value,
};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_append_argv, cmd_free_argv, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_event, cmdq_get_target, cmdq_get_target_client,
};
pub use crate::config::options::options;
use crate::config::options::{
    options_find_choice, options_get, options_get_number, options_get_string, options_table_entry,
};
pub use crate::format::draw::{style_range, style_range_type, style_ranges};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create_from_target, format_expand, format_free, format_single_from_target,
};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
pub use crate::ui::menu::{box_lines, menu, menu_item};
use crate::ui::menu::{menu_add_item, menu_create, menu_display, menu_free};
use crate::ui::popup::{popup_display, popup_modify, popup_present};
use crate::ui::status::{status_at_line, status_line_size};

pub use crate::config::options::options_entry;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, UINT_MAX, u_char, u_int, uint64_t};
use crate::platform::libc_bindings::{free, strcmp, strtol};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_CFLAG: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const MENU_NOMOUSE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MENU_STAYOPEN: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const POPUP_CLOSEEXIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const POPUP_CLOSEEXITZERO: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const POPUP_CLOSEANYKEY: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_display_menu_entry: cmd_entry = cmd_entry {
    name: b"display-menu\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"menu\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"b:c:C:H:s:S:MOt:T:x:y:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: Some(
            cmd_display_menu_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-MO] [-b border-lines] [-c target-client] [-C starting-choice] [-H selected-style] [-s style] [-S border-style] [-t target-pane] [-T title] [-x position] [-y position] name [key] [command] ...\0"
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
    flags: CMD_AFTERHOOK | CMD_CLIENT_CFLAG,
    exec: Some(cmd_display_menu_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
#[unsafe(no_mangle)]
pub static mut cmd_display_popup_entry: cmd_entry = cmd_entry {
    name: b"display-popup\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"popup\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"Bb:Cc:d:e:Eh:kNs:S:t:T:w:x:y:\0".as_ptr()
            as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-BCEkN] [-b border-lines] [-c target-client] [-d start-directory] [-e environment] [-h height] [-s style] [-S border-style] [-t target-pane] [-T title] [-w width] [-x position] [-y position] [shell-command [argument ...]]\0"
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
    flags: CMD_AFTERHOOK | CMD_CLIENT_CFLAG,
    exec: Some(cmd_display_popup_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
unsafe extern "C" fn cmd_display_menu_args_parse(
    mut args: *mut args,
    mut idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    let mut i: u_int = 0 as u_int;
    let mut r#type: args_parse_type = args_parse_type::ARGS_PARSE_STRING;
    loop {
        r#type = args_parse_type::ARGS_PARSE_STRING;
        if i == idx {
            break;
        }
        let c2rust_fresh0 = i;
        i = i.wrapping_add(1);
        if *args_string(args, c2rust_fresh0) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            continue;
        }
        r#type = args_parse_type::ARGS_PARSE_STRING;
        let c2rust_fresh1 = i;
        i = i.wrapping_add(1);
        if c2rust_fresh1 == idx {
            break;
        }
        r#type = args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
        let c2rust_fresh2 = i;
        i = i.wrapping_add(1);
        if c2rust_fresh2 == idx {
            break;
        }
    }
    return r#type;
}
unsafe extern "C" fn cmd_display_menu_get_popup_pos(
    core: CoreHandle,
    mut tc: *mut client,
    mut item: *mut cmdq_item,
    mut args: *mut args,
    mut px: *mut u_int,
    mut py: *mut u_int,
    mut w: u_int,
    mut h: u_int,
) -> ::core::ffi::c_int {
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut s: *mut session = (*tc).session;
    let mut wl: *mut winlink = (*target).wl;
    let mut wp: *mut window_pane = (*target).wp;
    let mut ranges: *mut style_ranges = ::core::ptr::null_mut::<style_ranges>();
    let mut sr: *mut style_range = ::core::ptr::null_mut::<style_range>();
    let mut xp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut yp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut p: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut top: ::core::ffi::c_int = 0;
    let mut line: u_int = 0;
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut lines: u_int = 0;
    let mut position: u_int = 0;
    let mut n: ::core::ffi::c_long = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    if w > (*tty).sx || h > (*tty).sy {
        return 0 as ::core::ffi::c_int;
    }
    ft = format_create_from_target(core, item);
    if (*event).m.valid != 0 {
        format_add(
            ft,
            b"popup_mouse_x\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*event).m.x,
        );
        format_add(
            ft,
            b"popup_mouse_y\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*event).m.y,
        );
    }
    format_add(
        ft,
        b"popup_last_x\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*target).w).menu_last_px,
    );
    format_add(
        ft,
        b"popup_last_y\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*target).w).menu_last_py.wrapping_add(h),
    );
    top = status_at_line(tc);
    if top != -1 as ::core::ffi::c_int {
        lines = status_line_size(tc);
        if top == 0 as ::core::ffi::c_int {
            top = lines as ::core::ffi::c_int;
        } else {
            top = 0 as ::core::ffi::c_int;
        }
        position = options_get_number(
            (*s).options,
            b"status-position\0".as_ptr() as *const ::core::ffi::c_char,
        ) as u_int;
        line = 0 as u_int;
        while line < lines {
            ranges = &raw mut (*(*tc).status.entries.as_mut_ptr().offset(line as isize)).ranges;
            sr = (*ranges).tqh_first;
            while !sr.is_null() {
                if (*sr).r#type.0 == style_range_type::STYLE_RANGE_WINDOW.0 {
                    if (*sr).argument == (*wl).idx as u_int {
                        break;
                    }
                }
                sr = (*sr).entry.tqe_next;
            }
            if !sr.is_null() {
                break;
            }
            line = line.wrapping_add(1);
        }
        if !sr.is_null() {
            format_add(
                ft,
                b"popup_window_status_line_x\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*sr).start,
            );
            if position == 0 as u_int {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    line.wrapping_add(1 as u_int).wrapping_add(h),
                );
            } else {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*tty).sy.wrapping_sub(lines).wrapping_add(line),
                );
            }
        }
        if position == 0 as u_int {
            format_add(
                ft,
                b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                lines.wrapping_add(h),
            );
        } else {
            format_add(
                ft,
                b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*tty).sy.wrapping_sub(lines),
            );
        }
    } else {
        top = 0 as ::core::ffi::c_int;
    }
    format_add(
        ft,
        b"popup_width\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        w,
    );
    format_add(
        ft,
        b"popup_height\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        h,
    );
    n = (*tty).sx.wrapping_sub(1 as u_int) as ::core::ffi::c_long / 2 as ::core::ffi::c_long
        - w.wrapping_div(2 as u_int) as ::core::ffi::c_long;
    if n < 0 as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    } else {
        format_add(
            ft,
            b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    n = (*tty)
        .sy
        .wrapping_sub(1 as u_int)
        .wrapping_div(2 as u_int)
        .wrapping_add(h.wrapping_div(2 as u_int)) as ::core::ffi::c_long;
    if n >= (*tty).sy as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*tty).sy.wrapping_sub(h),
        );
    } else {
        format_add(
            ft,
            b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    if (*event).m.valid != 0 {
        n = (*event).m.x as ::core::ffi::c_long - w.wrapping_div(2 as u_int) as ::core::ffi::c_long;
        if n < 0 as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_int,
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
        n = (*event).m.y.wrapping_sub(h.wrapping_div(2 as u_int)) as ::core::ffi::c_long;
        if n + h as ::core::ffi::c_long >= (*tty).sy as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*tty).sy.wrapping_sub(h),
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
        n = (*event).m.y as ::core::ffi::c_long + h as ::core::ffi::c_long;
        if n >= (*tty).sy as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*tty).sy.wrapping_sub(1 as u_int),
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
        n = (*event).m.y.wrapping_sub(h) as ::core::ffi::c_long;
        if n < 0 as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_int,
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
    }
    tty_window_offset(
        &raw mut (*tc).tty,
        &raw mut ox,
        &raw mut oy,
        &raw mut sx,
        &raw mut sy,
    );
    n = ((top + (*wp).yoff) as u_int)
        .wrapping_sub(oy)
        .wrapping_add(h) as ::core::ffi::c_long;
    if n >= (*tty).sy as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*tty).sy.wrapping_sub(h),
        );
    } else {
        format_add(
            ft,
            b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    format_add(
        ft,
        b"popup_pane_bottom\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        ((top + (*wp).yoff) as u_int)
            .wrapping_add((*wp).sy)
            .wrapping_sub(oy),
    );
    format_add(
        ft,
        b"popup_pane_left\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        ((*wp).xoff as u_int).wrapping_sub(ox),
    );
    n = (*wp).xoff as ::core::ffi::c_long + (*wp).sx as ::core::ffi::c_long
        - ox as ::core::ffi::c_long
        - w as ::core::ffi::c_long;
    if n < 0 as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    } else {
        format_add(
            ft,
            b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    xp = args_get(args, 'x' as u_char);
    if xp.is_null()
        || strcmp(xp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xp = b"#{popup_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"R\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_pane_right}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_pane_left}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_mouse_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_last_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_window_status_line_x}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, xp);
    n = strtol(
        p,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        10 as ::core::ffi::c_int,
    );
    if n + w as ::core::ffi::c_long >= (*tty).sx as ::core::ffi::c_long {
        n = (*tty).sx.wrapping_sub(w) as ::core::ffi::c_long;
    } else if n < 0 as ::core::ffi::c_long {
        n = 0 as ::core::ffi::c_long;
    }
    *px = n as u_int;
    log_debug(
        b"%s: -x: %s = %s = %u (-w %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_display_menu_get_popup_pos\0".as_ptr() as *const ::core::ffi::c_char,
        xp,
        p,
        *px,
        w,
    );
    free(p as *mut ::core::ffi::c_void);
    yp = args_get(args, 'y' as u_char);
    if yp.is_null()
        || strcmp(yp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        yp = b"#{popup_centre_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_pane_bottom}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_mouse_top}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_last_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"S\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_window_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, yp);
    n = strtol(
        p,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        10 as ::core::ffi::c_int,
    );
    if n < h as ::core::ffi::c_long {
        n = 0 as ::core::ffi::c_long;
    } else {
        n -= h as ::core::ffi::c_long;
    }
    if n + h as ::core::ffi::c_long >= (*tty).sy as ::core::ffi::c_long {
        n = (*tty).sy.wrapping_sub(h) as ::core::ffi::c_long;
    } else if n < 0 as ::core::ffi::c_long {
        n = 0 as ::core::ffi::c_long;
    }
    *py = n as u_int;
    log_debug(
        b"%s: -y: %s = %s = %u (-h %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_display_menu_get_popup_pos\0".as_ptr() as *const ::core::ffi::c_char,
        yp,
        p,
        *py,
        h,
    );
    free(p as *mut ::core::ffi::c_void);
    format_free(ft);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_display_menu_get_menu_pos(
    core: CoreHandle,
    mut tc: *mut client,
    mut item: *mut cmdq_item,
    mut args: *mut args,
    mut px: *mut u_int,
    mut py: *mut u_int,
    mut w: u_int,
    mut h: u_int,
) -> ::core::ffi::c_int {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut s: *mut session = (*tc).session;
    let mut wl: *mut winlink = (*target).wl;
    let mut window: *mut window = (*target).w;
    let mut wp: *mut window_pane = (*target).wp;
    let mut ranges: *mut style_ranges = ::core::ptr::null_mut::<style_ranges>();
    let mut sr: *mut style_range = ::core::ptr::null_mut::<style_range>();
    let mut xp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut yp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut p: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut line: u_int = 0;
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut lines: u_int = 0;
    let mut position: u_int = 0;
    let mut n: ::core::ffi::c_long = 0;
    let mut max_x: ::core::ffi::c_long = 0;
    let mut max_y: ::core::ffi::c_long = 0;
    let mut mouse_x: ::core::ffi::c_long = 0 as ::core::ffi::c_long;
    let mut mouse_y: ::core::ffi::c_long = 0 as ::core::ffi::c_long;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    max_x = (if (*window).sx > w {
        (*window).sx.wrapping_sub(w)
    } else {
        0 as u_int
    }) as ::core::ffi::c_long;
    max_y = (if (*window).sy > h {
        (*window).sy.wrapping_sub(h)
    } else {
        0 as u_int
    }) as ::core::ffi::c_long;
    tty_window_offset(
        &raw mut (*tc).tty,
        &raw mut ox,
        &raw mut oy,
        &raw mut sx,
        &raw mut sy,
    );
    ft = format_create_from_target(core, item);
    if (*event).m.valid != 0 {
        mouse_x = (*event).m.x.wrapping_add(ox) as ::core::ffi::c_long;
        if (*event).m.statusat == 0 as ::core::ffi::c_int {
            if (*event).m.y >= (*event).m.statuslines {
                mouse_y = (*event)
                    .m
                    .y
                    .wrapping_sub((*event).m.statuslines)
                    .wrapping_add(oy) as ::core::ffi::c_long;
            } else {
                mouse_y = oy as ::core::ffi::c_long;
            }
        } else if (*event).m.statusat > 0 as ::core::ffi::c_int
            && (*event).m.y >= (*event).m.statusat as u_int
        {
            mouse_y = oy.wrapping_add(sy).wrapping_sub(1 as u_int) as ::core::ffi::c_long;
        } else {
            mouse_y = (*event).m.y.wrapping_add(oy) as ::core::ffi::c_long;
        }
        format_add(
            ft,
            b"popup_mouse_x\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            mouse_x,
        );
        format_add(
            ft,
            b"popup_mouse_y\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            mouse_y,
        );
    }
    format_add(
        ft,
        b"popup_last_x\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*window).menu_last_px,
    );
    format_add(
        ft,
        b"popup_last_y\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*window).menu_last_py.wrapping_add(h),
    );
    lines = status_line_size(tc);
    position = options_get_number(
        (*s).options,
        b"status-position\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    if status_at_line(tc) != -1 as ::core::ffi::c_int && lines != 0 as u_int {
        line = 0 as u_int;
        while line < lines {
            ranges = &raw mut (*(*tc).status.entries.as_mut_ptr().offset(line as isize)).ranges;
            sr = (*ranges).tqh_first;
            while !sr.is_null() {
                if (*sr).r#type.0 == style_range_type::STYLE_RANGE_WINDOW.0 {
                    if (*sr).argument == (*wl).idx as u_int {
                        break;
                    }
                }
                sr = (*sr).entry.tqe_next;
            }
            if !sr.is_null() {
                break;
            }
            line = line.wrapping_add(1);
        }
        if !sr.is_null() {
            format_add(
                ft,
                b"popup_window_status_line_x\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*sr).start.wrapping_add(ox),
            );
            if position == 0 as u_int {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    h,
                );
            } else {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*window).sy,
                );
            }
        }
        if position == 0 as u_int {
            format_add(
                ft,
                b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                h,
            );
        } else {
            format_add(
                ft,
                b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*window).sy,
            );
        }
    }
    format_add(
        ft,
        b"popup_width\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        w,
    );
    format_add(
        ft,
        b"popup_height\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        h,
    );
    n = ((*window).sx as ::core::ffi::c_long - 1 as ::core::ffi::c_long) / 2 as ::core::ffi::c_long
        - w.wrapping_div(2 as u_int) as ::core::ffi::c_long;
    if n < 0 as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    } else {
        format_add(
            ft,
            b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    n = ((*window).sy as ::core::ffi::c_long - 1 as ::core::ffi::c_long) / 2 as ::core::ffi::c_long
        + h.wrapping_div(2 as u_int) as ::core::ffi::c_long;
    if n >= (*window).sy as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            max_y,
        );
    } else {
        format_add(
            ft,
            b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    if (*event).m.valid != 0 {
        n = mouse_x - w.wrapping_div(2 as u_int) as ::core::ffi::c_long;
        if n < 0 as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_int,
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
        n = mouse_y - h.wrapping_div(2 as u_int) as ::core::ffi::c_long;
        if n + h as ::core::ffi::c_long >= (*window).sy as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                max_y,
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
        n = mouse_y + h as ::core::ffi::c_long;
        if n >= (*window).sy as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*window).sy.wrapping_sub(1 as u_int),
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
        n = mouse_y - h as ::core::ffi::c_long;
        if n < 0 as ::core::ffi::c_long {
            format_add(
                ft,
                b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_int,
            );
        } else {
            format_add(
                ft,
                b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char,
                b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
                n,
            );
        }
    }
    n = ((*wp).yoff as u_int).wrapping_add(h) as ::core::ffi::c_long;
    if n >= (*window).sy as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            max_y,
        );
    } else {
        format_add(
            ft,
            b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    format_add(
        ft,
        b"popup_pane_bottom\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        ((*wp).yoff as u_int).wrapping_add((*wp).sy),
    );
    format_add(
        ft,
        b"popup_pane_left\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).xoff,
    );
    n = (*wp).xoff as ::core::ffi::c_long + (*wp).sx as ::core::ffi::c_long
        - w as ::core::ffi::c_long;
    if n < 0 as ::core::ffi::c_long {
        format_add(
            ft,
            b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    } else {
        format_add(
            ft,
            b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char,
            b"%ld\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
    }
    xp = args_get(args, 'x' as u_char);
    if xp.is_null()
        || strcmp(xp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xp = b"#{popup_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"R\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_pane_right}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_pane_left}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_mouse_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_last_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        xp = b"#{popup_window_status_line_x}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, xp);
    n = strtol(
        p,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        10 as ::core::ffi::c_int,
    );
    if n < 0 as ::core::ffi::c_long {
        n = 0 as ::core::ffi::c_long;
    }
    if n > max_x {
        n = max_x;
    }
    *px = n as u_int;
    log_debug(
        b"%s: -x: %s = %s = %u (-w %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_display_menu_get_menu_pos\0".as_ptr() as *const ::core::ffi::c_char,
        xp,
        p,
        *px,
        w,
    );
    free(p as *mut ::core::ffi::c_void);
    yp = args_get(args, 'y' as u_char);
    if yp.is_null()
        || strcmp(yp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        yp = b"#{popup_centre_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_pane_bottom}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_mouse_top}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_last_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"S\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        yp = b"#{popup_window_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, yp);
    n = strtol(
        p,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        10 as ::core::ffi::c_int,
    );
    if n < h as ::core::ffi::c_long {
        n = 0 as ::core::ffi::c_long;
    } else {
        n -= h as ::core::ffi::c_long;
    }
    if n < 0 as ::core::ffi::c_long {
        n = 0 as ::core::ffi::c_long;
    }
    if n > max_y {
        n = max_y;
    }
    *py = n as u_int;
    log_debug(
        b"%s: -y: %s = %s = %u (-h %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_display_menu_get_menu_pos\0".as_ptr() as *const ::core::ffi::c_char,
        yp,
        p,
        *py,
        h,
    );
    free(p as *mut ::core::ffi::c_void);
    format_free(ft);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_display_menu_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut menu: *mut menu = ::core::ptr::null_mut::<menu>();
    let mut menu_item: menu_item = menu_item {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        key: 0,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut style: *const ::core::ffi::c_char = args_get(args, 's' as u_char);
    let mut border_style: *const ::core::ffi::c_char = args_get(args, 'S' as u_char);
    let mut selected_style: *const ::core::ffi::c_char = args_get(args, 'H' as u_char);
    let mut lines: box_lines = box_lines::BOX_LINES_DEFAULT;
    let mut title: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut starting_choice: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut i: u_int = 0;
    let mut count: u_int = args_count(args);
    let mut o: *mut options = (*(*(*(*target).s).curw).window).options;
    let mut oe: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    '_fail: {
        if args_has(args, 'C' as u_char) != 0 {
            if strcmp(
                args_get(args, 'C' as u_char),
                b"-\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                starting_choice = -1 as ::core::ffi::c_int;
            } else {
                starting_choice = args_strtonum(
                    args,
                    'C' as u_char,
                    0 as ::core::ffi::c_longlong,
                    UINT_MAX as ::core::ffi::c_longlong,
                    &raw mut cause,
                ) as ::core::ffi::c_int;
                if !cause.is_null() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"starting choice ");
                        message.c_str(cause);
                    });
                    break '_fail;
                }
            }
        }
        if args_has(args, 'T' as u_char) != 0 {
            title =
                format_single_from_target(io.core_handle(), item, args_get(args, 'T' as u_char));
        } else {
            title = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        menu = menu_create(title);
        free(title as *mut ::core::ffi::c_void);
        i = 0 as u_int;
        while i != count {
            let c2rust_fresh3 = i;
            i = i.wrapping_add(1);
            name = args_string(args, c2rust_fresh3);
            if *name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                menu_add_item(menu, ::core::ptr::null::<menu_item>(), item, tc, target);
            } else if count.wrapping_sub(i) < 2 as u_int {
                cmdq_error_fmt(item, |message| message.bytes(b"not enough arguments"));
                break '_fail;
            } else {
                let c2rust_fresh4 = i;
                i = i.wrapping_add(1);
                key = args_string(args, c2rust_fresh4);
                menu_item.name = name;
                menu_item.key = key_string_lookup_string(key);
                let c2rust_fresh5 = i;
                i = i.wrapping_add(1);
                menu_item.command = args_string(args, c2rust_fresh5);
                menu_add_item(menu, &raw mut menu_item, item, tc, target);
            }
        }
        if menu.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"invalid menu arguments"));
        } else {
            if (*menu).count != 0 as u_int {
                if cmd_display_menu_get_menu_pos(
                    io.core_handle(),
                    tc,
                    item,
                    args,
                    &raw mut px,
                    &raw mut py,
                    (*menu).width.wrapping_add(4 as u_int),
                    (*menu).count.wrapping_add(2 as u_int),
                ) != 0
                {
                    value = args_get(args, 'b' as u_char);
                    if !value.is_null() {
                        oe = options_get(
                            o,
                            b"menu-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        lines = box_lines(options_find_choice(
                            options_table_entry(oe),
                            value,
                            &raw mut cause,
                        ));
                        if lines.0 == -1 as ::core::ffi::c_int {
                            cmdq_error_fmt(item, |message| {
                                message.bytes(b"menu-border-lines ");
                                message.c_str(cause);
                            });
                            break '_fail;
                        }
                    }
                    if args_has(args, 'O' as u_char) != 0 {
                        flags |= MENU_STAYOPEN;
                    }
                    if (*event).m.valid == 0 && args_has(args, 'M' as u_char) == 0 {
                        flags |= MENU_NOMOUSE;
                    }
                    if menu_display(
                        menu,
                        flags,
                        starting_choice,
                        item,
                        px,
                        py,
                        tc,
                        lines,
                        style,
                        selected_style,
                        border_style,
                        target,
                        None,
                        NULL,
                    ) == 0 as ::core::ffi::c_int
                    {
                        return cmd_retval::CMD_RETURN_NORMAL;
                    }
                }
            }
            menu_free(menu);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    free(cause as *mut ::core::ffi::c_void);
    menu_free(menu);
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_display_popup_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut s: *mut session = (*target).s;
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut shell: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut shellcmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut style: *const ::core::ffi::c_char = args_get(args, 's' as u_char);
    let mut border_style: *const ::core::ffi::c_char = args_get(args, 'S' as u_char);
    let mut cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut argv: *mut *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut title: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut modify: ::core::ffi::c_int = popup_present(tc);
    let mut flags: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut argc: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut lines: crate::ui::popup::box_lines = crate::ui::popup::box_lines::BOX_LINES_DEFAULT;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut w: u_int = 0;
    let mut h: u_int = 0;
    let mut count: u_int = args_count(args);
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut o: *mut options = (*(*(*s).curw).window).options;
    let mut oe: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    if args_has(args, 'C' as u_char) != 0 {
        server_client_clear_overlay(tc);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if (*tc).flags & CLIENT_CONTROL as uint64_t != 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if modify == 0 && (*tc).overlay_draw.is_some() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    '_fail: {
        '_out: {
            if modify == 0 {
                h = (*tty).sy.wrapping_div(2 as u_int);
                if args_has(args, 'h' as u_char) != 0 {
                    h = args_percentage(
                        args,
                        'h' as u_char,
                        1 as ::core::ffi::c_longlong,
                        (*tty).sy as ::core::ffi::c_longlong,
                        (*tty).sy as ::core::ffi::c_longlong,
                        &raw mut cause,
                    ) as u_int;
                    if !cause.is_null() {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"height ");
                            message.c_str(cause);
                        });
                        break '_fail;
                    }
                }
                w = (*tty).sx.wrapping_div(2 as u_int);
                if args_has(args, 'w' as u_char) != 0 {
                    w = args_percentage(
                        args,
                        'w' as u_char,
                        1 as ::core::ffi::c_longlong,
                        (*tty).sx as ::core::ffi::c_longlong,
                        (*tty).sx as ::core::ffi::c_longlong,
                        &raw mut cause,
                    ) as u_int;
                    if !cause.is_null() {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"width ");
                            message.c_str(cause);
                        });
                        break '_fail;
                    }
                }
                if w > (*tty).sx {
                    w = (*tty).sx;
                }
                if h > (*tty).sy {
                    h = (*tty).sy;
                }
                if cmd_display_menu_get_popup_pos(
                    io.core_handle(),
                    tc,
                    item,
                    args,
                    &raw mut px,
                    &raw mut py,
                    w,
                    h,
                ) == 0
                {
                    break '_out;
                } else {
                    value = args_get(args, 'd' as u_char);
                    if !value.is_null() {
                        cwd = format_single_from_target(io.core_handle(), item, value);
                    } else {
                        cwd = xstrdup(server_client_get_cwd(tc, s));
                    }
                    if count == 0 as u_int {
                        shellcmd = options_get_string(
                            (*s).options,
                            b"default-command\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                    } else if count == 1 as u_int {
                        shellcmd = args_string(args, 0 as u_int);
                    }
                    if count <= 1 as u_int
                        && (shellcmd.is_null()
                            || *shellcmd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int)
                    {
                        shellcmd = ::core::ptr::null::<::core::ffi::c_char>();
                        shell = options_get_string(
                            (*s).options,
                            b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        if checkshell(shell) == 0 {
                            shell = _PATH_BSHELL.as_ptr();
                        }
                        cmd_append_argv(&raw mut argc, &raw mut argv, shell);
                    } else {
                        args_to_vector(args, &raw mut argc, &raw mut argv);
                    }
                    if args_has(args, 'e' as u_char) >= 1 as ::core::ffi::c_int {
                        env = environ_create();
                        av = args_first_value(args, 'e' as u_char);
                        while !av.is_null() {
                            environ_put(env, (*av).c2rust_unnamed.string, 0 as ::core::ffi::c_int);
                            av = args_next_value(av);
                        }
                    }
                }
            }
            value = args_get(args, 'b' as u_char);
            if args_has(args, 'B' as u_char) != 0 {
                lines = crate::ui::popup::box_lines::BOX_LINES_NONE;
            } else if !value.is_null() {
                oe = options_get(
                    o,
                    b"popup-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
                );
                lines = crate::ui::popup::box_lines(options_find_choice(
                    options_table_entry(oe),
                    value,
                    &raw mut cause,
                ));
                if !cause.is_null() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"popup-border-lines ");
                        message.c_str(cause);
                    });
                    break '_fail;
                }
            }
            if args_has(args, 'T' as u_char) != 0 {
                title = format_single_from_target(
                    io.core_handle(),
                    item,
                    args_get(args, 'T' as u_char),
                );
            } else {
                title = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
            }
            if args_has(args, 'N' as u_char) != 0 || modify == 0 {
                flags = 0 as ::core::ffi::c_int;
            }
            if args_has(args, 'E' as u_char) > 1 as ::core::ffi::c_int {
                if flags == -1 as ::core::ffi::c_int {
                    flags = 0 as ::core::ffi::c_int;
                }
                flags |= POPUP_CLOSEEXITZERO;
            } else if args_has(args, 'E' as u_char) != 0 {
                if flags == -1 as ::core::ffi::c_int {
                    flags = 0 as ::core::ffi::c_int;
                }
                flags |= POPUP_CLOSEEXIT;
            }
            if args_has(args, 'k' as u_char) != 0 {
                if flags == -1 as ::core::ffi::c_int {
                    flags = 0 as ::core::ffi::c_int;
                }
                flags |= POPUP_CLOSEANYKEY;
            }
            if modify != 0 {
                popup_modify(tc, title, style, border_style, lines, flags);
            } else if popup_display(
                io,
                flags,
                lines,
                item,
                px,
                py,
                w,
                h,
                env,
                shellcmd,
                argc,
                argv,
                cwd,
                title,
                tc,
                s,
                style,
                border_style,
                None,
                NULL,
            ) == 0 as ::core::ffi::c_int
            {
                environ_free(env);
                free(cwd as *mut ::core::ffi::c_void);
                free(title as *mut ::core::ffi::c_void);
                cmd_free_argv(argc, argv);
                return cmd_retval::CMD_RETURN_WAIT;
            }
        }
        cmd_free_argv(argc, argv);
        environ_free(env);
        free(cwd as *mut ::core::ffi::c_void);
        free(title as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    free(cause as *mut ::core::ffi::c_void);
    cmd_free_argv(argc, argv);
    environ_free(env);
    free(cwd as *mut ::core::ffi::c_void);
    free(title as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}

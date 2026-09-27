use crate::app::core::CoreHandle;
use crate::app::log::log_debug;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{server_client_clear_overlay, server_client_get_cwd};
use crate::app::tmux::checkshell;
use crate::config::key_string::{Key, parse_key};
use crate::environment::{self as environment, Environment, environ_create, environ_free};

use crate::platform::xmalloc::xstrdup;
pub use crate::terminal::tty::tty;
use crate::terminal::tty::tty_window_offset;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::{
    args_count, args_flag_values, args_get, args_has, args_percentage, args_string, args_strtonum,
    args_to_vector,
};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd::{cmd_append_argv, cmd_free_argv, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_event, cmdq_get_target, cmdq_get_target_client};
use crate::config::options::{
    OptionEntry, OptionStore, options_find_choice, options_get, options_get_number, options_get_string,
    options_table_entry,
};
pub use crate::format::draw::{style_range, style_ranges};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create_from_target, format_expand, format_free, format_single_from_target,
};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::terminal::style::RangeType;
pub use crate::ui::menu::{box_lines, menu, menu_item};
use crate::ui::menu::{menu_add_item, menu_create, menu_display, menu_free};
use crate::ui::popup::{popup_display, popup_modify, popup_present};
use crate::ui::status::{status_at_line, status_line_size};

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, UINT_MAX};
use crate::platform::libc_bindings::{free, strcmp, strtol};
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const MENU_NOMOUSE: i32 = 0x1 as i32;
pub const MENU_STAYOPEN: i32 = 0x4 as i32;
pub const POPUP_CLOSEEXIT: i32 = 0x1 as i32;
pub const POPUP_CLOSEEXITZERO: i32 = 0x2 as i32;
pub const POPUP_CLOSEANYKEY: i32 = 0x4 as i32;
pub static cmd_display_menu_entry: cmd_entry = cmd_entry {
    name: c"display-menu",
    alias: Some(c"menu"),
    args: args_parse {
        template: c"b:c:C:H:s:S:MOt:T:x:y:",
        lower: 1,
        upper: -1,
        cb: Some(cmd_display_menu_args_parse),
    },
    usage: c"[-MO] [-b border-lines] [-c target-client] [-C starting-choice] [-H selected-style] [-s style] [-S border-style] [-t target-pane] [-T title] [-x position] [-y position] name [key] [command] ...",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_C_FLAG),
    exec: cmd_display_menu_exec,
};
pub static cmd_display_popup_entry: cmd_entry = cmd_entry {
    name: c"display-popup",
    alias: Some(c"popup"),
    args: args_parse {
        template: c"Bb:Cc:d:e:Eh:kNs:S:t:T:w:x:y:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-BCEkN] [-b border-lines] [-c target-client] [-d start-directory] [-e environment] [-h height] [-s style] [-S border-style] [-t target-pane] [-T title] [-w width] [-x position] [-y position] [shell-command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_C_FLAG),
    exec: cmd_display_popup_exec,
};
unsafe fn cmd_display_menu_args_parse(
    mut args: *mut Args,
    mut idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    let mut i: u32 = 0 as u32;
    let mut r#type: args_parse_type = args_parse_type::ARGS_PARSE_STRING;
    loop {
        r#type = args_parse_type::ARGS_PARSE_STRING;
        if i == idx {
            break;
        }
        let c2rust_fresh0 = i;
        i += 1;
        if *args_string(args, c2rust_fresh0) as i32 == '\0' as i32 {
            continue;
        }
        r#type = args_parse_type::ARGS_PARSE_STRING;
        let c2rust_fresh1 = i;
        i += 1;
        if c2rust_fresh1 == idx {
            break;
        }
        r#type = args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
        let c2rust_fresh2 = i;
        i += 1;
        if c2rust_fresh2 == idx {
            break;
        }
    }
    return r#type;
}
fn popup_clamp_position(position: i64, size: u32, client_size: u32) -> u32 {
    position.clamp(0, i64::from(client_size - size)) as u32
}

unsafe fn cmd_display_menu_get_popup_pos(
    core: CoreHandle,
    mut tc: *mut client,
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut px: *mut u32,
    mut py: *mut u32,
    mut w: u32,
    mut h: u32,
) -> i32 {
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let target = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut s: *mut session = (*tc).session;
    let mut wl: *mut winlink = target.winlink();
    let mut wp: *mut window_pane = target.pane();
    let mut ranges: *mut style_ranges = ptr::null_mut();
    let mut sr: *mut style_range = ptr::null_mut();
    let mut xp: *const ::core::ffi::c_char = ptr::null();
    let mut yp: *const ::core::ffi::c_char = ptr::null();
    let mut p: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut top: i32 = 0;
    let mut line: u32 = 0;
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut lines: u32 = 0;
    let mut position: u32 = 0;
    let mut n: i64 = 0;
    let mut ft: *mut format_tree = ptr::null_mut();
    if w > (*tty).width || h > (*tty).height {
        return 0 as i32;
    }
    ft = format_create_from_target(core, item);
    if (*event)
        .m
        .valid
    {
        format_add(ft, b"popup_mouse_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(
                message,
                "{}",
                (*event)
                    .m
                    .x
            )
        });
        format_add(ft, b"popup_mouse_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(
                message,
                "{}",
                (*event)
                    .m
                    .y
            )
        });
    }
    // SAFETY: the resolved target's window is alive for this command.
    let window = &*target.window();
    format_add(ft, b"popup_last_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", window.menu_last_px)
    });
    format_add(ft, b"popup_last_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(
            message,
            "{}",
            window
                .menu_last_py
                .wrapping_add(h)
        )
    });
    top = status_at_line(tc);
    if top != -1 as i32 {
        lines = status_line_size(tc);
        if top == 0 as i32 {
            top = lines as i32;
        } else {
            top = 0 as i32;
        }
        position =
            options_get_number((*s).options, b"status-position\0".as_ptr() as *const ::core::ffi::c_char) as u32;
        line = 0 as u32;
        while line < lines {
            let client = &mut *tc;
            let status_entry = &mut *client
                .status
                .entries
                .as_mut_ptr()
                .offset(line as isize);
            ranges = &raw mut status_entry.ranges;
            sr = (*ranges).tqh_first;
            while !sr.is_null() {
                if (*sr).r#type == RangeType::Window {
                    if (*sr).argument == (*wl).idx as u32 {
                        break;
                    }
                }
                sr = (*sr)
                    .entry
                    .tqe_next;
            }
            if !sr.is_null() {
                break;
            }
            line += 1;
        }
        if !sr.is_null() {
            format_add(ft, b"popup_window_status_line_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*sr).start)
            });
            if position == 0 as u32 {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    |message| {
                        write!(
                            message,
                            "{}",
                            line.wrapping_add(1)
                                .wrapping_add(h)
                        )
                    },
                );
            } else {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    |message| write!(message, "{}", ((*tty).height - lines).wrapping_add(line)),
                );
            }
        }
        if position == 0 as u32 {
            format_add(ft, b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", lines.wrapping_add(h))
            });
        } else {
            format_add(ft, b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*tty).height - lines)
            });
        }
    } else {
        top = 0 as i32;
    }
    format_add(ft, b"popup_width\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{w}"));
    format_add(ft, b"popup_height\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{h}"));
    // Wraps like C: an external zero-column tty reports UINT_MAX for sx - 1.
    n = i64::from(
        (*tty)
            .width
            .wrapping_sub(1),
    ) / 2
        - i64::from(w / 2);
    if n < 0 as i64 {
        format_add(ft, b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", 0 as u32)
        });
    } else {
        format_add(ft, b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    // Wraps like C: tty height may be zero and the numerator is unsigned.
    n = i64::from(
        (*tty)
            .height
            .wrapping_sub(1)
            / 2
            + h / 2,
    );
    if n >= (*tty).height as i64 {
        format_add(ft, b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*tty).height - h)
        });
    } else {
        format_add(ft, b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    if (*event)
        .m
        .valid
    {
        n = (*event)
            .m
            .x as i64
            - (w / 2) as i64;
        if n < 0 as i64 {
            format_add(ft, b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", 0 as u32)
            });
        } else {
            format_add(ft, b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
        // Wraps like C: mouse coordinates are terminal input, and y - h/2 is unsigned.
        n = i64::from(
            (*event)
                .m
                .y
                .wrapping_sub(h / 2),
        );
        if n + h as i64 >= (*tty).height as i64 {
            format_add(ft, b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*tty).height - h)
            });
        } else {
            format_add(ft, b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
        n = (*event)
            .m
            .y as i64
            + h as i64;
        if n >= (*tty).height as i64 {
            format_add(ft, b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(
                    message,
                    "{}",
                    (*tty)
                        .height
                        .wrapping_sub(1)
                )
            });
        } else {
            format_add(ft, b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
        // Wraps like C: mouse y minus popup height is unsigned before the signed comparison.
        n = i64::from(
            (*event)
                .m
                .y
                .wrapping_sub(h),
        );
        if n < 0 as i64 {
            format_add(ft, b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", 0 as u32)
            });
        } else {
            format_add(ft, b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
    }
    tty_window_offset(&raw mut (*tc).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    // Wraps like C: subtracting the external tty viewport offset promotes pane y to unsigned.
    n = i64::from(
        (top as u32)
            .wrapping_add((*wp).yoff as u32)
            .wrapping_sub(oy)
            .wrapping_add(h),
    );
    if n >= (*tty).height as i64 {
        format_add(ft, b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*tty).height - h)
        });
    } else {
        format_add(ft, b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    format_add(ft, b"popup_pane_bottom\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(
            message,
            "{}",
            (top as u32)
                .wrapping_add((*wp).yoff as u32)
                .wrapping_add((*wp).sy)
                .wrapping_sub(oy)
        )
    });
    format_add(ft, b"popup_pane_left\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        // Wraps like C: a pane can start left of the visible client viewport.
        write!(message, "{}", ((*wp).xoff as u32).wrapping_sub(ox))
    });
    n = (*wp).xoff as i64 + (*wp).sx as i64 - ox as i64 - w as i64;
    if n < 0 as i64 {
        format_add(ft, b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", 0 as u32)
        });
    } else {
        format_add(ft, b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    xp = args_get(args, 'x' as u8);
    if xp.is_null() || strcmp(xp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"R\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_pane_right}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_pane_left}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_mouse_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_last_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_window_status_line_x}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, xp);
    n = strtol(p, ptr::null_mut(), 10 as i32);
    *px = popup_clamp_position(n, w, (*tty).width);
    log_debug(
        b"%s: -x: %s = %s = %u (-w %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_display_menu_get_popup_pos\0".as_ptr() as *const ::core::ffi::c_char,
        xp,
        p,
        *px,
        w,
    );
    free(p as *mut ::core::ffi::c_void);
    yp = args_get(args, 'y' as u8);
    if yp.is_null() || strcmp(yp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_centre_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_pane_bottom}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_mouse_top}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_last_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"S\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_window_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, yp);
    n = strtol(p, ptr::null_mut(), 10 as i32);
    if n < h as i64 {
        n = 0 as i64;
    } else {
        n -= h as i64;
    }
    *py = popup_clamp_position(n, h, (*tty).height);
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
    return 1 as i32;
}
unsafe fn cmd_display_menu_get_menu_pos(
    core: CoreHandle,
    mut tc: *mut client,
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut px: *mut u32,
    mut py: *mut u32,
    mut w: u32,
    mut h: u32,
) -> i32 {
    let target = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut s: *mut session = (*tc).session;
    let mut wl: *mut winlink = target.winlink();
    let mut window: *mut window = target.window();
    let mut wp: *mut window_pane = target.pane();
    let mut ranges: *mut style_ranges = ptr::null_mut();
    let mut sr: *mut style_range = ptr::null_mut();
    let mut xp: *const ::core::ffi::c_char = ptr::null();
    let mut yp: *const ::core::ffi::c_char = ptr::null();
    let mut p: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut line: u32 = 0;
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut lines: u32 = 0;
    let mut position: u32 = 0;
    let mut n: i64 = 0;
    let mut max_x: i64 = 0;
    let mut max_y: i64 = 0;
    let mut mouse_x: i64 = 0 as i64;
    let mut mouse_y: i64 = 0 as i64;
    let mut ft: *mut format_tree = ptr::null_mut();
    max_x = if (*window).sx > w {
        i64::from((*window).sx - w)
    } else {
        0
    };
    max_y = if (*window).sy > h {
        i64::from((*window).sy - h)
    } else {
        0
    };
    tty_window_offset(&raw mut (*tc).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    ft = format_create_from_target(core, item);
    if (*event)
        .m
        .valid
    {
        // Wraps like C: terminal mouse coordinates plus the viewport offset are u32.
        mouse_x = i64::from(
            (*event)
                .m
                .x
                .wrapping_add(ox),
        );
        if (*event)
            .m
            .status_at
            == 0 as i32
        {
            if (*event)
                .m
                .y
                >= (*event)
                    .m
                    .status_lines
            {
                mouse_y = (i64::from(
                    (*event)
                        .m
                        .y,
                ) - i64::from(
                    (*event)
                        .m
                        .status_lines,
                ) + i64::from(oy)) as i64;
            } else {
                mouse_y = oy as i64;
            }
        } else if (*event)
            .m
            .status_at
            > 0 as i32
            && (*event)
                .m
                .y
                >= (*event)
                    .m
                    .status_at as u32
        {
            // Wraps like C: a zero-height terminal has no last visible row.
            mouse_y = i64::from(
                oy.wrapping_add(sy)
                    .wrapping_sub(1),
            );
        } else {
            // Wraps like C: terminal mouse coordinates plus the viewport offset are u32.
            mouse_y = i64::from(
                (*event)
                    .m
                    .y
                    .wrapping_add(oy),
            );
        }
        format_add(ft, b"popup_mouse_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{mouse_x}")
        });
        format_add(ft, b"popup_mouse_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{mouse_y}")
        });
    }
    format_add(ft, b"popup_last_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*window).menu_last_px)
    });
    format_add(ft, b"popup_last_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*window).menu_last_py + h)
    });
    lines = status_line_size(tc);
    position =
        options_get_number((*s).options, b"status-position\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    if status_at_line(tc) != -1 as i32 && lines != 0 as u32 {
        line = 0 as u32;
        while line < lines {
            let client = &mut *tc;
            let status_entry = &mut *client
                .status
                .entries
                .as_mut_ptr()
                .offset(line as isize);
            ranges = &raw mut status_entry.ranges;
            sr = (*ranges).tqh_first;
            while !sr.is_null() {
                if (*sr).r#type == RangeType::Window {
                    if (*sr).argument == (*wl).idx as u32 {
                        break;
                    }
                }
                sr = (*sr)
                    .entry
                    .tqe_next;
            }
            if !sr.is_null() {
                break;
            }
            line += 1;
        }
        if !sr.is_null() {
            format_add(ft, b"popup_window_status_line_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*sr).start + ox)
            });
            if position == 0 as u32 {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    |message| write!(message, "{h}"),
                );
            } else {
                format_add(
                    ft,
                    b"popup_window_status_line_y\0".as_ptr() as *const ::core::ffi::c_char,
                    |message| write!(message, "{}", (*window).sy),
                );
            }
        }
        if position == 0 as u32 {
            format_add(ft, b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{h}")
            });
        } else {
            format_add(ft, b"popup_status_line_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*window).sy)
            });
        }
    }
    format_add(ft, b"popup_width\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{w}"));
    format_add(ft, b"popup_height\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{h}"));
    n = ((*window).sx as i64 - 1 as i64) / 2 as i64 - (w / 2) as i64;
    if n < 0 as i64 {
        format_add(ft, b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", 0 as u32)
        });
    } else {
        format_add(ft, b"popup_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    n = ((*window).sy as i64 - 1 as i64) / 2 as i64 + (h / 2) as i64;
    if n >= (*window).sy as i64 {
        format_add(ft, b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{max_y}")
        });
    } else {
        format_add(ft, b"popup_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    if (*event)
        .m
        .valid
    {
        n = mouse_x - (w / 2) as i64;
        if n < 0 as i64 {
            format_add(ft, b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", 0 as u32)
            });
        } else {
            format_add(ft, b"popup_mouse_centre_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
        n = mouse_y - (h / 2) as i64;
        if n + h as i64 >= (*window).sy as i64 {
            format_add(ft, b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{max_y}")
            });
        } else {
            format_add(ft, b"popup_mouse_centre_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
        n = mouse_y + h as i64;
        if n >= (*window).sy as i64 {
            format_add(ft, b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*window).sy - 1)
            });
        } else {
            format_add(ft, b"popup_mouse_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
        n = mouse_y - h as i64;
        if n < 0 as i64 {
            format_add(ft, b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", 0 as u32)
            });
        } else {
            format_add(ft, b"popup_mouse_bottom\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{n}")
            });
        }
    }
    // Wraps like C: floating pane offsets may be negative relative to the window.
    n = i64::from(((*wp).yoff as u32).wrapping_add(h));
    if n >= (*window).sy as i64 {
        format_add(ft, b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{max_y}")
        });
    } else {
        format_add(ft, b"popup_pane_top\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    format_add(ft, b"popup_pane_bottom\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", ((*wp).yoff as u32).wrapping_add((*wp).sy))
    });
    format_add(ft, b"popup_pane_left\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*wp).xoff as u32)
    });
    n = (*wp).xoff as i64 + (*wp).sx as i64 - w as i64;
    if n < 0 as i64 {
        format_add(ft, b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", 0 as u32)
        });
    } else {
        format_add(ft, b"popup_pane_right\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{n}")
        });
    }
    xp = args_get(args, 'x' as u8);
    if xp.is_null() || strcmp(xp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"R\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_pane_right}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_pane_left}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_mouse_centre_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_last_x}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(xp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xp = b"#{popup_window_status_line_x}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, xp);
    n = strtol(p, ptr::null_mut(), 10 as i32);
    if n < 0 as i64 {
        n = 0 as i64;
    }
    if n > max_x {
        n = max_x;
    }
    *px = n as u32;
    log_debug(
        b"%s: -x: %s = %s = %u (-w %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_display_menu_get_menu_pos\0".as_ptr() as *const ::core::ffi::c_char,
        xp,
        p,
        *px,
        w,
    );
    free(p as *mut ::core::ffi::c_void);
    yp = args_get(args, 'y' as u8);
    if yp.is_null() || strcmp(yp, b"C\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_centre_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"P\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_pane_bottom}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"M\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_mouse_top}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"L\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_last_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"S\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    } else if strcmp(yp, b"W\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        yp = b"#{popup_window_status_line_y}\0".as_ptr() as *const ::core::ffi::c_char;
    }
    p = format_expand(ft, yp);
    n = strtol(p, ptr::null_mut(), 10 as i32);
    if n < h as i64 {
        n = 0 as i64;
    } else {
        n -= h as i64;
    }
    if n > max_y {
        n = max_y;
    }
    *py = n as u32;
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
    return 1 as i32;
}
unsafe fn cmd_display_menu_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut menu: *mut menu = ptr::null_mut();
    let mut menu_item: menu_item = menu_item {
        name: ptr::null(),
        key: Key::default(),
        command: ptr::null(),
    };
    let mut key: *const ::core::ffi::c_char = ptr::null();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut style: *const ::core::ffi::c_char = args_get(args, 's' as u8);
    let mut border_style: *const ::core::ffi::c_char = args_get(args, 'S' as u8);
    let mut selected_style: *const ::core::ffi::c_char = args_get(args, 'H' as u8);
    let mut lines: box_lines = box_lines::BOX_LINES_DEFAULT;
    let mut title: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flags: i32 = 0 as i32;
    let mut starting_choice: i32 = 0 as i32;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut i: u32 = 0;
    let mut count: u32 = args_count(args);
    // SAFETY: the resolved target's session has a current window.
    let session = &*target.session();
    let current_winlink = &*session.current();
    let current_window = &*current_winlink.window();
    let mut o: *mut OptionStore = current_window.options;
    let mut oe: *mut OptionEntry = ptr::null_mut();
    '_fail: {
        if args_has(args, 'C' as u8) != 0 {
            if strcmp(args_get(args, 'C' as u8), b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                starting_choice = -1 as i32;
            } else {
                starting_choice =
                    args_strtonum(args, 'C' as u8, 0 as i64, UINT_MAX as i64, &raw mut cause) as i32;
                if !cause.is_null() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"starting choice ");
                        message.c_str(cause);
                    });
                    break '_fail;
                }
            }
        }
        if args_has(args, 'T' as u8) != 0 {
            title = format_single_from_target(io.core_handle(), item, args_get(args, 'T' as u8));
        } else {
            title = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        menu = menu_create(title);
        free(title as *mut ::core::ffi::c_void);
        i = 0 as u32;
        while i != count {
            let c2rust_fresh3 = i;
            i += 1;
            name = args_string(args, c2rust_fresh3);
            if *name as i32 == '\0' as i32 {
                menu_add_item(menu, ptr::null(), item, tc, target);
            } else if count - i < 2 {
                cmdq_error_fmt(item, |message| message.bytes(b"not enough arguments"));
                break '_fail;
            } else {
                let c2rust_fresh4 = i;
                i += 1;
                key = args_string(args, c2rust_fresh4);
                menu_item.name = name;
                menu_item.key = parse_key(::core::ffi::CStr::from_ptr(key).to_bytes()).unwrap_or(Key::UNKNOWN);
                let c2rust_fresh5 = i;
                i += 1;
                menu_item.command = args_string(args, c2rust_fresh5);
                menu_add_item(menu, &raw mut menu_item, item, tc, target);
            }
        }
        if menu.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"invalid menu arguments"));
        } else {
            if (*menu).count != 0 as u32 {
                if cmd_display_menu_get_menu_pos(
                    io.core_handle(),
                    tc,
                    item,
                    args,
                    &raw mut px,
                    &raw mut py,
                    (*menu).width + 4,
                    (*menu).count + 2,
                ) != 0
                {
                    value = args_get(args, 'b' as u8);
                    if !value.is_null() {
                        oe = options_get(o, b"menu-border-lines\0".as_ptr() as *const ::core::ffi::c_char);
                        match options_find_choice(
                            &*options_table_entry(oe),
                            ::core::ffi::CStr::from_ptr(value).to_bytes(),
                        ) {
                            Ok(choice) => lines = box_lines(choice as i32),
                            Err(error) => {
                                cmdq_error_fmt(item, |message| {
                                    message.bytes(b"menu-border-lines ");
                                    message.bytes(
                                        error
                                            .message()
                                            .to_bytes(),
                                    );
                                });
                                break '_fail;
                            }
                        }
                    }
                    if args_has(args, 'O' as u8) != 0 {
                        flags |= MENU_STAYOPEN;
                    }
                    if !(*event)
                        .m
                        .valid
                        && args_has(args, 'M' as u8) == 0
                    {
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
                    ) == 0 as i32
                    {
                        return Ok(CmdFlow::Normal);
                    }
                }
            }
            menu_free(menu);
            return Ok(CmdFlow::Normal);
        }
    }
    free(cause as *mut ::core::ffi::c_void);
    menu_free(menu);
    Err(CmdError)
}
unsafe fn cmd_display_popup_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut shell: *const ::core::ffi::c_char = ptr::null();
    let mut shellcmd: *const ::core::ffi::c_char = ptr::null();
    let mut style: *const ::core::ffi::c_char = args_get(args, 's' as u8);
    let mut border_style: *const ::core::ffi::c_char = args_get(args, 'S' as u8);
    let mut cwd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut argv: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut title: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut modify: i32 = popup_present(tc);
    let mut flags: i32 = -1 as i32;
    let mut argc: i32 = 0 as i32;
    let mut lines: crate::ui::popup::box_lines = crate::ui::popup::box_lines::BOX_LINES_DEFAULT;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut w: u32 = 0;
    let mut h: u32 = 0;
    let mut count: u32 = args_count(args);
    let mut env: *mut Environment = ptr::null_mut();
    let session = &*s;
    let current_winlink = &*session.current();
    let current_window = &*current_winlink.window();
    let mut o: *mut OptionStore = current_window.options;
    let mut oe: *mut OptionEntry = ptr::null_mut();
    if args_has(args, 'C' as u8) != 0 {
        server_client_clear_overlay(tc);
        return Ok(CmdFlow::Normal);
    }
    if (*tc).flags & CLIENT_CONTROL as u64 != 0 {
        return Ok(CmdFlow::Normal);
    }
    if modify == 0
        && (*tc)
            .overlay_draw
            .is_some()
    {
        return Ok(CmdFlow::Normal);
    }
    '_fail: {
        '_out: {
            if modify == 0 {
                h = (*tty).height / 2;
                if args_has(args, 'h' as u8) != 0 {
                    h = args_percentage(
                        args,
                        'h' as u8,
                        1 as i64,
                        (*tty).height as i64,
                        (*tty).height as i64,
                        &raw mut cause,
                    ) as u32;
                    if !cause.is_null() {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"height ");
                            message.c_str(cause);
                        });
                        break '_fail;
                    }
                }
                w = (*tty).width / 2;
                if args_has(args, 'w' as u8) != 0 {
                    w = args_percentage(
                        args,
                        'w' as u8,
                        1 as i64,
                        (*tty).width as i64,
                        (*tty).width as i64,
                        &raw mut cause,
                    ) as u32;
                    if !cause.is_null() {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"width ");
                            message.c_str(cause);
                        });
                        break '_fail;
                    }
                }
                if w > (*tty).width {
                    w = (*tty).width;
                }
                if h > (*tty).height {
                    h = (*tty).height;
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
                    value = args_get(args, b'd');
                    if !value.is_null() {
                        cwd = format_single_from_target(io.core_handle(), item, value);
                    } else {
                        cwd = xstrdup(server_client_get_cwd(tc, s));
                    }
                    if count == 0 as u32 {
                        shellcmd = options_get_string(
                            (*s).options,
                            b"default-command\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                    } else if count == 1 as u32 {
                        shellcmd = args_string(args, 0 as u32);
                    }
                    if count <= 1 as u32 && (shellcmd.is_null() || *shellcmd as i32 == '\0' as i32) {
                        shellcmd = ptr::null();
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
                    if args_has(args, 'e' as u8) >= 1 as i32 {
                        env = environ_create();
                        for value in args_flag_values(args, 'e' as u8) {
                            environment::put(env, value.string_ptr(), false);
                        }
                    }
                }
            }
            value = args_get(args, 'b' as u8);
            if args_has(args, 'B' as u8) != 0 {
                lines = crate::ui::popup::box_lines::BOX_LINES_NONE;
            } else if !value.is_null() {
                oe = options_get(o, b"popup-border-lines\0".as_ptr() as *const ::core::ffi::c_char);
                match options_find_choice(
                    &*options_table_entry(oe),
                    ::core::ffi::CStr::from_ptr(value).to_bytes(),
                ) {
                    Ok(choice) => {
                        lines = crate::ui::popup::box_lines(choice as i32);
                    }
                    Err(error) => {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"popup-border-lines ");
                            message.bytes(
                                error
                                    .message()
                                    .to_bytes(),
                            );
                        });
                        break '_fail;
                    }
                }
            }
            if args_has(args, 'T' as u8) != 0 {
                title = format_single_from_target(io.core_handle(), item, args_get(args, 'T' as u8));
            } else {
                title = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
            }
            if args_has(args, 'N' as u8) != 0 || modify == 0 {
                flags = 0 as i32;
            }
            if args_has(args, 'E' as u8) > 1 as i32 {
                if flags == -1 as i32 {
                    flags = 0 as i32;
                }
                flags |= POPUP_CLOSEEXITZERO;
            } else if args_has(args, 'E' as u8) != 0 {
                if flags == -1 as i32 {
                    flags = 0 as i32;
                }
                flags |= POPUP_CLOSEEXIT;
            }
            if args_has(args, 'k' as u8) != 0 {
                if flags == -1 as i32 {
                    flags = 0 as i32;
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
            ) == 0 as i32
            {
                environ_free(env);
                free(cwd as *mut ::core::ffi::c_void);
                free(title as *mut ::core::ffi::c_void);
                cmd_free_argv(argc, argv);
                return Ok(CmdFlow::Wait);
            }
        }
        cmd_free_argv(argc, argv);
        environ_free(env);
        free(cwd as *mut ::core::ffi::c_void);
        free(title as *mut ::core::ffi::c_void);
        return Ok(CmdFlow::Normal);
    }
    free(cause as *mut ::core::ffi::c_void);
    cmd_free_argv(argc, argv);
    environ_free(env);
    free(cwd as *mut ::core::ffi::c_void);
    free(title as *mut ::core::ffi::c_void);
    Err(CmdError)
}

#[cfg(test)]
mod tests {
    use super::popup_clamp_position;

    #[test]
    fn popup_pane_right_on_narrow_client_clips_to_last_fitting_column() {
        // -x R may expand from a window wider than the client.
        assert_eq!(popup_clamp_position(118, 3, 20), 17);
        assert_eq!(popup_clamp_position(-4, 3, 20), 0);
        assert_eq!(popup_clamp_position(2, 20, 20), 0);
    }
}

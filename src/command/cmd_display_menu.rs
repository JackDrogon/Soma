use crate::app::core::CoreHandle;
use crate::app::log::LogBytes;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{server_client_clear_overlay, server_client_get_cwd};
use crate::app::tmux::checkshell_bytes;
use crate::config::key_string::Key;
use crate::environment::{Environment, environ_create, environ_free};

pub use crate::terminal::tty::tty;
use crate::terminal::tty::tty_window_offset;
use bstr::BString;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::args_to_vector;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd::{cmd_append_argv, cmd_free_argv, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_event, cmdq_get_target, cmdq_get_target_client};
use crate::config::options::{options_find_choice, options_table_entry};
pub use crate::format::draw::{style_range, style_ranges};
use crate::format::{format_create_from_target, format_free, format_single_from_target_bytes};
use crate::terminal::style::RangeType;
pub use crate::ui::menu::{box_lines, menu, menu_item};
use crate::ui::menu::{menu_add_item, menu_create, menu_display, menu_free};
use crate::ui::popup::{popup_display, popup_modify, popup_present};
use crate::ui::status::{status_at_line, status_line_size};

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::UINT_MAX;
use crate::platform::libc_bindings::strtol;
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
    args: *mut Args,
    index: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    // SAFETY: the parser owns `args` for the duration of this callback.
    let arguments = &*args;
    let mut argument_index: u32 = 0;
    let mut r#type: args_parse_type = args_parse_type::ARGS_PARSE_STRING;
    loop {
        r#type = args_parse_type::ARGS_PARSE_STRING;
        if argument_index == index {
            break;
        }
        let value = arguments
            .string(argument_index as usize)
            .expect("argument index is in range");
        argument_index += 1;
        if value.is_empty() {
            continue;
        }
        r#type = args_parse_type::ARGS_PARSE_STRING;
        let key_index = argument_index;
        argument_index += 1;
        if key_index == index {
            break;
        }
        r#type = args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
        let command_index = argument_index;
        argument_index += 1;
        if command_index == index {
            break;
        }
    }
    r#type
}
fn popup_clamp_position(position: i64, size: u32, client_size: u32) -> u32 {
    position.clamp(0, i64::from(client_size - size)) as u32
}

unsafe fn cmd_display_menu_get_popup_pos(
    core: CoreHandle,
    mut tc: *mut client,
    mut item: *mut cmdq_item,
    arguments: &Args,
    mut px: *mut u32,
    mut py: *mut u32,
    mut w: u32,
    mut h: u32,
) -> i32 {
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let target = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let winlink = &*target.winlink();
    let pane = &*target.pane();
    let mut ranges: *mut style_ranges = ptr::null_mut();
    let mut sr: *mut style_range = ptr::null_mut();
    let mut top: i32 = 0;
    let mut line: u32 = 0;
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut lines: u32 = 0;
    let mut position: u32 = 0;
    let mut n: i64 = 0;
    if w > (*tty).width || h > (*tty).height {
        return 0 as i32;
    }
    let format_tree = format_create_from_target(core, item);
    // SAFETY: `format_tree` is uniquely owned until `format_free` below.
    let tree = &mut *format_tree;
    if (*event)
        .m
        .valid
    {
        tree.add(b"popup_mouse_x", |message| {
            write!(
                message,
                "{}",
                (*event)
                    .m
                    .x
            )
        });
        tree.add(b"popup_mouse_y", |message| {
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
    tree.add(b"popup_last_x", |message| write!(message, "{}", window.menu_last_px));
    tree.add(b"popup_last_y", |message| {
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
        let client = &*tc;
        let session = &*client.session;
        position = (&mut *session.options).number(b"status-position") as u32;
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
                    if (*sr).argument == winlink.idx as u32 {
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
            tree.add(b"popup_window_status_line_x", |message| write!(message, "{}", (*sr).start));
            if position == 0 as u32 {
                tree.add(b"popup_window_status_line_y", |message| {
                    write!(
                        message,
                        "{}",
                        line.wrapping_add(1)
                            .wrapping_add(h)
                    )
                });
            } else {
                tree.add(b"popup_window_status_line_y", |message| {
                    write!(message, "{}", ((*tty).height - lines).wrapping_add(line))
                });
            }
        }
        if position == 0 as u32 {
            tree.add(b"popup_status_line_y", |message| write!(message, "{}", lines.wrapping_add(h)));
        } else {
            tree.add(b"popup_status_line_y", |message| write!(message, "{}", (*tty).height - lines));
        }
    } else {
        top = 0 as i32;
    }
    tree.add(b"popup_width", |message| write!(message, "{w}"));
    tree.add(b"popup_height", |message| write!(message, "{h}"));
    // Wraps like C: an external zero-column tty reports UINT_MAX for sx - 1.
    n = i64::from(
        (*tty)
            .width
            .wrapping_sub(1),
    ) / 2
        - i64::from(w / 2);
    if n < 0 as i64 {
        tree.add(b"popup_centre_x", |message| write!(message, "{}", 0 as u32));
    } else {
        tree.add(b"popup_centre_x", |message| write!(message, "{n}"));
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
        tree.add(b"popup_centre_y", |message| write!(message, "{}", (*tty).height - h));
    } else {
        tree.add(b"popup_centre_y", |message| write!(message, "{n}"));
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
            tree.add(b"popup_mouse_centre_x", |message| write!(message, "{}", 0 as u32));
        } else {
            tree.add(b"popup_mouse_centre_x", |message| write!(message, "{n}"));
        }
        // Wraps like C: mouse coordinates are terminal input, and y - h/2 is unsigned.
        n = i64::from(
            (*event)
                .m
                .y
                .wrapping_sub(h / 2),
        );
        if n + h as i64 >= (*tty).height as i64 {
            tree.add(b"popup_mouse_centre_y", |message| write!(message, "{}", (*tty).height - h));
        } else {
            tree.add(b"popup_mouse_centre_y", |message| write!(message, "{n}"));
        }
        n = (*event)
            .m
            .y as i64
            + h as i64;
        if n >= (*tty).height as i64 {
            tree.add(b"popup_mouse_top", |message| {
                write!(
                    message,
                    "{}",
                    (*tty)
                        .height
                        .wrapping_sub(1)
                )
            });
        } else {
            tree.add(b"popup_mouse_top", |message| write!(message, "{n}"));
        }
        // Wraps like C: mouse y minus popup height is unsigned before the signed comparison.
        n = i64::from(
            (*event)
                .m
                .y
                .wrapping_sub(h),
        );
        if n < 0 as i64 {
            tree.add(b"popup_mouse_bottom", |message| write!(message, "{}", 0 as u32));
        } else {
            tree.add(b"popup_mouse_bottom", |message| write!(message, "{n}"));
        }
    }
    tty_window_offset(&raw mut (*tc).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    // Wraps like C: subtracting the external tty viewport offset promotes pane y to unsigned.
    n = i64::from(
        (top as u32)
            .wrapping_add(pane.yoff as u32)
            .wrapping_sub(oy)
            .wrapping_add(h),
    );
    if n >= (*tty).height as i64 {
        tree.add(b"popup_pane_top", |message| write!(message, "{}", (*tty).height - h));
    } else {
        tree.add(b"popup_pane_top", |message| write!(message, "{n}"));
    }
    tree.add(b"popup_pane_bottom", |message| {
        write!(
            message,
            "{}",
            (top as u32)
                .wrapping_add(pane.yoff as u32)
                .wrapping_add(pane.sy)
                .wrapping_sub(oy)
        )
    });
    tree.add(b"popup_pane_left", |message| {
        // Wraps like C: a pane can start left of the visible client viewport.
        write!(message, "{}", (pane.xoff as u32).wrapping_sub(ox))
    });
    n = pane.xoff as i64 + pane.sx as i64 - ox as i64 - w as i64;
    if n < 0 as i64 {
        tree.add(b"popup_pane_right", |message| write!(message, "{}", 0 as u32));
    } else {
        tree.add(b"popup_pane_right", |message| write!(message, "{n}"));
    }
    let x_position_format: &[u8] = match arguments.get(b'x') {
        None => b"#{popup_centre_x}",
        Some(value) if value == b"C" => b"#{popup_centre_x}",
        Some(value) if value == b"R" => b"#{popup_pane_right}",
        Some(value) if value == b"P" => b"#{popup_pane_left}",
        Some(value) if value == b"M" => b"#{popup_mouse_centre_x}",
        Some(value) if value == b"L" => b"#{popup_last_x}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_x}",
        Some(value) => value,
    };
    let expanded_x = tree.expand(x_position_format);
    n = strtol(build_c_string_or_fatal(|output| output.bytes(&expanded_x)).as_ptr(), ptr::null_mut(), 10);
    *px = popup_clamp_position(n, w, (*tty).width);
    crate::log_debug!(
        "cmd_display_menu_get_popup_pos: -x: {} = {} = {} (-w {})",
        LogBytes::new(x_position_format),
        LogBytes::new(&expanded_x),
        *px,
        w,
    );
    let y_position_format: &[u8] = match arguments.get(b'y') {
        None => b"#{popup_centre_y}",
        Some(value) if value == b"C" => b"#{popup_centre_y}",
        Some(value) if value == b"P" => b"#{popup_pane_bottom}",
        Some(value) if value == b"M" => b"#{popup_mouse_top}",
        Some(value) if value == b"L" => b"#{popup_last_y}",
        Some(value) if value == b"S" => b"#{popup_status_line_y}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_y}",
        Some(value) => value,
    };
    let expanded_y = tree.expand(y_position_format);
    n = strtol(build_c_string_or_fatal(|output| output.bytes(&expanded_y)).as_ptr(), ptr::null_mut(), 10);
    if n < h as i64 {
        n = 0 as i64;
    } else {
        n -= h as i64;
    }
    *py = popup_clamp_position(n, h, (*tty).height);
    crate::log_debug!(
        "cmd_display_menu_get_popup_pos: -y: {} = {} = {} (-h {})",
        LogBytes::new(y_position_format),
        LogBytes::new(&expanded_y),
        *py,
        h,
    );
    format_free(format_tree);
    1
}
unsafe fn cmd_display_menu_get_menu_pos(
    core: CoreHandle,
    mut tc: *mut client,
    mut item: *mut cmdq_item,
    arguments: &Args,
    mut px: *mut u32,
    mut py: *mut u32,
    mut w: u32,
    mut h: u32,
) -> i32 {
    let target = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let winlink = &*target.winlink();
    let window = &*target.window();
    let pane = &*target.pane();
    let mut ranges: *mut style_ranges = ptr::null_mut();
    let mut sr: *mut style_range = ptr::null_mut();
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
    max_x = if window.sx > w { i64::from(window.sx - w) } else { 0 };
    max_y = if window.sy > h { i64::from(window.sy - h) } else { 0 };
    tty_window_offset(&raw mut (*tc).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    let format_tree = format_create_from_target(core, item);
    // SAFETY: `format_tree` is uniquely owned until `format_free` below.
    let tree = &mut *format_tree;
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
        tree.add(b"popup_mouse_x", |message| write!(message, "{mouse_x}"));
        tree.add(b"popup_mouse_y", |message| write!(message, "{mouse_y}"));
    }
    tree.add(b"popup_last_x", |message| write!(message, "{}", window.menu_last_px));
    tree.add(b"popup_last_y", |message| write!(message, "{}", window.menu_last_py + h));
    lines = status_line_size(tc);
    let client = &*tc;
    let session = &*client.session;
    position = (&mut *session.options).number(b"status-position") as u32;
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
                    if (*sr).argument == winlink.idx as u32 {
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
            tree.add(b"popup_window_status_line_x", |message| write!(message, "{}", (*sr).start + ox));
            if position == 0 as u32 {
                tree.add(b"popup_window_status_line_y", |message| write!(message, "{h}"));
            } else {
                tree.add(b"popup_window_status_line_y", |message| write!(message, "{}", window.sy));
            }
        }
        if position == 0 as u32 {
            tree.add(b"popup_status_line_y", |message| write!(message, "{h}"));
        } else {
            tree.add(b"popup_status_line_y", |message| write!(message, "{}", window.sy));
        }
    }
    tree.add(b"popup_width", |message| write!(message, "{w}"));
    tree.add(b"popup_height", |message| write!(message, "{h}"));
    n = (window.sx as i64 - 1 as i64) / 2 as i64 - (w / 2) as i64;
    if n < 0 as i64 {
        tree.add(b"popup_centre_x", |message| write!(message, "{}", 0 as u32));
    } else {
        tree.add(b"popup_centre_x", |message| write!(message, "{n}"));
    }
    n = (window.sy as i64 - 1 as i64) / 2 as i64 + (h / 2) as i64;
    if n >= window.sy as i64 {
        tree.add(b"popup_centre_y", |message| write!(message, "{max_y}"));
    } else {
        tree.add(b"popup_centre_y", |message| write!(message, "{n}"));
    }
    if (*event)
        .m
        .valid
    {
        n = mouse_x - (w / 2) as i64;
        if n < 0 as i64 {
            tree.add(b"popup_mouse_centre_x", |message| write!(message, "{}", 0 as u32));
        } else {
            tree.add(b"popup_mouse_centre_x", |message| write!(message, "{n}"));
        }
        n = mouse_y - (h / 2) as i64;
        if n + h as i64 >= window.sy as i64 {
            tree.add(b"popup_mouse_centre_y", |message| write!(message, "{max_y}"));
        } else {
            tree.add(b"popup_mouse_centre_y", |message| write!(message, "{n}"));
        }
        n = mouse_y + h as i64;
        if n >= window.sy as i64 {
            tree.add(b"popup_mouse_top", |message| write!(message, "{}", window.sy - 1));
        } else {
            tree.add(b"popup_mouse_top", |message| write!(message, "{n}"));
        }
        n = mouse_y - h as i64;
        if n < 0 as i64 {
            tree.add(b"popup_mouse_bottom", |message| write!(message, "{}", 0 as u32));
        } else {
            tree.add(b"popup_mouse_bottom", |message| write!(message, "{n}"));
        }
    }
    // Wraps like C: floating pane offsets may be negative relative to the window.
    n = i64::from((pane.yoff as u32).wrapping_add(h));
    if n >= window.sy as i64 {
        tree.add(b"popup_pane_top", |message| write!(message, "{max_y}"));
    } else {
        tree.add(b"popup_pane_top", |message| write!(message, "{n}"));
    }
    tree.add(b"popup_pane_bottom", |message| write!(message, "{}", (pane.yoff as u32).wrapping_add(pane.sy)));
    tree.add(b"popup_pane_left", |message| write!(message, "{}", pane.xoff as u32));
    n = pane.xoff as i64 + pane.sx as i64 - w as i64;
    if n < 0 as i64 {
        tree.add(b"popup_pane_right", |message| write!(message, "{}", 0 as u32));
    } else {
        tree.add(b"popup_pane_right", |message| write!(message, "{n}"));
    }
    let x_position_format: &[u8] = match arguments.get(b'x') {
        None => b"#{popup_centre_x}",
        Some(value) if value == b"C" => b"#{popup_centre_x}",
        Some(value) if value == b"R" => b"#{popup_pane_right}",
        Some(value) if value == b"P" => b"#{popup_pane_left}",
        Some(value) if value == b"M" => b"#{popup_mouse_centre_x}",
        Some(value) if value == b"L" => b"#{popup_last_x}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_x}",
        Some(value) => value,
    };
    let expanded_x = tree.expand(x_position_format);
    n = strtol(build_c_string_or_fatal(|output| output.bytes(&expanded_x)).as_ptr(), ptr::null_mut(), 10);
    if n < 0 as i64 {
        n = 0 as i64;
    }
    if n > max_x {
        n = max_x;
    }
    *px = n as u32;
    crate::log_debug!(
        "cmd_display_menu_get_menu_pos: -x: {} = {} = {} (-w {})",
        LogBytes::new(x_position_format),
        LogBytes::new(&expanded_x),
        *px,
        w,
    );
    let y_position_format: &[u8] = match arguments.get(b'y') {
        None => b"#{popup_centre_y}",
        Some(value) if value == b"C" => b"#{popup_centre_y}",
        Some(value) if value == b"P" => b"#{popup_pane_bottom}",
        Some(value) if value == b"M" => b"#{popup_mouse_top}",
        Some(value) if value == b"L" => b"#{popup_last_y}",
        Some(value) if value == b"S" => b"#{popup_status_line_y}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_y}",
        Some(value) => value,
    };
    let expanded_y = tree.expand(y_position_format);
    n = strtol(build_c_string_or_fatal(|output| output.bytes(&expanded_y)).as_ptr(), ptr::null_mut(), 10);
    if n < h as i64 {
        n = 0 as i64;
    } else {
        n -= h as i64;
    }
    if n > max_y {
        n = max_y;
    }
    *py = n as u32;
    crate::log_debug!(
        "cmd_display_menu_get_menu_pos: -y: {} = {} = {} (-h {})",
        LogBytes::new(y_position_format),
        LogBytes::new(&expanded_y),
        *py,
        h,
    );
    format_free(format_tree);
    1
}
unsafe fn cmd_display_menu_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args = cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive command execution and are not mutated here.
    let arguments = &*args;
    let target = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut menu: *mut menu = ptr::null_mut();
    let mut lines: box_lines = box_lines::BOX_LINES_DEFAULT;
    let mut flags: i32 = 0 as i32;
    let mut starting_choice: i32 = 0 as i32;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let count = arguments.count();
    // SAFETY: the resolved target's session has a current window.
    let session = &*target.session();
    let current_winlink = &*session.current();
    let current_window = &*current_winlink.window();
    '_fail: {
        if arguments.flag_count(b'C') != 0 {
            let choice = arguments
                .get(b'C')
                .expect("-C has a value");
            if choice == b"-" {
                starting_choice = -1 as i32;
            } else {
                match arguments.number(b'C', 0, UINT_MAX as i64) {
                    Ok(choice) => starting_choice = choice as i32,
                    Err(cause) => {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"starting choice ");
                            message.bytes(cause);
                        });
                        break '_fail;
                    }
                }
            }
        }
        let title = match arguments.get(b'T') {
            Some(format) => format_single_from_target_bytes(io.core_handle(), item, format),
            None => BString::default(),
        };
        menu = menu_create(build_c_string_or_fatal(|output| output.bytes(&title)).as_ptr());

        let mut argument_index = 0;
        while argument_index != count {
            let name = arguments
                .string(argument_index)
                .expect("argument index is in range");
            argument_index += 1;
            if name.is_empty() {
                menu_add_item(menu, ptr::null(), item, tc, target);
            } else if count - argument_index < 2 {
                cmdq_error_fmt(item, |message| message.bytes(b"not enough arguments"));
                break '_fail;
            } else {
                let key_name = arguments
                    .string(argument_index)
                    .expect("argument index is in range");
                argument_index += 1;
                let key = match Key::from_name(key_name) {
                    Some(key) => key,
                    None => Key::UNKNOWN,
                };
                let command = arguments
                    .string(argument_index)
                    .expect("argument index is in range");
                argument_index += 1;

                let name = build_c_string_or_fatal(|output| output.bytes(name));
                let command = build_c_string_or_fatal(|output| output.bytes(command));
                let mut menu_item = menu_item {
                    name: name.as_ptr(),
                    key,
                    command: command.as_ptr(),
                };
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
                    arguments,
                    &raw mut px,
                    &raw mut py,
                    (*menu).width + 4,
                    (*menu).count + 2,
                ) != 0
                {
                    if let Some(value) = arguments.get(b'b') {
                        let options = &mut *current_window.options;
                        let option_entry = &mut *options.get(b"menu-border-lines");
                        match options_find_choice(&*options_table_entry(option_entry), value) {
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
                    if arguments.flag_count(b'O') != 0 {
                        flags |= MENU_STAYOPEN;
                    }
                    if !(*event)
                        .m
                        .valid
                        && arguments.flag_count(b'M') == 0
                    {
                        flags |= MENU_NOMOUSE;
                    }
                    let style = arguments
                        .get(b's')
                        .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                    let selected_style = arguments
                        .get(b'H')
                        .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                    let border_style = arguments
                        .get(b'S')
                        .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                    let style = match &style {
                        Some(value) => value.as_ptr(),
                        None => ptr::null(),
                    };
                    let selected_style = match &selected_style {
                        Some(value) => value.as_ptr(),
                        None => ptr::null(),
                    };
                    let border_style = match &border_style {
                        Some(value) => value.as_ptr(),
                        None => ptr::null(),
                    };
                    let display_result = menu_display(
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
                    );
                    if display_result == 0 {
                        return Ok(CmdFlow::Normal);
                    }
                }
            }
            menu_free(menu);
            return Ok(CmdFlow::Normal);
        }
    }
    menu_free(menu);
    Err(CmdError)
}
unsafe fn cmd_display_popup_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args = cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive command execution and are not mutated here.
    let arguments = &*args;
    let target = cmdq_get_target(item);
    let session_pointer = target.session();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut argv: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut modify: i32 = popup_present(tc);
    let mut flags: i32 = -1 as i32;
    let mut argc: i32 = 0 as i32;
    let mut lines: crate::ui::popup::box_lines = crate::ui::popup::box_lines::BOX_LINES_DEFAULT;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut w: u32 = 0;
    let mut h: u32 = 0;
    let count = arguments.count();
    let mut env: *mut Environment = ptr::null_mut();
    let mut cwd = BString::default();
    let mut shell_command: Option<BString> = None;
    let session = &*session_pointer;
    let current_winlink = &*session.current();
    let current_window = &*current_winlink.window();
    if arguments.flag_count(b'C') != 0 {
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
                if arguments.flag_count(b'h') != 0 {
                    match arguments.percentage(b'h', 1, (*tty).height as i64, (*tty).height as i64) {
                        Ok(height) => h = height as u32,
                        Err(cause) => {
                            cmdq_error_fmt(item, |message| {
                                message.bytes(b"height ");
                                message.bytes(cause);
                            });
                            break '_fail;
                        }
                    }
                }
                w = (*tty).width / 2;
                if arguments.flag_count(b'w') != 0 {
                    match arguments.percentage(b'w', 1, (*tty).width as i64, (*tty).width as i64) {
                        Ok(width) => w = width as u32,
                        Err(cause) => {
                            cmdq_error_fmt(item, |message| {
                                message.bytes(b"width ");
                                message.bytes(cause);
                            });
                            break '_fail;
                        }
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
                    arguments,
                    &raw mut px,
                    &raw mut py,
                    w,
                    h,
                ) == 0
                {
                    break '_out;
                } else {
                    if let Some(value) = arguments.get(b'd') {
                        cwd = format_single_from_target_bytes(io.core_handle(), item, value);
                    } else {
                        let current_directory = server_client_get_cwd(tc, session_pointer);
                        cwd = BString::from(CStr::from_ptr(current_directory).to_bytes());
                    }
                    if count == 0 {
                        shell_command = Some((&mut *session.options).string(b"default-command"));
                    } else if count == 1 {
                        let command = arguments
                            .string(0)
                            .expect("one positional argument is present");
                        shell_command = Some(BString::from(command));
                    }
                    let use_default_shell = count <= 1
                        && match &shell_command {
                            Some(command) => command.is_empty(),
                            None => true,
                        };
                    if use_default_shell {
                        shell_command = None;
                        let mut shell = (&mut *session.options).string(b"default-shell");
                        if !checkshell_bytes(&shell) {
                            shell = BString::from(b"/bin/sh");
                        }
                        cmd_append_argv(
                            &raw mut argc,
                            &raw mut argv,
                            build_c_string_or_fatal(|output| output.bytes(&shell)).as_ptr(),
                        );
                    } else {
                        args_to_vector(args, &raw mut argc, &raw mut argv);
                    }
                    if arguments.flag_count(b'e') >= 1 {
                        env = environ_create();
                        let environment = &mut *env;
                        for value in arguments.flag_values(b'e') {
                            let variable = value
                                .string()
                                .expect("-e values are strings");
                            environment.put_bytes(variable, false);
                        }
                    }
                }
            }
            if arguments.flag_count(b'B') != 0 {
                lines = crate::ui::popup::box_lines::BOX_LINES_NONE;
            } else if let Some(value) = arguments.get(b'b') {
                let options = &mut *current_window.options;
                let option_entry = &mut *options.get(b"popup-border-lines");
                match options_find_choice(&*options_table_entry(option_entry), value) {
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
            let title = match arguments.get(b'T') {
                Some(format) => format_single_from_target_bytes(io.core_handle(), item, format),
                None => BString::default(),
            };
            if arguments.flag_count(b'N') != 0 || modify == 0 {
                flags = 0 as i32;
            }
            if arguments.flag_count(b'E') > 1 {
                if flags == -1 as i32 {
                    flags = 0 as i32;
                }
                flags |= POPUP_CLOSEEXITZERO;
            } else if arguments.flag_count(b'E') != 0 {
                if flags == -1 as i32 {
                    flags = 0 as i32;
                }
                flags |= POPUP_CLOSEEXIT;
            }
            if arguments.flag_count(b'k') != 0 {
                if flags == -1 as i32 {
                    flags = 0 as i32;
                }
                flags |= POPUP_CLOSEANYKEY;
            }
            if modify != 0 {
                let title = build_c_string_or_fatal(|output| output.bytes(&title));
                let style = arguments
                    .get(b's')
                    .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                let border_style = arguments
                    .get(b'S')
                    .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                let style = match &style {
                    Some(value) => value.as_ptr(),
                    None => ptr::null(),
                };
                let border_style = match &border_style {
                    Some(value) => value.as_ptr(),
                    None => ptr::null(),
                };
                popup_modify(tc, title.as_ptr(), style, border_style, lines, flags);
            } else {
                let title = build_c_string_or_fatal(|output| output.bytes(&title));
                let cwd = build_c_string_or_fatal(|output| output.bytes(&cwd));
                let shell_command = shell_command
                    .as_ref()
                    .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                let style = arguments
                    .get(b's')
                    .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                let border_style = arguments
                    .get(b'S')
                    .map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                let shell_command = match &shell_command {
                    Some(value) => value.as_ptr(),
                    None => ptr::null(),
                };
                let style = match &style {
                    Some(value) => value.as_ptr(),
                    None => ptr::null(),
                };
                let border_style = match &border_style {
                    Some(value) => value.as_ptr(),
                    None => ptr::null(),
                };
                let display_result = popup_display(
                    io,
                    flags,
                    lines,
                    item,
                    px,
                    py,
                    w,
                    h,
                    env,
                    shell_command,
                    argc,
                    argv,
                    cwd.as_ptr(),
                    title.as_ptr(),
                    tc,
                    session_pointer,
                    style,
                    border_style,
                    None,
                    NULL,
                );
                if display_result == 0 {
                    environ_free(env);
                    cmd_free_argv(argc, argv);
                    return Ok(CmdFlow::Wait);
                }
            }
        }
        cmd_free_argv(argc, argv);
        environ_free(env);
        return Ok(CmdFlow::Normal);
    }
    cmd_free_argv(argc, argv);
    environ_free(env);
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

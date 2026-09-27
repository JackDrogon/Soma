use crate::app::core::CoreHandle;
use crate::app::file::{file_can_print, file_print_buffer, file_print_fmt};
pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::args_strtonum_and_expand;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::control::control_write_fmt;

pub use crate::mux::window::window_mode_entry;
pub use crate::mux::window::window_pane;
use crate::terminal::grid::{Cell, CellFlags, Grid, Line, LineFlags, Osc133Marks};
pub use crate::terminal::hyperlinks::Hyperlinks;
use crate::terminal::input::input_pending;
pub use crate::terminal::screen::Screen;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::app::paste::paste_set;
use crate::app::server_fn::server_redraw_window;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::mux::window::window_pane_reset_mode_all;
use crate::platform::xmalloc::{xasprintf, xrealloc, xreallocarray, xstrdup};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{
    grid_cell_attr_string, grid_cell_flags_string, grid_clear_history, grid_get_cell, grid_get_line,
    grid_line_flags_string, grid_line_time, grid_peek_line, grid_string_cells,
};
use crate::terminal::hyperlinks::hyperlinks_get;
use crate::terminal::screen::screen_reset_hyperlinks;
use crate::terminal::utf8::utf8_stravis;
use std::ffi::CString;

pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{INT_MIN, SHRT_MAX};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
use crate::platform::libc_bindings::{free, memcpy, snprintf, strlen};
pub const GRID_STRING_WITH_SEQUENCES: i32 = 0x1 as i32;
pub const GRID_STRING_ESCAPE_SEQUENCES: i32 = 0x2 as i32;
pub const GRID_STRING_TRIM_SPACES: i32 = 0x4 as i32;
pub const GRID_STRING_EMPTY_CELLS: i32 = 0x10 as i32;
use crate::command::cmd::CmdEntryFlags;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub static cmd_capture_pane_entry: cmd_entry = cmd_entry {
    name: c"capture-pane",
    alias: Some(c"capturep"),
    args: args_parse {
        template: c"ab:CeE:FHIJLMNpPqRS:Tt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aCeFHIJLMNpPqRT] [-b buffer-name] [-E end-line] [-S start-line] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_capture_pane_exec,
};
pub static cmd_clear_history_entry: cmd_entry = cmd_entry {
    name: c"clear-history",
    alias: Some(c"clearhist"),
    args: args_parse {
        template: c"Ht:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-H] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_capture_pane_exec,
};
unsafe extern "C" fn cmd_capture_pane_append(
    mut buf: *mut ::core::ffi::c_char,
    mut len: *mut usize,
    mut line: *const ::core::ffi::c_char,
    mut linelen: usize,
) -> *mut ::core::ffi::c_char {
    buf = xrealloc(buf as *mut ::core::ffi::c_void, *len + linelen + 1) as *mut ::core::ffi::c_char;
    ptr::copy_nonoverlapping(line, buf.offset(*len as isize), linelen);
    *len += linelen;
    return buf;
}
unsafe extern "C" fn cmd_capture_pane_cell(
    mut s: *mut Screen,
    mut xx: u32,
    mut yy: u32,
) -> *mut ::core::ffi::c_char {
    let mut gd: *mut Grid = (*s).grid;
    let mut hl: *mut Hyperlinks = (*s).hyperlinks_ptr();
    let mut gc: Cell = Cell::default();
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut data: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut link: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut linkid: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut f: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut b: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut u: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut c: [::core::ffi::c_char; 33] = [0; 33];
    let mut flags: CellFlags = CellFlags::empty();
    grid_get_cell(gd, xx, yy, &raw mut gc);
    memcpy(
        &raw mut c as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
        gc.character
            .as_ptr() as *const ::core::ffi::c_void,
        gc.character
            .len() as usize,
    );
    c[gc.character
        .len()] = '\0' as ::core::ffi::c_char;
    utf8_stravis(
        &raw mut data,
        &raw mut c as *mut ::core::ffi::c_char,
        VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL,
    );
    if let Some(hyperlink) = gc
        .link
        .and_then(|link| hyperlinks_get(hl, link))
    {
        xasprintf(
            &raw mut link,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            hyperlink
                .uri()
                .as_ptr(),
        );
        if !hyperlink
            .internal_id()
            .is_empty()
        {
            xasprintf(
                &raw mut linkid,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                hyperlink
                    .internal_id()
                    .as_ptr(),
            );
        } else {
            xasprintf(&raw mut linkid, b"NONE\0".as_ptr() as *const ::core::ffi::c_char);
        }
    } else {
        xasprintf(&raw mut link, b"NONE\0".as_ptr() as *const ::core::ffi::c_char);
        xasprintf(&raw mut linkid, b"NONE\0".as_ptr() as *const ::core::ffi::c_char);
    }
    flags = gc.flags;
    if matches!(gc.foreground, Colour::Palette(_)) {
        flags |= CellFlags::FOREGROUND_256;
    }
    if matches!(gc.background, Colour::Palette(_)) {
        flags |= CellFlags::BACKGROUND_256;
    }
    // Each colour prints as its name and its C encoding in hex.
    xasprintf(
        &raw mut f,
        b"%s[%x]\0".as_ptr() as *const ::core::ffi::c_char,
        CString::from(gc.foreground).as_ptr(),
        i32::from(gc.foreground),
    );
    xasprintf(
        &raw mut b,
        b"%s[%x]\0".as_ptr() as *const ::core::ffi::c_char,
        CString::from(gc.background).as_ptr(),
        i32::from(gc.background),
    );
    xasprintf(
        &raw mut u,
        b"%s[%x]\0".as_ptr() as *const ::core::ffi::c_char,
        CString::from(gc.underline_colour).as_ptr(),
        i32::from(gc.underline_colour),
    );
    xasprintf(
        &raw mut line,
        b"\t\tC %u,%u data=(%u,%u,%s) flags=%s[%x] attr=%s[%x] fg=%s bg=%s us=%s link=%s linkid=%s\n\0".as_ptr()
            as *const ::core::ffi::c_char,
        yy,
        xx,
        gc.character
            .width() as i32,
        gc.character
            .len() as i32,
        data,
        grid_cell_flags_string(flags).as_ptr(),
        flags.bits() as u32,
        grid_cell_attr_string(gc.attributes).as_ptr(),
        gc.attributes
            .bits() as i32,
        f,
        b,
        u,
        link,
        linkid,
    );
    free(f as *mut ::core::ffi::c_void);
    free(b as *mut ::core::ffi::c_void);
    free(u as *mut ::core::ffi::c_void);
    free(link as *mut ::core::ffi::c_void);
    free(linkid as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
    return line;
}
unsafe extern "C" fn cmd_capture_pane_grid(
    mut wp: *mut window_pane,
    mut len: *mut usize,
) -> *mut ::core::ffi::c_char {
    let mut s: *mut Screen = &raw mut (*wp).base;
    let mut gd: *mut Grid = (*s).grid;
    let mut gl: *mut Line = ptr::null_mut();
    let mut od: *mut Osc133Marks = ptr::null_mut();
    let mut buf: *mut ::core::ffi::c_char = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut p: [::core::ffi::c_char; 11] = [0; 11];
    let mut yy: u32 = 0;
    let mut xx: u32 = 0;
    let mut total: u32 = (*gd).history_size + (*gd).height;
    xasprintf(
        &raw mut line,
        b"G %ux%u (%u/%u)\n\0".as_ptr() as *const ::core::ffi::c_char,
        (*gd).width,
        (*gd).height,
        (*gd).history_size,
        (*gd).history_limit,
    );
    buf = cmd_capture_pane_append(buf, len, line, strlen(line));
    free(line as *mut ::core::ffi::c_void);
    yy = 0 as u32;
    while yy < total {
        gl = grid_get_line(gd, yy);
        if yy < (*gd).history_size {
            snprintf(
                &raw mut p as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 11]>(),
                b"-\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else {
            snprintf(
                &raw mut p as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 11]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                yy - (*gd).history_size,
            );
        }
        od = &raw mut (*gl).marks;
        if (*gl)
            .flags
            .intersects(LineFlags::OSC133)
        {
            xasprintf(
                &raw mut line,
                b"\tL %u (%s) flags=%s[%x] %u/%u osc133=%u,%u,%u,%u,%u\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
                yy,
                &raw mut p as *mut ::core::ffi::c_char,
                grid_line_flags_string((*gl).flags).as_ptr(),
                (*gl)
                    .flags
                    .bits() as i32,
                (*gl).used_cell_count() as i32,
                (*gl).stored_cell_count() as i32,
                (*od).prompt_column as i32,
                (*od).command_column as i32,
                (*od).output_start_column as i32,
                (*od).output_end_column as i32,
                (*od).exit_status as i32,
            );
        } else {
            xasprintf(
                &raw mut line,
                b"\tL %u (%s) flags=%s[%x] %u/%u\n\0".as_ptr() as *const ::core::ffi::c_char,
                yy,
                &raw mut p as *mut ::core::ffi::c_char,
                grid_line_flags_string((*gl).flags).as_ptr(),
                (*gl)
                    .flags
                    .bits() as i32,
                (*gl).used_cell_count() as i32,
                (*gl).stored_cell_count() as i32,
            );
        }
        buf = cmd_capture_pane_append(buf, len, line, strlen(line));
        free(line as *mut ::core::ffi::c_void);
        xx = 0 as u32;
        while xx < (*gd).width {
            line = cmd_capture_pane_cell(s, xx, yy);
            buf = cmd_capture_pane_append(buf, len, line, strlen(line));
            free(line as *mut ::core::ffi::c_void);
            xx += 1;
        }
        yy += 1;
    }
    return buf;
}
unsafe extern "C" fn cmd_capture_pane_pending(
    mut args: *mut Args,
    mut wp: *mut window_pane,
    mut len: *mut usize,
) -> *mut ::core::ffi::c_char {
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tmp: [::core::ffi::c_char; 5] = [0; 5];
    let pending = input_pending(
        (*wp)
            .ictx
            .as_deref()
            .expect("pane parser initialized"),
    );
    buf = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    if args_has(args, b'C') != 0 {
        for &byte in pending {
            if byte >= b' ' && byte != b'\\' {
                // snprintf's buffer is a C string; the byte is ASCII here.
                tmp[0] = byte as ::core::ffi::c_char;
                tmp[1] = 0;
            } else {
                snprintf(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 5]>(),
                    b"\\%03hho\0".as_ptr() as *const ::core::ffi::c_char,
                    i32::from(byte),
                );
            }
            buf = cmd_capture_pane_append(
                buf,
                len,
                &raw mut tmp as *mut ::core::ffi::c_char,
                strlen(&raw mut tmp as *mut ::core::ffi::c_char),
            );
        }
    } else {
        buf = cmd_capture_pane_append(
            buf,
            len,
            pending
                .as_ptr()
                .cast(),
            pending.len(),
        );
    }
    return buf;
}
unsafe extern "C" fn cmd_capture_pane_hyperlinks(
    mut gd: *mut Grid,
    mut s: *mut Screen,
    mut py: u32,
    mut links: *mut u32,
    mut nlinks: *mut u32,
    mut len: *mut usize,
) -> *mut ::core::ffi::c_char {
    let mut gl: *const Line = grid_peek_line(gd, py);
    let mut gc: Cell = Cell::default();
    let mut line: *mut ::core::ffi::c_char = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    *len = 0 as usize;
    if (*s)
        .hyperlinks
        .is_none()
        || !(*gl)
            .flags
            .contains(LineFlags::HYPERLINK)
    {
        return line;
    }
    i = 0 as u32;
    while i < (*gl).used_cell_count() {
        grid_get_cell(gd, i, py, &raw mut gc);
        if let Some(link) = gc.link {
            let raw_link = u32::from(link);
            j = 0 as u32;
            while j < *nlinks {
                if *links.offset(j as isize) == raw_link {
                    break;
                }
                j += 1;
            }
            if j == *nlinks {
                if let Some(hyperlink) = hyperlinks_get((*s).hyperlinks_ptr(), link) {
                    let uri = hyperlink
                        .uri()
                        .as_ptr();
                    if *nlinks == (*gd).width {
                        break;
                    }
                    let c2rust_fresh9 = *nlinks;
                    *nlinks += 1;
                    *links.offset(c2rust_fresh9 as isize) = raw_link;
                    if *len != 0 as usize {
                        line = cmd_capture_pane_append(
                            line,
                            len,
                            b" \0".as_ptr() as *const ::core::ffi::c_char,
                            1 as usize,
                        );
                    }
                    line = cmd_capture_pane_append(line, len, uri, strlen(uri));
                }
            }
        }
        i += 1;
    }
    return line;
}
/// Absolute grid line for a `-S`/`-E` number. Negative numbers count back from
/// the cursor line into history.
fn capture_line(history: u32, height: u32, number: i32) -> u32 {
    let last = history + height - 1;
    let line = if number < 0 && number.unsigned_abs() > history {
        0
    } else if number < 0 {
        history - number.unsigned_abs()
    } else {
        history + number as u32
    };
    if line > last { last } else { line }
}

unsafe fn cmd_capture_pane_history(
    core: CoreHandle,
    mut args: *mut Args,
    mut item: *mut cmdq_item,
    mut wp: *mut window_pane,
    mut len: *mut usize,
) -> *mut ::core::ffi::c_char {
    let mut gd: *mut Grid = ptr::null_mut();
    let mut gl: *const Line = ptr::null();
    let mut s: *mut Screen = ptr::null_mut();
    let mut gc: *mut Cell = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut n: i32 = 0;
    let mut join_lines: i32 = 0;
    let mut number_lines: i32 = 0;
    let mut flags: i32 = 0 as i32;
    let mut show_flags: i32 = 0;
    let mut show_time: i32 = 0;
    let mut hyperlinks: i32 = 0;
    let mut links: *mut u32 = ptr::null_mut();
    let mut nlinks: u32 = 0 as u32;
    let mut i: u32 = 0;
    let mut sx: u32 = 0;
    let mut top: u32 = 0;
    let mut bottom: u32 = 0;
    let mut tmp: u32 = 0;
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut b: [::core::ffi::c_char; 64] = [0; 64];
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut Sflag: *const ::core::ffi::c_char = ptr::null();
    let mut Eflag: *const ::core::ffi::c_char = ptr::null();
    let mut linelen: usize = 0;
    let pane = &*wp;
    let grid = &*pane
        .base
        .grid;
    sx = grid.width;
    if args_has(args, b'a') != 0 {
        gd = (*wp)
            .base
            .saved_grid
            .as_deref_mut()
            .map_or(ptr::null_mut(), ptr::from_mut);
        if gd.is_null() {
            if args_has(args, 'q' as u8) == 0 {
                cmdq_error_fmt(item, |message| message.bytes(b"no alternate screen"));
                return ptr::null_mut();
            }
            return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        s = &raw mut (*wp).base;
    } else if args_has(args, 'M' as u8) != 0 {
        wme = (*wp).current_mode();
        let mode_screen = if wme.is_null() {
            None
        } else {
            crate::mux::window::window_mode_call(wme, |mode| mode.screen(wme))
        };
        if let Some(mode_screen) = mode_screen {
            s = mode_screen;
            gd = (*s).grid;
        } else {
            s = &raw mut (*wp).base;
            gd = (*wp)
                .base
                .grid;
        }
    } else {
        s = &raw mut (*wp).base;
        gd = (*wp)
            .base
            .grid;
    }
    let last_line = (*gd).history_size + (*gd).height - 1;
    Sflag = args_get(args, 'S' as u8);
    if !Sflag.is_null() && std::ffi::CStr::from_ptr(Sflag) == c"-" {
        top = 0 as u32;
    } else {
        n = args_strtonum_and_expand(
            core,
            args,
            'S' as u8,
            INT_MIN as i64,
            SHRT_MAX as i64,
            item,
            &raw mut cause,
        ) as i32;
        if !cause.is_null() {
            top = (*gd).history_size;
            free(cause as *mut ::core::ffi::c_void);
            if top > last_line {
                top = last_line;
            }
        } else {
            top = capture_line((*gd).history_size, (*gd).height, n);
        }
    }
    Eflag = args_get(args, 'E' as u8);
    if !Eflag.is_null() && std::ffi::CStr::from_ptr(Eflag) == c"-" {
        bottom = last_line;
    } else {
        n = args_strtonum_and_expand(
            core,
            args,
            'E' as u8,
            INT_MIN as i64,
            SHRT_MAX as i64,
            item,
            &raw mut cause,
        ) as i32;
        if !cause.is_null() {
            bottom = last_line;
            free(cause as *mut ::core::ffi::c_void);
        } else {
            bottom = capture_line((*gd).history_size, (*gd).height, n);
        }
    }
    if bottom < top {
        tmp = bottom;
        bottom = top;
        top = tmp;
    }
    join_lines = args_has(args, 'J' as u8);
    if args_has(args, 'e' as u8) != 0 {
        flags |= GRID_STRING_WITH_SEQUENCES;
    }
    if args_has(args, 'C' as u8) != 0 {
        flags |= GRID_STRING_ESCAPE_SEQUENCES;
    }
    if join_lines == 0 && args_has(args, 'T' as u8) == 0 {
        flags |= GRID_STRING_EMPTY_CELLS;
    }
    if join_lines == 0 && args_has(args, 'N' as u8) == 0 {
        flags |= GRID_STRING_TRIM_SPACES;
    }
    number_lines = args_has(args, 'L' as u8);
    show_flags = args_has(args, b'F');
    show_time = args_has(args, 'I' as u8);
    hyperlinks = args_has(args, 'H' as u8);
    if hyperlinks != 0 {
        links = xreallocarray(NULL, (*gd).width as usize, size_of::<u32>()) as *mut u32;
    }
    i = top;
    while i <= bottom {
        if hyperlinks != 0 {
            line = cmd_capture_pane_hyperlinks(gd, s, i, links, &raw mut nlinks, &raw mut linelen);
        } else {
            line = grid_string_cells(gd, 0 as u32, i, sx, &raw mut gc, flags, s);
            linelen = strlen(line);
        }
        if hyperlinks != 0 && linelen == 0 as usize {
            free(line as *mut ::core::ffi::c_void);
        } else {
            gl = grid_peek_line(gd, i);
            if number_lines != 0 {
                if i >= (*gd).history_size {
                    n = (i - (*gd).history_size) as i32;
                } else {
                    n = i as i32 - (*gd).history_size as i32;
                }
                n = snprintf(
                    &raw mut b as *mut ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 64]>(),
                    b"%d \0".as_ptr() as *const ::core::ffi::c_char,
                    n,
                );
                if n >= 0 as i32 {
                    buf = cmd_capture_pane_append(buf, len, &raw mut b as *mut ::core::ffi::c_char, n as usize);
                }
            }
            if show_time != 0 {
                n = snprintf(
                    &raw mut b as *mut ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 64]>(),
                    b"%llu \0".as_ptr() as *const ::core::ffi::c_char,
                    grid_line_time(gl) as u64,
                );
                if n >= 0 as i32 {
                    buf = cmd_capture_pane_append(buf, len, &raw mut b as *mut ::core::ffi::c_char, n as usize);
                }
            }
            if show_flags != 0 {
                cp = &raw mut b as *mut ::core::ffi::c_char;
                *cp = '\0' as ::core::ffi::c_char;
                if (*gl)
                    .flags
                    .contains(LineFlags::DEAD)
                {
                    let c2rust_fresh0 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh0 = 'D' as ::core::ffi::c_char;
                }
                if (*gl)
                    .flags
                    .contains(LineFlags::HYPERLINK)
                {
                    let c2rust_fresh1 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh1 = 'H' as ::core::ffi::c_char;
                }
                if (*gl)
                    .flags
                    .contains(LineFlags::START_OUTPUT)
                {
                    let c2rust_fresh2 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh2 = 'O' as ::core::ffi::c_char;
                }
                if (*gl)
                    .flags
                    .contains(LineFlags::START_PROMPT)
                {
                    let c2rust_fresh3 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh3 = 'P' as ::core::ffi::c_char;
                }
                if (*gl)
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    let c2rust_fresh4 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh4 = 'W' as ::core::ffi::c_char;
                }
                if (*gl)
                    .flags
                    .contains(LineFlags::EXTENDED)
                {
                    let c2rust_fresh5 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh5 = 'X' as ::core::ffi::c_char;
                }
                if &raw mut b as *mut ::core::ffi::c_char == cp {
                    let c2rust_fresh6 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh6 = '-' as ::core::ffi::c_char;
                }
                let c2rust_fresh7 = cp;
                cp = cp.offset(1);
                *c2rust_fresh7 = ' ' as ::core::ffi::c_char;
                *cp = '\0' as ::core::ffi::c_char;
                buf = cmd_capture_pane_append(
                    buf,
                    len,
                    &raw mut b as *mut ::core::ffi::c_char,
                    strlen(&raw mut b as *mut ::core::ffi::c_char),
                );
            }
            buf = cmd_capture_pane_append(buf, len, line, linelen);
            if join_lines == 0
                || !(*gl)
                    .flags
                    .contains(LineFlags::WRAPPED)
            {
                let c2rust_fresh8 = *len;
                *len += 1;
                *buf.offset(c2rust_fresh8 as isize) = '\n' as ::core::ffi::c_char;
            }
            free(line as *mut ::core::ffi::c_void);
        }
        i += 1;
    }
    free(links as *mut ::core::ffi::c_void);
    if buf.is_null() {
        buf = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    return buf;
}
unsafe fn cmd_capture_pane_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((&raw const *command).cast_mut());
    let mut c: *mut client = cmdq_get_client(item);
    let mut wp: *mut window_pane = (*cmdq_get_target(item)).pane();
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut bufname: *const ::core::ffi::c_char = ptr::null();
    let mut len: usize = 0;
    if ptr::eq(command.entry(), &cmd_clear_history_entry) {
        window_pane_reset_mode_all(wp);
        grid_clear_history(
            (*wp)
                .base
                .grid,
        );
        if args_has(args, 'H' as u8) != 0 {
            screen_reset_hyperlinks((*wp).screen);
        }
        let pane = &*wp;
        server_redraw_window(pane.window());
        return Ok(CmdFlow::Normal);
    }
    len = 0 as usize;
    if args_has(args, 'R' as u8) != 0 {
        buf = cmd_capture_pane_grid(wp, &raw mut len);
    } else if args_has(args, 'P' as u8) != 0 && args_has(args, 'H' as u8) == 0 {
        buf = cmd_capture_pane_pending(args, wp, &raw mut len);
    } else {
        buf = cmd_capture_pane_history(io.core_handle(), args, item, wp, &raw mut len);
    }
    if buf.is_null() {
        return Err(CmdError);
    }
    if args_has(args, 'p' as u8) != 0 {
        if len > 0 as usize && *buf.offset((len - 1) as isize) as i32 == '\n' as i32 {
            len -= 1;
        }
        if (*c).flags & CLIENT_CONTROL as u64 != 0 {
            // The captured bytes are not a C string: `len` is the only bound,
            // and the sink cuts the line at the first NUL just as `%.*s` did.
            control_write_fmt(c, |line| {
                line.bytes(::core::slice::from_raw_parts(buf.cast::<u8>(), len));
            });
        } else {
            if file_can_print(c) == 0 {
                cmdq_error_fmt(item, |message| message.bytes(b"can't write to client"));
                free(buf as *mut ::core::ffi::c_void);
                return Err(CmdError);
            }
            file_print_buffer(c, buf as *mut ::core::ffi::c_void, len);
            file_print_fmt(c, |message| message.bytes(b"\n"));
        }
        free(buf as *mut ::core::ffi::c_void);
    } else {
        bufname = ptr::null();
        if args_has(args, 'b' as u8) != 0 {
            bufname = args_get(args, 'b' as u8);
        }
        if paste_set(buf, len, bufname, &raw mut cause) != 0 as i32 {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            free(buf as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::capture_line;

    #[test]
    fn negative_start_counts_back_into_history_and_clamps() {
        assert_eq!(capture_line(100, 24, -5), 95);
        assert_eq!(capture_line(3, 24, -5), 0);
        assert_eq!(capture_line(100, 24, 10), 110);
    }
}

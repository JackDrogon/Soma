use crate::app::file::{file_can_print, file_print_buffer, file_print_fmt};
pub use crate::app::server_client::Client;
use crate::command::arguments::Args;
use crate::command::arguments::args_strtonum_and_expand;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};

pub use crate::mux::window::Pane;
use crate::terminal::grid::{CellFlags, Grid, GridStringFlags, LineFlags};
use crate::terminal::input::input_pending;
pub use crate::terminal::screen::Screen;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::paste::paste_set_bytes;
use crate::app::server_fn::server_redraw_window;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_queue::CmdCtx;
use crate::mux::window::window_pane_reset_mode_all;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::xmalloc::{xrealloc, xstrdup};
use crate::terminal::colour::Colour;
use crate::terminal::grid::grid_default_cell;
use crate::terminal::utf8::strvis_bytes;
use std::ffi::CString;

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::{INT_MIN, SHRT_MAX};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
use crate::platform::libc_bindings::{free, snprintf, strlen};

pub static cmd_capture_pane_entry: CommandEntry = CommandEntry {
    name: c"capture-pane",
    alias: Some(c"capturep"),
    args: ArgumentParseSpec {
        template: c"ab:CeE:FHIJLMNpPqRS:Tt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aCeFHIJLMNpPqRT] [-b buffer-name] [-E end-line] [-S start-line] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_capture_pane_exec,
};
pub static cmd_clear_history_entry: CommandEntry = CommandEntry {
    name: c"clear-history",
    alias: Some(c"clearhist"),
    args: ArgumentParseSpec {
        template: c"Ht:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-H] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_capture_pane_exec,
};
unsafe fn cmd_capture_pane_append(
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
fn cmd_capture_pane_cell(screen: &Screen, xx: u32, yy: u32) -> CString {
    let grid = screen.grid();
    let hyperlinks = screen
        .hyperlinks
        .as_ref();
    let gc = grid.cell(xx, yy);
    let data = strvis_bytes(
        gc.character
            .as_bytes(),
        VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL,
    );
    let data = build_c_string_or_fatal(|value| value.bytes(&data));
    let (link, link_id) = if let Some(hyperlink) = gc
        .link
        .and_then(|link| hyperlinks?.get(link))
    {
        let link = build_c_string_or_fatal(|value| value.bytes(hyperlink.uri()));
        let link_id = if hyperlink
            .internal_id()
            .is_empty()
        {
            build_c_string_or_fatal(|value| value.bytes(b"NONE"))
        } else {
            build_c_string_or_fatal(|value| value.bytes(hyperlink.internal_id()))
        };
        (link, link_id)
    } else {
        (
            build_c_string_or_fatal(|value| value.bytes(b"NONE")),
            build_c_string_or_fatal(|value| value.bytes(b"NONE")),
        )
    };
    let mut flags = gc.flags;
    if matches!(gc.foreground, Colour::Palette(_)) {
        flags |= CellFlags::FOREGROUND_256;
    }
    if matches!(gc.background, Colour::Palette(_)) {
        flags |= CellFlags::BACKGROUND_256;
    }
    let foreground = CString::from(gc.foreground);
    let background = CString::from(gc.background);
    let underline = CString::from(gc.underline_colour);
    let flag_names = flags.names();
    let attribute_names = gc
        .attributes
        .names();
    // Colour::Unset encodes as -1; C `%x` prints that bit pattern as unsigned hex.
    build_c_string_or_fatal(|out| {
        write!(
            out,
            "\t\tC {yy},{xx} data=({},{},",
            gc.character
                .width(),
            gc.character
                .len(),
        );
        out.bytes(data.as_bytes());
        out.bytes(b") flags=");
        out.bytes(flag_names.as_bytes());
        write!(out, "[{:x}] attr=", flags.bits());
        out.bytes(attribute_names.as_bytes());
        write!(
            out,
            "[{:x}] fg=",
            gc.attributes
                .bits()
        );
        out.bytes(foreground.as_bytes());
        write!(out, "[{:x}] bg=", i32::from(gc.foreground) as u32);
        out.bytes(background.as_bytes());
        write!(out, "[{:x}] us=", i32::from(gc.background) as u32);
        out.bytes(underline.as_bytes());
        write!(out, "[{:x}] link=", i32::from(gc.underline_colour) as u32);
        out.bytes(link.as_bytes());
        out.bytes(b" linkid=");
        out.bytes(link_id.as_bytes());
        out.bytes(b"\n");
    })
}
unsafe fn cmd_capture_pane_grid(wp: *mut Pane, len: *mut usize) -> *mut ::core::ffi::c_char {
    // SAFETY: wp is the live target pane for this synchronous dump.
    let pane = &*wp;
    let screen = &pane.base;
    let grid = screen.grid();
    let mut buf: *mut ::core::ffi::c_char = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    let total = grid.history_size + grid.height;
    let header = build_c_string_or_fatal(|out| {
        write!(out, "G {}x{} ({}/{})\n", grid.width, grid.height, grid.history_size, grid.history_limit,);
    });
    buf = cmd_capture_pane_append(
        buf,
        len,
        header.as_ptr(),
        header
            .as_bytes()
            .len(),
    );
    let mut yy = 0u32;
    while yy < total {
        let gl = grid.line(yy);
        let flag_names = gl
            .flags
            .names();
        let line = build_c_string_or_fatal(|out| {
            write!(out, "\tL {yy} (");
            if yy < grid.history_size {
                out.bytes(b"-");
            } else {
                write!(out, "{}", yy - grid.history_size);
            }
            out.bytes(b") flags=");
            out.bytes(flag_names.as_bytes());
            write!(
                out,
                "[{:x}] {}/{}",
                gl.flags
                    .bits(),
                gl.used_cell_count(),
                gl.stored_cell_count(),
            );
            if gl
                .flags
                .intersects(LineFlags::OSC133)
            {
                let marks = &gl.marks;
                write!(
                    out,
                    " osc133={},{},{},{},{}",
                    marks.prompt_column,
                    marks.command_column,
                    marks.output_start_column,
                    marks.output_end_column,
                    marks.exit_status,
                );
            }
            out.bytes(b"\n");
        });
        buf = cmd_capture_pane_append(
            buf,
            len,
            line.as_ptr(),
            line.as_bytes()
                .len(),
        );
        let mut xx = 0u32;
        while xx < grid.width {
            let cell = cmd_capture_pane_cell(screen, xx, yy);
            buf = cmd_capture_pane_append(
                buf,
                len,
                cell.as_ptr(),
                cell.as_bytes()
                    .len(),
            );
            xx += 1;
        }
        yy += 1;
    }
    buf
}
unsafe fn cmd_capture_pane_pending(
    arguments: &Args,
    mut wp: *mut Pane,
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
    if arguments.flag_count(b'C') != 0 {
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
fn cmd_capture_pane_hyperlinks(grid: &Grid, screen: &Screen, py: u32, links: &mut Vec<u32>) -> Vec<u8> {
    let grid_line = grid
        .peek_line(py)
        .expect("capture range is inside the grid");
    let mut line = Vec::new();
    if screen
        .hyperlinks
        .is_none()
        || !grid_line
            .flags
            .contains(LineFlags::HYPERLINK)
    {
        return line;
    }
    for i in 0..grid_line.used_cell_count() {
        let gc = grid.cell(i, py);
        let Some(link) = gc.link else {
            continue;
        };
        let raw_link = u32::from(link);
        if links.contains(&raw_link) {
            continue;
        }
        let Some(hyperlink) = screen
            .hyperlinks
            .as_ref()
            .and_then(|hyperlinks| hyperlinks.get(link))
        else {
            continue;
        };
        if links.len() == grid.width as usize {
            break;
        }
        links.push(raw_link);
        if !line.is_empty() {
            line.push(b' ');
        }
        line.extend_from_slice(hyperlink.uri());
    }
    line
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
    ctx: &CmdCtx<'_, '_>,
    mut args: *mut Args,
    mut wp: *mut Pane,
    mut len: *mut usize,
) -> *mut ::core::ffi::c_char {
    let arguments = &*args;
    let mut last_cell = grid_default_cell;
    let mut n: i32 = 0;
    let mut join_lines: i32 = 0;
    let mut number_lines: i32 = 0;
    let mut flags = GridStringFlags::empty();
    let mut show_flags: i32 = 0;
    let mut show_time: i32 = 0;
    let mut hyperlinks: i32 = 0;
    let mut links = Vec::new();
    let mut i: u32 = 0;
    let mut sx: u32 = 0;
    let mut top: u32 = 0;
    let mut bottom: u32 = 0;
    let mut tmp: u32 = 0;
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut b: [::core::ffi::c_char; 64] = [0; 64];
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let pane = &*wp;
    let alternate = arguments.flag_count(b'a') != 0;
    let screen_pointer = if alternate {
        if pane
            .base
            .saved_grid
            .is_none()
        {
            if arguments.flag_count(b'q') == 0 {
                ctx.error_fmt(|message| message.bytes(b"no alternate screen"));
                return ptr::null_mut();
            }
            return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        ptr::from_ref(&pane.base).cast_mut()
    } else if arguments.flag_count(b'M') != 0 {
        let mode_screen = if let Some(mode_id) = (*wp).current_mode_id() {
            ctx.core()
                .with_mode(mode_id, |mode| mode.screen())
                .flatten()
        } else {
            None
        };
        if let Some(mode_screen) = mode_screen {
            mode_screen
        } else {
            ptr::from_ref(&pane.base).cast_mut()
        }
    } else {
        ptr::from_ref(&pane.base).cast_mut()
    };
    let screen = &*screen_pointer;
    let (history_size, height) = if alternate {
        let grid = screen
            .saved_grid
            .as_deref()
            .expect("alternate grid checked above");
        (grid.history_size, grid.height)
    } else {
        let grid = screen.grid();
        (grid.history_size, grid.height)
    };
    // Lines are cut at the pane's own width even when the alternate or mode grid
    // is wider; only the hyperlink table follows the captured grid.
    sx = pane
        .base
        .grid()
        .width;
    let last_line = history_size + height - 1;
    if matches!(arguments.get(b'S'), Some(value) if value == b"-") {
        top = 0 as u32;
    } else {
        n = args_strtonum_and_expand(
            ctx.core_handle(),
            args,
            'S' as u8,
            INT_MIN as i64,
            SHRT_MAX as i64,
            ctx.item_id(),
            &raw mut cause,
        ) as i32;
        if !cause.is_null() {
            top = history_size;
            free(cause as *mut ::core::ffi::c_void);
            if top > last_line {
                top = last_line;
            }
        } else {
            top = capture_line(history_size, height, n);
        }
    }
    if matches!(arguments.get(b'E'), Some(value) if value == b"-") {
        bottom = last_line;
    } else {
        n = args_strtonum_and_expand(
            ctx.core_handle(),
            args,
            'E' as u8,
            INT_MIN as i64,
            SHRT_MAX as i64,
            ctx.item_id(),
            &raw mut cause,
        ) as i32;
        if !cause.is_null() {
            bottom = last_line;
            free(cause as *mut ::core::ffi::c_void);
        } else {
            bottom = capture_line(history_size, height, n);
        }
    }
    if bottom < top {
        tmp = bottom;
        bottom = top;
        top = tmp;
    }
    join_lines = i32::from(arguments.flag_count(b'J') != 0);
    if arguments.flag_count(b'e') != 0 {
        flags.insert(GridStringFlags::WITH_SEQUENCES);
    }
    if arguments.flag_count(b'C') != 0 {
        flags.insert(GridStringFlags::ESCAPE_SEQUENCES);
    }
    if join_lines == 0 && arguments.flag_count(b'T') == 0 {
        flags.insert(GridStringFlags::EMPTY_CELLS);
    }
    if join_lines == 0 && arguments.flag_count(b'N') == 0 {
        flags.insert(GridStringFlags::TRIM_SPACES);
    }
    number_lines = i32::from(arguments.flag_count(b'L') != 0);
    show_flags = i32::from(arguments.flag_count(b'F') != 0);
    show_time = i32::from(arguments.flag_count(b'I') != 0);
    hyperlinks = i32::from(arguments.flag_count(b'H') != 0);
    let screen = &*screen_pointer;
    let grid = if alternate {
        screen
            .saved_grid
            .as_deref()
            .expect("alternate grid checked above")
    } else {
        screen.grid()
    };
    i = top;
    while i <= bottom {
        let line = if hyperlinks != 0 {
            cmd_capture_pane_hyperlinks(grid, screen, i, &mut links)
        } else {
            grid.string_cells(0, i, sx, Some(&mut last_cell), flags, Some(screen))
        };
        if hyperlinks == 0 || !line.is_empty() {
            let grid_line = grid
                .peek_line(i)
                .expect("capture range is inside the grid");
            if number_lines != 0 {
                if i >= grid.history_size {
                    n = (i - grid.history_size) as i32;
                } else {
                    n = i as i32 - grid.history_size as i32;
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
                    grid_line.time_seconds() as u64,
                );
                if n >= 0 as i32 {
                    buf = cmd_capture_pane_append(buf, len, &raw mut b as *mut ::core::ffi::c_char, n as usize);
                }
            }
            if show_flags != 0 {
                cp = &raw mut b as *mut ::core::ffi::c_char;
                *cp = '\0' as ::core::ffi::c_char;
                if grid_line
                    .flags
                    .contains(LineFlags::DEAD)
                {
                    let c2rust_fresh0 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh0 = 'D' as ::core::ffi::c_char;
                }
                if grid_line
                    .flags
                    .contains(LineFlags::HYPERLINK)
                {
                    let c2rust_fresh1 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh1 = 'H' as ::core::ffi::c_char;
                }
                if grid_line
                    .flags
                    .contains(LineFlags::START_OUTPUT)
                {
                    let c2rust_fresh2 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh2 = 'O' as ::core::ffi::c_char;
                }
                if grid_line
                    .flags
                    .contains(LineFlags::START_PROMPT)
                {
                    let c2rust_fresh3 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh3 = 'P' as ::core::ffi::c_char;
                }
                if grid_line
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    let c2rust_fresh4 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh4 = 'W' as ::core::ffi::c_char;
                }
                if grid_line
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
            buf = cmd_capture_pane_append(
                buf,
                len,
                line.as_ptr()
                    .cast(),
                line.len(),
            );
            if join_lines == 0
                || !grid_line
                    .flags
                    .contains(LineFlags::WRAPPED)
            {
                let c2rust_fresh8 = *len;
                *len += 1;
                *buf.offset(c2rust_fresh8 as isize) = '\n' as ::core::ffi::c_char;
            }
        }
        i += 1;
    }
    if buf.is_null() {
        buf = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    return buf;
}
unsafe fn cmd_capture_pane_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((&raw const *command).cast_mut());
    let arguments = &*args;
    let mut c: *mut Client = ctx.client();
    let mut wp: *mut Pane = (*ctx.target()).pane();
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: usize = 0;
    if ptr::eq(command.entry(), &cmd_clear_history_entry) {
        window_pane_reset_mode_all(wp);
        ((*wp)
            .base
            .grid_mut())
        .clear_history();
        if arguments.flag_count(b'H') != 0 {
            (&mut *(&*wp).screen()).reset_hyperlinks();
        }
        let pane = &*wp;
        server_redraw_window(pane.window());
        return Ok(CmdFlow::Normal);
    }
    len = 0 as usize;
    if arguments.flag_count(b'R') != 0 {
        buf = cmd_capture_pane_grid(wp, &raw mut len);
    } else if arguments.flag_count(b'P') != 0 && arguments.flag_count(b'H') == 0 {
        buf = cmd_capture_pane_pending(arguments, wp, &raw mut len);
    } else {
        buf = cmd_capture_pane_history(ctx, args, wp, &raw mut len);
    }
    if buf.is_null() {
        return Err(CmdError);
    }
    if arguments.flag_count(b'p') != 0 {
        if len > 0 as usize && *buf.offset((len - 1) as isize) as i32 == '\n' as i32 {
            len -= 1;
        }
        if (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            // The captured bytes are not a C string: `len` is the only bound,
            // and the sink cuts the line at the first NUL just as `%.*s` did.
            let client = ctx
                .client_key()
                .expect("control command is missing its client key");
            ctx.core()
                .control(client)
                .write_fmt(|line| {
                    line.bytes(::core::slice::from_raw_parts(buf.cast::<u8>(), len));
                });
        } else {
            if !file_can_print(c) {
                ctx.error_fmt(|message| message.bytes(b"can't write to client"));
                free(buf as *mut ::core::ffi::c_void);
                return Err(CmdError);
            }
            file_print_buffer(c, ::core::slice::from_raw_parts(buf.cast::<u8>(), len));
            file_print_fmt(c, |message| message.bytes(b"\n"));
        }
        free(buf as *mut ::core::ffi::c_void);
    } else {
        let bytes = ::core::slice::from_raw_parts(buf.cast::<u8>(), len).to_vec();
        free(buf.cast());
        let name = arguments
            .get(b'b')
            .map(AsRef::as_ref);
        if let Err(error) = paste_set_bytes(ctx.core(), bytes, name) {
            let cause = error.message();
            ctx.error_fmt(|message| message.bytes(&cause));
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

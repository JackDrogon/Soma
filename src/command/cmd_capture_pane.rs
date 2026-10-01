use crate::app::core::CoreState;
use crate::app::file::FileOutput;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};

use crate::terminal::grid::{CellFlags, Grid, GridStringFlags, LineFlags};
use crate::terminal::input::input_pending;
pub use crate::terminal::screen::Screen;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::paste::paste_set_bytes;
use crate::command::cmd_queue::CmdCtx;
use crate::mux::window::ModeId;
use crate::mux::window::window_pane_reset_mode_all;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::terminal::colour::Colour;
use crate::terminal::grid::grid_default_cell;
use crate::terminal::utf8::strvis_bytes;
use std::ffi::CString;
use std::ops::RangeInclusive;

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::{INT_MIN, SHRT_MAX};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};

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
fn cmd_capture_pane_grid(screen: &Screen) -> Vec<u8> {
    let grid = screen.grid();
    let mut buffer = Vec::new();
    let total = grid.history_size + grid.height;
    let header = build_c_string_or_fatal(|out| {
        write!(out, "G {}x{} ({}/{})\n", grid.width, grid.height, grid.history_size, grid.history_limit,);
    });
    buffer.extend_from_slice(header.as_bytes());
    for yy in 0..total {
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
        buffer.extend_from_slice(line.as_bytes());
        for xx in 0..grid.width {
            let cell = cmd_capture_pane_cell(screen, xx, yy);
            buffer.extend_from_slice(cell.as_bytes());
        }
    }
    buffer
}
fn cmd_capture_pane_pending(pending: &[u8], escape: bool) -> Vec<u8> {
    if !escape {
        return pending.to_vec();
    }
    let mut buffer = Vec::with_capacity(pending.len());
    for &byte in pending {
        if byte >= b' ' && byte != b'\\' {
            buffer.push(byte);
        } else {
            buffer.extend_from_slice(&[b'\\', b'0' + (byte >> 6), b'0' + ((byte >> 3) & 7), b'0' + (byte & 7)]);
        }
    }
    buffer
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

fn with_capture_mode_screen<R>(core: &CoreState, mode_id: ModeId, read: impl FnOnce(&Screen) -> R) -> Option<R> {
    let screen = core
        .modes()
        .with_mode(mode_id, |mode| mode.screen())??;
    Some(read(&screen))
}

fn cmd_capture_pane_history(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> Option<Vec<u8>> {
    let core = ctx.core();
    let target = ctx.target();
    let alternate = arguments.flag_count(b'a') != 0;
    let selection = core.with_registry(|registry| {
        let pane = target
            .pane_in(registry)
            .expect("capture pane is live");
        let base = pane.base();
        let grid = if alternate {
            base.saved_grid
                .as_deref()?
        } else {
            base.grid()
        };
        let mode_id = if !alternate && arguments.flag_count(b'M') != 0 {
            pane.current_mode_id()
        } else {
            None
        };
        let width = base
            .grid()
            .width;
        Some((mode_id, grid.history_size, grid.height, width))
    });
    let Some((mut mode_id, mut history_size, mut height, width)) = selection else {
        if arguments.flag_count(b'q') == 0 {
            ctx.error_fmt(|message| message.bytes(b"no alternate screen"));
            return None;
        }
        return Some(Vec::new());
    };
    if let Some(id) = mode_id {
        match with_capture_mode_screen(core, id, |screen| {
            let grid = screen.grid();
            (grid.history_size, grid.height)
        }) {
            Some(dimensions) => (history_size, height) = dimensions,
            None => mode_id = None,
        }
    }

    // Expansion can re-enter the registry, so no pane or mode-screen borrow crosses it.
    let last_line = history_size + height - 1;
    let resolve_line = |flag, all_rows, default| {
        if matches!(arguments.get(flag), Some(value) if value == b"-") {
            return all_rows;
        }
        match arguments.number_and_expand(core, ctx.item_id(), flag, INT_MIN as i64, SHRT_MAX as i64) {
            Ok(number) => capture_line(history_size, height, number as i32),
            Err(_) => default,
        }
    };
    let mut top = resolve_line(b'S', 0, history_size.min(last_line));
    let mut bottom = resolve_line(b'E', last_line, last_line);
    if bottom < top {
        std::mem::swap(&mut bottom, &mut top);
    }

    // Lines retain the pane's width; the hyperlink table belongs to the selected screen.
    if let Some(id) = mode_id {
        return with_capture_mode_screen(core, id, |screen| {
            capture_history_lines(core, screen, false, width, top..=bottom, arguments)
        });
    }
    Some(core.with_registry(|registry| {
        let pane = target
            .pane_in(registry)
            .expect("capture pane is live");
        capture_history_lines(core, pane.base(), alternate, width, top..=bottom, arguments)
    }))
}

fn capture_history_lines(
    core: &CoreState,
    screen: &Screen,
    alternate: bool,
    width: u32,
    rows: RangeInclusive<u32>,
    arguments: &Args,
) -> Vec<u8> {
    let grid = if alternate {
        screen
            .saved_grid
            .as_deref()
            .expect("alternate grid checked above")
    } else {
        screen.grid()
    };
    let join_lines = arguments.flag_count(b'J') != 0;
    let mut flags = GridStringFlags::empty();
    flags.set(GridStringFlags::WITH_SEQUENCES, arguments.flag_count(b'e') != 0);
    flags.set(GridStringFlags::ESCAPE_SEQUENCES, arguments.flag_count(b'C') != 0);
    flags.set(GridStringFlags::EMPTY_CELLS, !join_lines && arguments.flag_count(b'T') == 0);
    flags.set(GridStringFlags::TRIM_SPACES, !join_lines && arguments.flag_count(b'N') == 0);
    let number_lines = arguments.flag_count(b'L') != 0;
    let show_flags = arguments.flag_count(b'F') != 0;
    let show_time = arguments.flag_count(b'I') != 0;
    let hyperlinks = arguments.flag_count(b'H') != 0;
    let mut last_cell = grid_default_cell;
    let mut links = Vec::new();
    let mut buffer = Vec::new();
    for row in rows {
        let line = if hyperlinks {
            cmd_capture_pane_hyperlinks(grid, screen, row, &mut links)
        } else {
            grid.string_cells(0, row, width, Some(&mut last_cell), flags, Some(screen))
        };
        if hyperlinks && line.is_empty() {
            continue;
        }
        let grid_line = grid
            .peek_line(row)
            .expect("capture range is inside the grid");
        if number_lines {
            let number = if row >= grid.history_size {
                (row - grid.history_size) as i32
            } else {
                row as i32 - grid.history_size as i32
            };
            buffer.extend_from_slice(format!("{number} ").as_bytes());
        }
        if show_time {
            buffer.extend_from_slice(format!("{} ", grid_line.time_seconds(core) as u64).as_bytes());
        }
        if show_flags {
            let flags_start = buffer.len();
            for (flag, name) in [
                (LineFlags::DEAD, b'D'),
                (LineFlags::HYPERLINK, b'H'),
                (LineFlags::START_OUTPUT, b'O'),
                (LineFlags::START_PROMPT, b'P'),
                (LineFlags::WRAPPED, b'W'),
                (LineFlags::EXTENDED, b'X'),
            ] {
                if grid_line
                    .flags
                    .contains(flag)
                {
                    buffer.push(name);
                }
            }
            if buffer.len() == flags_start {
                buffer.push(b'-');
            }
            buffer.push(b' ');
        }
        buffer.extend_from_slice(&line);
        if !join_lines
            || !grid_line
                .flags
                .contains(LineFlags::WRAPPED)
        {
            buffer.push(b'\n');
        }
    }
    buffer
}
fn cmd_capture_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let pane_key = ctx
        .target()
        .pane_key()
        .expect("capture target pane key");
    if ptr::eq(command.entry(), &cmd_clear_history_entry) {
        window_pane_reset_mode_all(core, pane_key);
        let window = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("capture pane is live");
            pane.base_mut()
                .grid_mut()
                .clear_history();
            // All modes are gone, so the selected screen is the pane-owned base screen.
            if arguments.flag_count(b'H') != 0 {
                pane.base_mut()
                    .reset_hyperlinks(core);
            }
            pane.window_key()
                .expect("capture pane window key")
        });
        crate::app::server_actions::ServerActions::new(core).redraw_window(window);
        return Ok(CmdFlow::Normal);
    }

    let mut buffer = if arguments.flag_count(b'R') != 0 {
        core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("capture pane is live");
            cmd_capture_pane_grid(pane.base())
        })
    } else if arguments.flag_count(b'P') != 0 && arguments.flag_count(b'H') == 0 {
        core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("capture pane is live");
            let pending = input_pending(
                pane.ictx
                    .as_deref()
                    .expect("pane parser initialized"),
            );
            cmd_capture_pane_pending(pending, arguments.flag_count(b'C') != 0)
        })
    } else {
        cmd_capture_pane_history(ctx, arguments).ok_or(CmdError)?
    };
    if arguments.flag_count(b'p') == 0 {
        let name = arguments
            .get(b'b')
            .map(AsRef::as_ref);
        if let Err(error) = paste_set_bytes(core, buffer, name) {
            let cause = error.message();
            ctx.error_fmt(|message| message.bytes(&cause));
            return Err(CmdError);
        }
        return Ok(CmdFlow::Normal);
    }

    if buffer.last() == Some(&b'\n') {
        buffer.pop();
    }
    let client = ctx
        .client_key()
        .expect("capture output has a client");
    let (control, can_print) = core.with_registry(|registry| {
        let client = registry
            .client(client)
            .expect("capture output client is live");
        (
            client
                .flags
                .contains(crate::app::server_client::ClientFlags::CONTROL),
            client.can_print_file(),
        )
    });
    if control {
        core.control_clients()
            .context(client)
            .write_fmt(|line| line.bytes(&buffer));
    } else {
        if !can_print {
            ctx.error_fmt(|message| message.bytes(b"can't write to client"));
            return Err(CmdError);
        }
        core.client_files()
            .print_file_bytes(client, FileOutput::Stdout, &buffer);
        core.client_files()
            .print_file_bytes(client, FileOutput::Stdout, b"\n");
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod mode_screen {
        use super::*;
        use crate::mux::window::{window_pane_reset_mode, window_pane_set_mode};
        use crate::terminal::input::test_support::PaneFixture;
        use crate::ui::window_copy::{window_copy_add, window_view_mode};

        /// Given view-mode output, when captured, then the backing is read and a removed mode is absent.
        #[test]
        fn captures_the_backing_and_releases_it_before_more_output() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert_eq!(window_pane_set_mode(core, pane, None, &window_view_mode, None, None, None), 0);
            window_copy_add(core, pane, 1, |out| out.bytes(b"first"));
            let mode = core.with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .current_mode_id()
                    .unwrap()
            });

            // When
            let first = with_capture_mode_screen(core, mode, |screen| {
                capture_history_lines(core, screen, false, 20, 0..=0, &Args::default())
            });
            window_copy_add(core, pane, 1, |out| out.bytes(b"second"));
            let both = with_capture_mode_screen(core, mode, |screen| {
                capture_history_lines(core, screen, false, 20, 0..=1, &Args::default())
            });

            // Then
            assert_eq!(first, Some(b"first\n".to_vec()), "view backing, not the pane's base");
            assert_eq!(both, Some(b"first\nsecond\n".to_vec()), "later output can mutate the backing");
            window_pane_reset_mode(core, pane);
            assert_eq!(with_capture_mode_screen(core, mode, |_| ()), None, "removed mode has no screen");
        }
    }

    mod history_range {
        use super::*;

        /// Given history and screen rows, when an offset is resolved, then negative offsets count back and clamp.
        #[test]
        fn negative_start_counts_back_into_history_and_clamps() {
            // When / Then
            assert_eq!(capture_line(100, 24, -5), 95);
            assert_eq!(capture_line(3, 24, -5), 0);
            assert_eq!(capture_line(100, 24, 10), 110);
        }

        /// Given a pane with no history, when offsets exceed the visible rows, then both ends clamp.
        #[test]
        fn empty_history_clamps_to_visible_rows() {
            // Given
            let cases = [(-1, 0), (0, 0), (4, 4), (5, 4), (SHRT_MAX, 4)];
            // When / Then
            for (offset, expected) in cases {
                assert_eq!(capture_line(0, 5, offset), expected, "offset {offset}");
            }
        }

        /// Given saved history, when the lowest accepted offset is used, then capture starts at its first row.
        #[test]
        fn accepted_negative_limit_clamps_to_first_history_row() {
            // When / Then
            assert_eq!(capture_line(3, 5, INT_MIN), 0);
            assert_eq!(capture_line(3, 5, -3), 0);
            assert_eq!(capture_line(3, 5, 0), 3);
            assert_eq!(capture_line(3, 5, 5), 7);
        }
    }

    mod pending_bytes {
        use super::*;

        /// Given all possible parser bytes, when captured literally, then no byte is discarded or truncated.
        #[test]
        fn literal_capture_preserves_nul_and_non_utf8() {
            // Given
            let pending: Vec<u8> = (0..=255).collect();
            // When / Then
            assert_eq!(cmd_capture_pane_pending(&pending, false), pending);
        }

        /// Given every parser byte, when escaped, then controls and backslash use the C three-digit octal form.
        #[test]
        fn escaping_matches_octal_format_for_every_byte() {
            for byte in 0..=255 {
                // Given
                let expected = if byte >= b' ' && byte != b'\\' {
                    vec![byte]
                } else {
                    format!("\\{byte:03o}").into_bytes()
                };
                // When / Then
                assert_eq!(cmd_capture_pane_pending(&[byte], true), expected, "byte {byte}");
            }
        }
    }
}

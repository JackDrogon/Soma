use crate::app::core::CoreState;
use crate::app::file::FileOutput;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{ClientError, EmulatorError, Error, UiError};

use crate::terminal::grid::{CellFlags, Grid, GridStringFlags, LineFlags};
pub use crate::terminal::screen::Screen;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::paste::paste_set_bytes;
use crate::command::cmd_queue::CmdCtx;
use crate::mux::window::ModeId;
use crate::platform::bytes::build_c_string;
use crate::terminal::colour::Colour;
use crate::terminal::grid::GRID_DEFAULT_CELL;
use std::ffi::CString;
use std::ops::RangeInclusive;

use crate::command::cmd::CmdEntryFlags;
use crate::platform::compat::vis::VisFlags;

pub static CMD_CAPTURE_PANE_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_CLEAR_HISTORY_ENTRY: CommandEntry = CommandEntry {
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
fn capture_cell_diagnostic(screen: &Screen, column: u32, row: u32) -> Vec<u8> {
    let grid = screen.grid();
    let hyperlinks = screen.hyperlinks();
    let cell = grid.cell(column, row);
    let data = grid
        .utf8()
        .strvis(
            cell.character
                .as_bytes(),
            VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL,
        );
    let data = build_c_string(|value| value.bytes(&data));
    let (link, link_id) = if let Some(hyperlink) = cell
        .link
        .and_then(|link| hyperlinks?.get(link))
    {
        let link = build_c_string(|value| value.bytes(hyperlink.uri()));
        let link_id = if hyperlink
            .internal_id()
            .is_empty()
        {
            build_c_string(|value| value.bytes(b"NONE"))
        } else {
            build_c_string(|value| value.bytes(hyperlink.internal_id()))
        };
        (link, link_id)
    } else {
        (build_c_string(|value| value.bytes(b"NONE")), build_c_string(|value| value.bytes(b"NONE")))
    };
    let mut flags = cell.flags;
    if matches!(cell.foreground, Colour::Palette(_)) {
        flags |= CellFlags::FOREGROUND_256;
    }
    if matches!(cell.background, Colour::Palette(_)) {
        flags |= CellFlags::BACKGROUND_256;
    }
    let foreground = CString::from(cell.foreground);
    let background = CString::from(cell.background);
    let underline = CString::from(cell.underline_colour);
    let flag_names = flags.names();
    let attribute_names = cell
        .attributes
        .names();
    // Colour::Unset encodes as -1; C `%x` prints that bit pattern as unsigned hex.
    build_c_string(|out| {
        write!(
            out,
            "\t\tC {row},{column} data=({},{},",
            cell.character
                .width(),
            cell.character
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
            cell.attributes
                .bits()
        );
        out.bytes(foreground.as_bytes());
        write!(out, "[{:x}] bg=", i32::from(cell.foreground) as u32);
        out.bytes(background.as_bytes());
        write!(out, "[{:x}] us=", i32::from(cell.background) as u32);
        out.bytes(underline.as_bytes());
        write!(out, "[{:x}] link=", i32::from(cell.underline_colour) as u32);
        out.bytes(link.as_bytes());
        out.bytes(b" linkid=");
        out.bytes(link_id.as_bytes());
        out.bytes(b"\n");
    })
    .into_bytes()
}
fn capture_grid_diagnostics(screen: &Screen) -> Vec<u8> {
    let grid = screen.grid();
    let mut buffer = Vec::new();
    let total = grid.history_size() + grid.height();
    let header = build_c_string(|out| {
        writeln!(out, "G {}x{} ({}/{})", grid.width(), grid.height(), grid.history_size(), grid.history_limit(),);
    });
    buffer.extend_from_slice(header.as_bytes());
    for row in 0..total {
        let line = grid.line(row);
        let flag_names = line
            .flags()
            .names();
        let line = build_c_string(|out| {
            write!(out, "\tL {row} (");
            if row < grid.history_size() {
                out.bytes(b"-");
            } else {
                write!(out, "{}", row - grid.history_size());
            }
            out.bytes(b") flags=");
            out.bytes(flag_names.as_bytes());
            write!(
                out,
                "[{:x}] {}/{}",
                line.flags()
                    .bits(),
                line.used_cell_count(),
                line.stored_cell_count(),
            );
            if line
                .flags()
                .intersects(LineFlags::OSC133)
            {
                let marks = line.marks();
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
        for column in 0..grid.width() {
            let cell = capture_cell_diagnostic(screen, column, row);
            buffer.extend_from_slice(&cell);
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
fn capture_hyperlinks(grid: &Grid, screen: &Screen, row: u32, links: &mut Vec<u32>) -> Vec<u8> {
    let grid_line = grid
        .peek_line(row)
        .expect("capture range is inside the grid");
    let mut line = Vec::new();
    if screen
        .hyperlinks()
        .is_none()
        || !grid_line
            .flags()
            .contains(LineFlags::HYPERLINK)
    {
        return line;
    }
    for column in 0..grid_line.used_cell_count() {
        let cell = grid.cell(column, row);
        let Some(link) = cell.link else {
            continue;
        };
        let raw_link = u32::from(link);
        if links.contains(&raw_link) {
            continue;
        }
        let Some(hyperlink) = screen
            .hyperlinks()
            .and_then(|hyperlinks| hyperlinks.get(link))
        else {
            continue;
        };
        if links.len() == grid.width() as usize {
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

fn cmd_capture_pane_history(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> crate::error::Result<Option<Vec<u8>>> {
    let core = ctx.core();
    let target = ctx.target();
    let alternate = arguments.flag_count(b'a') != 0;
    let selection = core.with_registry(|registry| {
        let pane = target
            .pane_in(registry)
            .expect("capture pane is live");
        let base = pane.base();
        let grid = if alternate { base.saved_grid()? } else { base.grid() };
        let mode_id = if !alternate && arguments.flag_count(b'M') != 0 {
            pane.current_mode_id()
        } else {
            None
        };
        let width = base
            .grid()
            .width();
        Some((mode_id, grid.history_size(), grid.height(), width))
    });
    let Some((mut mode_id, mut history_size, mut height, width)) = selection else {
        if arguments.flag_count(b'q') == 0 {
            let error = Error::from(EmulatorError::ScreenAlternateMissing);
            ctx.report(&error);
            return Err(error);
        }
        return Ok(Some(Vec::new()));
    };
    if let Some(id) = mode_id {
        match with_capture_mode_screen(core, id, |screen| {
            let grid = screen.grid();
            (grid.history_size(), grid.height())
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
        match arguments.number_and_expand(core, ctx.item_id(), flag, i64::from(i32::MIN), i64::from(i16::MAX)) {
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
        return Ok(with_capture_mode_screen(core, id, |screen| {
            capture_history_lines(core, screen, false, width, top..=bottom, arguments)
        }));
    }
    Ok(Some(core.with_registry(|registry| {
        let pane = target
            .pane_in(registry)
            .expect("capture pane is live");
        capture_history_lines(core, pane.base(), alternate, width, top..=bottom, arguments)
    })))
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
            .saved_grid()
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
    let mut last_cell = GRID_DEFAULT_CELL;
    let mut links = Vec::new();
    let mut buffer = Vec::new();
    for row in rows {
        let line = if hyperlinks {
            capture_hyperlinks(grid, screen, row, &mut links)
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
            let number = if row >= grid.history_size() {
                (row - grid.history_size()) as i32
            } else {
                row as i32 - grid.history_size() as i32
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
                    .flags()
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
                .flags()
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
    if ptr::eq(command.entry(), &CMD_CLEAR_HISTORY_ENTRY) {
        core.modes()
            .reset_all(pane_key);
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
            capture_grid_diagnostics(pane.base())
        })
    } else if arguments.flag_count(b'P') != 0 && arguments.flag_count(b'H') == 0 {
        let owner = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("capture pane is live");
            pane.input_parser_owner()
                .expect("pane parser initialized")
        });
        core.with_input_parser(owner, |parser| {
            cmd_capture_pane_pending(parser.pending(), arguments.flag_count(b'C') != 0)
        })
        .expect("capture parser is registered")
    } else {
        // The mode can exit while `-S`/`-E` expand; capture then fails without a message.
        cmd_capture_pane_history(ctx, arguments)?.ok_or_else(|| Error::from(UiError::ModeInactive))?
    };
    if arguments.flag_count(b'p') == 0 {
        let name = arguments
            .get(b'b')
            .map(AsRef::as_ref);
        if let Err(error) = paste_set_bytes(core, buffer, name) {
            ctx.report(&error);
            return Err(error);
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
                .flags()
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
            let error = Error::from(ClientError::ConnectionWriteUnavailable);
            ctx.report(&error);
            return Err(error);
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

    mod grid_diagnostics {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given a raw byte cell, when dumped, then its octal spelling and coordinates are preserved.
        #[test]
        fn cell_dump_keeps_escaped_bytes_and_grid_coordinates() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"a\t\\");

            // When / Then
            fixture
                .core()
                .with_registry(|registry| {
                    let screen = registry
                        .pane(fixture.pane())
                        .unwrap()
                        .base();
                    let cell = capture_cell_diagnostic(screen, 8, 0);
                    assert!(cell.starts_with(b"\t\tC 0,8 data=(1,1,\\\\)"), "{cell:?}");
                    let grid = capture_grid_diagnostics(screen);
                    assert!(
                        grid.windows(cell.len())
                            .any(|bytes| bytes == cell)
                    );
                });
        }
    }

    mod screen_data {
        use super::*;
        use crate::terminal::grid::GridFlags;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given scrolled rows, when captured with numbers, then history is negative and the grid header keeps its shape.
        #[test]
        fn history_numbers_and_grid_header_preserve_the_screen_shape() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                let grid = pane
                    .base_mut()
                    .grid_mut();
                grid.set_history_limit(10);
                grid.insert_grid_flags(GridFlags::HISTORY);
            });
            fixture.parse(b"zero\r\none\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix");
            let mut arguments = Args::default();
            arguments.set(b'L', None, false);

            // When / Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                let screen = pane.base();
                assert_eq!(
                    capture_history_lines(core, screen, false, 20, 0..=2, &arguments),
                    b"-2 zero\n-1 one\n0 two\n"
                );
                let dump = capture_grid_diagnostics(screen);
                assert!(dump.starts_with(b"G 20x5 (2/10)\n"), "grid header: {:?}", &dump[..20]);
            });
        }

        /// Given an alternate screen, when capturing its saved grid, then the main screen remains distinct.
        #[test]
        fn alternate_capture_reads_the_saved_main_grid() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"main\x1b[?1049halt");
            let core = fixture.core();

            // When / Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                let screen = pane.base();
                assert_eq!(capture_history_lines(core, screen, true, 20, 0..=0, &Args::default()), b"main\n");
                assert_eq!(
                    capture_history_lines(core, screen, false, 20, 0..=0, &Args::default()),
                    b"    alt\n"
                );
            });
        }

        /// Given repeated and distinct cell links, when capturing links, then each URI appears once in cell order.
        #[test]
        fn hyperlink_capture_deduplicates_links_in_cell_order() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b]8;id=one;https://one\x1b\\aa\x1b]8;id=two;https://two\x1b\\b\x1b]8;;\x1b\\");
            let core = fixture.core();
            let mut links = Vec::new();

            // When / Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                let screen = pane.base();
                assert_eq!(capture_hyperlinks(screen.grid(), screen, 0, &mut links), b"https://one https://two");
                assert_eq!(links.len(), 2, "repeated cells must share a captured link");
            });
        }
    }

    mod mode_screen {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;
        use crate::ui::window_copy::{WINDOW_VIEW_MODE, window_copy_add};

        /// Given view-mode output, when captured, then the backing is read and a removed mode is absent.
        #[test]
        fn captures_the_backing_and_releases_it_before_more_output() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(
                core.modes()
                    .set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None)
            );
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
            core.modes()
                .reset_pane(pane);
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
            let cases = [(-1, 0), (0, 0), (4, 4), (5, 4), (i32::from(i16::MAX), 4)];
            // When / Then
            for (offset, expected) in cases {
                assert_eq!(capture_line(0, 5, offset), expected, "offset {offset}");
            }
        }

        /// Given saved history, when the lowest accepted offset is used, then capture starts at its first row.
        #[test]
        fn accepted_negative_limit_clamps_to_first_history_row() {
            // When / Then
            assert_eq!(capture_line(3, 5, i32::MIN), 0);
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

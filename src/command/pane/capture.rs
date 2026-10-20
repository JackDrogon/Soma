use crate::client::file::{ClientFiles, FileOutput};
use crate::command::CommandBorrow;
use crate::command::args::number_and_expand;
use crate::command::table::{CmdExec, CmdResult};
use crate::control::ControlClients;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, EmulatorError, Error, Result, UiError};
use crate::kernel::model_key::PaneKey;
use crate::kernel::queue_item::QueueFlow;
use crate::language::catalogue::pane::CMD_CLEAR_HISTORY_ENTRY;
use crate::language::{Args, Command};
use crate::server::ServerActions;

use crate::emulator::grid::{Grid, GridStringFlags, LineFlags};
pub use crate::emulator::screen::Screen;
use crate::kernel::cell::CellFlags;
use std::ptr;

use crate::command::queue::CmdCtx;
use crate::kernel::cell::GRID_DEFAULT_CELL;
use crate::kernel::colour::Colour;
use crate::platform::bytes::build_c_string;
use std::ffi::CString;
use std::ops::RangeInclusive;
use std::rc::Rc;

use crate::platform::text_diagnostics::WidthTableExt;
use crate::text::vis::VisFlags;

pub(in crate::command) const CMD_CAPTURE_PANE_EXEC: CmdExec = cmd_capture_pane_exec;
/// Serializes one grid cell's bytes, flags, attributes, colours, and hyperlink identity for `-R` output.
/// Coordinates use absolute grid rows, including history; absent hyperlink data is rendered as `NONE`.
fn capture_cell_diagnostic(screen: &Screen, column: u32, row: u32) -> Vec<u8> {
    let grid = screen.grid();
    let hyperlinks = screen.hyperlinks();
    let cell = grid.cell(column, row);
    let data = grid
        .widths()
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
/// Captures the base grid's diagnostic header, every history/visible line, and all width-sized cells.
/// Includes OSC 133 marks on marked lines without mutating the screen.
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
/// Ports `cmd_capture_pane_pending()` from `cmd-capture-pane.c`.
/// Copies pending parser bytes, optionally encoding controls and backslashes as three-digit octal escapes.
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
/// Collects space-separated hyperlink URIs from an in-range grid row, recording IDs already emitted.
/// Deduplication spans the capture and stops at the grid-width limit; missing/unmarked links emit nothing.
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

/// Ports the history capture path of `cmd-capture-pane.c`, selecting base, saved (`-a`), or mode (`-M`) grid.
/// Resolves `-S`/`-E` outside registry borrows because expansion can re-enter state. Missing alternate
/// grids fail unless `-q`; `None` means the selected mode screen vanished during expansion.
fn cmd_capture_pane_history(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> Result<Option<Vec<u8>>> {
    // Step 1: select the grid and retain only its dimensions before expanding line arguments.
    let command = ctx.command_borrow();
    let mux = command.mux();
    let ui = command.ui();
    let target = ctx.target();
    let alternate = arguments.flag_count(b'a') != 0;
    let selection = mux.with_registry_and_screens(|registry, screens| {
        let pane = target
            .pane_in(registry)
            .expect("capture pane is live");
        let base = screens
            .get(pane.model_key())
            .expect("capture pane screens are live")
            .base();
        let grid = if alternate { base.saved_grid()? } else { base.grid() };
        let mode_id = if !alternate && arguments.flag_count(b'M') != 0 {
            ui.with_pane_ui(pane.model_key(), |ui| ui.current_mode_id())
                .flatten()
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
        let screen = ui
            .with_pane_ui(id.pane(), |ui| ui.copy_mode_backing(id))
            .flatten();
        if let Some(screen) = screen {
            let grid = screen.grid();
            (history_size, height) = (grid.history_size(), grid.height());
        } else {
            mode_id = None;
        }
    }

    // Step 2: resolve start before end; expansion can re-enter state without any screen borrow held.
    let last_line = history_size + height - 1;
    let (min_line, max_line) = (i64::from(i32::MIN), i64::from(i16::MAX));
    let resolve_line = |flag, all_rows, default| {
        if matches!(arguments.get(flag), Some(value) if value == b"-") {
            return all_rows;
        }
        match number_and_expand(arguments, command, ctx.item_id(), flag, min_line, max_line) {
            Ok(number) => capture_line(history_size, height, number as i32),
            Err(_) => default,
        }
    };
    let mut top = resolve_line(b'S', 0, history_size.min(last_line));
    let mut bottom = resolve_line(b'E', last_line, last_line);
    if bottom < top {
        std::mem::swap(&mut bottom, &mut top);
    }

    // Step 3: serialize with the pane's width and the selected screen's hyperlink table.
    if let Some(id) = mode_id {
        let screen = ui
            .with_pane_ui(id.pane(), |ui| ui.copy_mode_backing(id))
            .flatten();
        return Ok(
            screen.map(|screen| capture_history_lines(command, &screen, false, width, top..=bottom, arguments))
        );
    }
    Ok(Some(mux.with_registry_and_screens(|registry, screens| {
        let pane = target
            .pane_in(registry)
            .expect("capture pane is live");
        let base = screens
            .get(pane.model_key())
            .expect("capture pane screens are live")
            .base();
        capture_history_lines(command, base, alternate, width, top..=bottom, arguments)
    })))
}

/// Serializes an inclusive, in-range selection from the chosen grid at the pane's capture width.
/// Applies sequence/escape/space flags, `-J` wrapped-line joining, `-L`/`-I`/`-F` metadata, or `-H`
/// hyperlink output. Port of the row loop in `cmd_capture_pane_history()`; Rust owns the buffers.
/// # Panics
/// A saved grid must already exist when `alternate` is set, and all rows must be inside the grid.
fn capture_history_lines(
    command: CommandBorrow<'_>,
    screen: &Screen,
    alternate: bool,
    width: u32,
    rows: RangeInclusive<u32>,
    arguments: &Args,
) -> Vec<u8> {
    // Step 1: prepare capture-wide options and shared output state before visiting any row.
    let formats = command.formats();
    let grid = if alternate {
        screen
            .saved_grid()
            .expect("alternate grid checked above")
    } else {
        screen.grid()
    };
    let join_lines = arguments.flag_count(b'J') != 0;
    let flags = capture_string_flags(arguments, join_lines);
    let number_lines = arguments.flag_count(b'L') != 0;
    let show_flags = arguments.flag_count(b'F') != 0;
    let show_time = arguments.flag_count(b'I') != 0;
    let hyperlinks = arguments.flag_count(b'H') != 0;
    let mut last_cell = GRID_DEFAULT_CELL;
    let mut links = Vec::new();
    let mut buffer = Vec::new();
    for row in rows {
        // Step 2: render or deduplicate this row before deciding whether it has output at all.
        let line = if hyperlinks {
            capture_hyperlinks(grid, screen, row, &mut links)
        } else {
            grid.string_cells(0, row, width, Some(&mut last_cell), flags, Some(screen))
        };
        if hyperlinks && line.is_empty() {
            continue;
        }
        // Step 3: prepend metadata in number/time/flag order, then append text and its join boundary.
        let grid_line = grid
            .peek_line(row)
            .expect("capture range is inside the grid");
        let line_flags = grid_line.flags();
        if number_lines {
            let number = if row >= grid.history_size() {
                (row - grid.history_size()) as i32
            } else {
                row as i32 - grid.history_size() as i32
            };
            buffer.extend_from_slice(format!("{number} ").as_bytes());
        }
        if show_time {
            let start_time = formats.start_time();
            let time = grid_line.time_seconds(
                start_time
                    .get()
                    .as_second(),
            );
            buffer.extend_from_slice(format!("{} ", time as u64).as_bytes());
        }
        if show_flags {
            append_capture_line_flags(&mut buffer, line_flags);
        }
        buffer.extend_from_slice(&line);
        if !join_lines || !line_flags.contains(LineFlags::WRAPPED) {
            buffer.push(b'\n');
        }
    }
    buffer
}

/// Appends capture's ordered line-flag names, or a dash for an unmarked row, followed by one space.
fn append_capture_line_flags(buffer: &mut Vec<u8>, line_flags: LineFlags) {
    let flags_start = buffer.len();
    for (flag, name) in [
        (LineFlags::DEAD, b'D'),
        (LineFlags::HYPERLINK, b'H'),
        (LineFlags::START_OUTPUT, b'O'),
        (LineFlags::START_PROMPT, b'P'),
        (LineFlags::WRAPPED, b'W'),
        (LineFlags::EXTENDED, b'X'),
    ] {
        if line_flags.contains(flag) {
            buffer.push(name);
        }
    }
    if buffer.len() == flags_start {
        buffer.push(b'-');
    }
    buffer.push(b' ');
}

/// Prepares capture-wide rendering rules from `cmd_capture_pane_history()` before iterating rows.
/// Joining disables empty-cell padding and space trimming; this setup allocates nothing.
fn capture_string_flags(arguments: &Args, join_lines: bool) -> GridStringFlags {
    let mut flags = GridStringFlags::empty();
    flags.set(GridStringFlags::WITH_SEQUENCES, arguments.flag_count(b'e') != 0);
    flags.set(GridStringFlags::ESCAPE_SEQUENCES, arguments.flag_count(b'C') != 0);
    flags.set(GridStringFlags::EMPTY_CELLS, !join_lines && arguments.flag_count(b'T') == 0);
    flags.set(GridStringFlags::TRIM_SPACES, !join_lines && arguments.flag_count(b'N') == 0);
    flags
}

/// Executes `capture-pane` and `clear-history`, port of `cmd_capture_pane_exec()` in `cmd-capture-pane.c`.
/// For `-t`, clears history/modes (`-H` also hyperlinks) or captures `-R` diagnostics, `-P` pending bytes,
/// or selected history with rendering flags. Stores in `-b` unless `-p` prints to the invoking client;
/// reports capture/buffer/output errors, while a vanished mode screen fails without a diagnostic.
/// # Panics
/// The resolved pane, selected screen/parser and output client must remain registered while used.
/// # Errors
/// Propagates missing alternate/mode screens, buffer refusals or an unavailable client output.
fn cmd_capture_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: clear-history resets modes before mutating their base screen and does not capture output.
    let arguments = command.args();
    let pane_key = ctx
        .target()
        .pane_key()
        .expect("capture target pane key");
    if ptr::eq(command.entry(), &CMD_CLEAR_HISTORY_ENTRY) {
        clear_capture_history(ctx, arguments, pane_key);
        return Ok(QueueFlow::Normal);
    }

    // Step 2: capture diagnostics, pending bytes or history in that precedence before choosing a sink.
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let ui = command_pack.ui();
    let buffer = if arguments.flag_count(b'R') != 0 {
        mux.screens()
            .with_pane(pane_key, |pane| capture_grid_diagnostics(pane.base()))
            .expect("capture pane screens are live")
    } else if arguments.flag_count(b'P') != 0 && arguments.flag_count(b'H') == 0 {
        let owner = mux
            .screens()
            .with_pane(pane_key, |pane| {
                pane.input_parser_owner()
                    .expect("pane parser initialized")
            })
            .expect("capture pane screens are live");
        ui.emulator()
            .with_input_parser(owner, |parser| {
                cmd_capture_pane_pending(parser.pending(), arguments.flag_count(b'C') != 0)
            })
            .expect("capture parser is registered")
    } else {
        // The mode can exit while `-S`/`-E` expand; capture then fails without a message.
        cmd_capture_pane_history(ctx, arguments)?.ok_or_else(|| Error::from(UiError::ModeInactive))?
    };
    // Step 3: transfer ownership to a paste buffer or print, preserving client framing and write order.
    if arguments.flag_count(b'p') == 0 {
        let name = arguments
            .get(b'b')
            .map(AsRef::as_ref);
        if let Err(error) = command_pack
            .server()
            .buffer_use_case()
            .set(buffer, name)
        {
            ctx.report(&error);
            return Err(error);
        }
        return Ok(QueueFlow::Normal);
    }

    print_capture_buffer(ctx, buffer)
}

/// Writes a captured buffer after sink selection, preserving framing and the stdout newline split.
/// The output client must remain registered through both file writes.
fn print_capture_buffer(ctx: &CmdCtx<'_, '_>, mut buffer: Vec<u8>) -> CmdResult {
    let command = ctx.command_borrow();
    let clients = command.clients();
    if buffer.last() == Some(&b'\n') {
        buffer.pop();
    }
    let client = ctx
        .client_key()
        .expect("capture output has a client");
    let (control, can_print) = clients.with_clients(|clients| {
        let client = clients
            .client(client)
            .expect("capture output client is live");
        (
            client
                .flags()
                .contains(ClientFlags::CONTROL),
            client.can_print_file(),
        )
    });
    if control {
        ControlClients::new(
            command
                .server()
                .control(),
        )
        .context(client)
        .write_fmt(|line| line.bytes(&buffer));
    } else {
        if !can_print {
            let error = Error::from(ClientError::ConnectionWriteUnavailable);
            ctx.report(&error);
            return Err(error);
        }
        ClientFiles::new(clients).print_file_bytes(client, FileOutput::Stdout, &buffer);
        ClientFiles::new(clients).print_file_bytes(client, FileOutput::Stdout, b"\n");
    }
    Ok(QueueFlow::Normal)
}

/// Runs the clear-history branch of `cmd_capture_pane_exec()` before requesting window redraw.
/// All modes are reset before history and optional hyperlinks, so no mode screen is retained.
/// # Panics
/// The resolved pane, base screen and owning window must remain registered.
fn clear_capture_history(ctx: &CmdCtx<'_, '_>, arguments: &Args, pane_key: PaneKey) {
    let command = ctx.command_borrow();
    let ui = command.ui();
    crate::server::pane_mode::reset_all(command.server(), pane_key);
    let window = command
        .mux()
        .with_registry_and_screens_mut(|registry, screens| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("capture pane is live");
            let screen = screens
                .get_mut(pane_key)
                .expect("capture pane screens are live")
                .base_mut();
            screen
                .grid_mut()
                .clear_history();
            // All modes are gone, so the selected screen is the pane-owned base screen.
            if arguments.flag_count(b'H') != 0 {
                screen.reset_hyperlinks(Rc::clone(ui.hyperlinks()));
            }
            pane.window_key()
                .expect("capture pane window key")
        });
    ServerActions::new(command.server()).redraw_window(window);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod grid_diagnostics {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;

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
                .mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let screen = screens
                        .get(fixture.pane())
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
        use crate::emulator::grid::GridFlags;
        use crate::emulator::test_support::input::PaneFixture;

        /// Given scrolled rows, when captured with numbers, then history is negative and the grid header keeps its shape.
        #[test]
        fn history_numbers_and_grid_header_preserve_the_screen_shape() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            core.mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    let pane = screens
                        .get_mut(fixture.pane())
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
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    let screen = pane.base();
                    assert_eq!(
                        capture_history_lines(core.command_borrow(), screen, false, 20, 0..=2, &arguments),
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
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    let screen = pane.base();
                    assert_eq!(
                        capture_history_lines(core.command_borrow(), screen, true, 20, 0..=0, &Args::default()),
                        b"main\n"
                    );
                    assert_eq!(
                        capture_history_lines(core.command_borrow(), screen, false, 20, 0..=0, &Args::default()),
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
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    let screen = pane.base();
                    assert_eq!(
                        capture_hyperlinks(screen.grid(), screen, 0, &mut links),
                        b"https://one https://two"
                    );
                    assert_eq!(links.len(), 2, "repeated cells must share a captured link");
                });
        }
    }

    mod mode_screen {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::ui::mode::copy::WINDOW_VIEW_MODE;
        use crate::ui::mode::copy::mode::window_copy_add;

        /// Given view-mode output, when captured, then the backing is read and a removed mode is absent.
        #[test]
        fn captures_the_backing_and_releases_it_before_more_output() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let ui = core.ui_borrow();
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_VIEW_MODE,
                None,
                None,
                None
            ));
            window_copy_add(ui, pane, true, |out| out.bytes(b"first"));
            let mode = ui
                .with_pane_ui(pane, |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();

            // When
            let screen = ui
                .with_pane_ui(pane, |ui| ui.copy_mode_backing(mode))
                .flatten();
            let first = screen.map(|screen| {
                capture_history_lines(core.command_borrow(), &screen, false, 20, 0..=0, &Args::default())
            });
            window_copy_add(ui, pane, true, |out| out.bytes(b"second"));
            let screen = ui
                .with_pane_ui(pane, |ui| ui.copy_mode_backing(mode))
                .flatten();
            let both = screen.map(|screen| {
                capture_history_lines(core.command_borrow(), &screen, false, 20, 0..=1, &Args::default())
            });

            // Then
            assert_eq!(first, Some(b"first\n".to_vec()), "view backing, not the pane's base");
            assert_eq!(both, Some(b"first\nsecond\n".to_vec()), "later output can mutate the backing");
            crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
            let screen = ui
                .with_pane_ui(pane, |ui| ui.copy_mode_backing(mode))
                .flatten();
            assert!(screen.is_none(), "removed mode has no screen");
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

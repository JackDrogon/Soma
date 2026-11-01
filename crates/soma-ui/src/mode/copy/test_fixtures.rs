use soma_config::options::option_def::OptionDef;
use soma_emulator::grid::grid::Grid;
use soma_emulator::input::parser::input_parser::InputOwner;
use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
use soma_emulator::input::parser::pane::input_parse_screen;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_emulator::screen_write::target::WriterTarget;
use soma_kernel::cell::Cell;
use soma_kernel::colour::colour::Colour;
use soma_text::utf8::utf8_char::Utf8Char;

use super::copy_mode_state::CopyModeState;
use crate::test_fixtures::{EmulatorFixture, UiFixture};
use crate::ui_borrow::UiBorrow;

/// A ui fixture with the `extended-keys` default that screen initialization reads, and a copy state whose screen and
/// backing are `width`×`height`.
pub(crate) fn copy_state(width: u32, height: u32) -> (UiFixture, CopyModeState) {
    let fixture = UiFixture::new();
    let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
    let globals = fixture
        .borrow()
        .mux()
        .globals();
    globals
        .global_options()
        .borrow_mut()
        .set_default(definition, None);
    let state = sized_state(fixture.borrow(), width, height);
    (fixture, state)
}

/// A copy state whose screen and backing are `width`×`height`, initialized with `ui`'s screen resources (the root
/// `copy_state` fixture builds its state here too).
pub(crate) fn sized_state(ui: UiBorrow<'_>, width: u32, height: u32) -> CopyModeState {
    let mut state = CopyModeState::default();
    state
        .screen_mut()
        .init(ui.screen_resources(), width, height, 0);
    state
        .backing_mut()
        .init(ui.screen_resources(), width, height, 0);
    state
}

pub(crate) fn install_backing(state: &mut CopyModeState, grid: &Grid) {
    *state
        .backing_mut()
        .grid_mut() = grid.clone();
}

pub(crate) fn backed_state(grid: &Grid) -> (UiFixture, CopyModeState) {
    let (fixture, mut state) = copy_state(grid.width(), grid.height());
    install_backing(&mut state, grid);
    (fixture, state)
}

/// Scroll actual blank rows into history instead of fabricating history counters.
pub(crate) fn history_grid(width: u32, height: u32, history: u32) -> Grid {
    let fixture = EmulatorFixture::new();
    let mut screen = Screen::default();
    screen.init(fixture.screen_resources(), width, height, history + 1);
    fixture.with_writer(|input| {
        let mut writer = ScreenWriter::start(input, &mut screen);
        writer.cursor_move(Some(0), Some(height - 1), false);
        for _ in 0..history {
            writer.linefeed(false, Colour::Default);
        }
        writer.finish();
    });
    screen
        .grid()
        .clone()
}

/// Present history as ordinary rows while drawing a snapshot, then restore its original partition.
/// Cells still pass through the production writer, including wide-character padding and storage rules.
fn draw_grid(grid: &mut Grid, draw: impl FnOnce(&mut ScreenWriter<'_>)) {
    let fixture = EmulatorFixture::new();
    let (height, history) = (grid.height(), grid.history_size());
    let mut screen = Screen::default();
    screen.init(fixture.screen_resources(), grid.width(), height + history, 0);
    *screen.grid_mut() = grid.clone();
    screen
        .grid_mut()
        .set_height(height + history);
    screen
        .grid_mut()
        .set_history_size(0);
    fixture.with_writer(|input| {
        let mut writer = ScreenWriter::start(input, &mut screen);
        draw(&mut writer);
        writer.finish();
    });
    *grid = screen
        .grid()
        .clone();
    grid.set_height(height);
    grid.set_history_size(history);
}

pub(crate) fn write_grid_cell(grid: &mut Grid, column: u32, row: u32, cell: &Cell) {
    draw_grid(grid, |writer| {
        writer.cursor_move(Some(column), Some(row), false);
        writer.write_cell(cell);
    });
}

pub(crate) fn write_grid_text(grid: &mut Grid, row: u32, bytes: &[u8]) {
    draw_grid(grid, |writer| {
        writer.cursor_move(Some(0), Some(row), false);
        for &byte in bytes {
            writer.put_char(&Cell::default(), byte);
        }
    });
}

pub(crate) fn write_screen_cell(ui: UiBorrow<'_>, screen: &mut Screen, column: u32, row: u32, cell: &Cell) {
    ui.with_writer(|input| {
        let mut writer = ScreenWriter::start(input, screen);
        writer.cursor_move(Some(column), Some(row), false);
        writer.write_cell(cell);
        writer.finish();
    });
}

pub(crate) fn write_screen_text(ui: UiBorrow<'_>, screen: &mut Screen, row: u32, bytes: &[u8]) {
    ui.with_writer(|input| {
        let mut writer = ScreenWriter::start(input, screen);
        writer.cursor_move(Some(0), Some(row), false);
        for &byte in bytes {
            writer.put_char(&Cell::default(), byte);
        }
        writer.finish();
    });
}

pub(crate) fn scroll_screen(ui: UiBorrow<'_>, screen: &mut Screen) {
    let last_row = screen
        .grid()
        .height()
        - 1;
    ui.with_writer(|input| {
        let mut writer = ScreenWriter::start(input, screen);
        writer.cursor_move(Some(0), Some(last_row), false);
        writer.linefeed(false, Colour::Default);
        writer.finish();
    });
}

/// Terminal input can set tab stops and build real tab/padding cells without raw grid mutation.
pub(crate) fn parsed_grid(width: u32, height: u32, bytes: &[u8]) -> Grid {
    let fixture = EmulatorFixture::new();
    let mut screen = Screen::default();
    screen.init(fixture.screen_resources(), width, height, 0);
    let parser = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
    fixture
        .emulator()
        .with_input_parser(parser.owner(), |state| {
            fixture.with_paneless_input(|input| {
                input_parse_screen(input, state, &mut screen, None, WriterTarget::Detached, bytes);
            });
        })
        .unwrap();
    fixture.with_paneless_input(|input| parser.release(input));
    screen
        .grid()
        .clone()
}

/// A grid of byte cells, including bytes that are not valid UTF-8.
pub(crate) fn text_grid(width: u32, bytes: &[u8]) -> Grid {
    let rows = bytes.len() as u32 / width;
    let (fixture, mut state) = copy_state(width, rows);
    fixture
        .borrow()
        .with_writer(|input| {
            let mut writer = ScreenWriter::start(input, state.screen_mut());
            for (index, &byte) in bytes
                .iter()
                .enumerate()
            {
                writer.cursor_move(Some(index as u32 % width), Some(index as u32 / width), false);
                writer.write_cell(&Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                });
            }
            writer.finish();
        });
    state
        .screen()
        .grid()
        .clone()
}

use crate::app::server::tests::message::MessageLog;
use crate::config::options::OptionDef;
use crate::terminal::grid::{Cell, CellFlags, GRID_DEFAULT_CELL};
use crate::terminal::screen::Screen;

use super::ScreenWriter;

/// Exclusive use of the process-wide message log needed by screen tests.
pub(crate) struct ScreenOptions {
    _log: MessageLog,
}

impl ScreenOptions {
    pub(crate) fn install() -> Self {
        let log = MessageLog::new(1000);
        let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        let global_options = log
            .core()
            .global_options();
        global_options
            .borrow_mut()
            .set_default(log.core(), definition);
        Self {
            _log: log,
        }
    }

    pub(crate) fn core(&self) -> &crate::app::core::CoreState {
        self._log
            .core()
    }
}

pub(crate) fn default_cell() -> &'static Cell {
    &GRID_DEFAULT_CELL
}

/// Runs one write against a fresh screen and returns its cells.
pub(crate) fn render(sx: u32, sy: u32, write: impl FnOnce(&mut ScreenWriter<'_>)) -> Vec<Vec<Cell>> {
    let _options = ScreenOptions::install();
    let mut screen = Screen::default();
    screen.init(_options.core(), sx, sy, 0);
    let mut writer = ScreenWriter::start(_options.core(), &mut screen);
    write(&mut writer);
    writer.finish();
    drop(writer);
    let rows = (0..sy)
        .map(|y| {
            (0..sx)
                .map(|x| {
                    screen
                        .grid()
                        .view_cell(x, y)
                })
                .collect()
        })
        .collect();
    screen.free();
    rows
}

/// Reads a row without wide-character padding or trailing blanks.
pub(crate) fn row_bytes(row: &[Cell]) -> Vec<u8> {
    let mut text: Vec<u8> = row
        .iter()
        .filter(|cell| {
            !cell
                .flags
                .contains(CellFlags::PADDING)
        })
        .flat_map(|cell| {
            cell.character
                .as_bytes()
                .iter()
                .copied()
        })
        .collect();
    while text.last() == Some(&b' ') {
        text.pop();
    }
    text
}

pub(crate) fn occupied(row: &[Cell]) -> Vec<&Cell> {
    row.iter()
        .filter(|cell| {
            !cell
                .flags
                .contains(CellFlags::PADDING)
                && cell
                    .character
                    .as_bytes()
                    != b" "
        })
        .collect()
}

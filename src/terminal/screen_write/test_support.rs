#![allow(unsafe_code)]

use crate::app::server::tests::message::MessageLog;
use crate::config::options::OptionDef;
use crate::platform::libc_bindings::{LC_CTYPE, setlocale};
use crate::terminal::grid::{Cell, CellFlags, grid_default_cell};
use crate::terminal::screen::Screen;

use super::ScreenWriter;

/// Exclusive use of the process-wide options and locale needed by screen tests.
pub(crate) struct ScreenOptions {
    _log: MessageLog,
}

impl ScreenOptions {
    /// Picks the same UTF-8 `LC_CTYPE` the real entry point does.
    fn select_utf8_ctype() {
        // SAFETY: the message-log guard serializes tests that change the process locale.
        let chosen = unsafe {
            let preferred = setlocale(LC_CTYPE, c"en_US.UTF-8".as_ptr());
            if preferred.is_null() {
                setlocale(LC_CTYPE, c"C.UTF-8".as_ptr())
            } else {
                preferred
            }
        };
        assert!(!chosen.is_null(), "no UTF-8 LC_CTYPE is available, so character width cannot be observed",);
    }

    pub(crate) fn install() -> Self {
        let log = MessageLog::new(1000, 0);
        Self::select_utf8_ctype();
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
    &grid_default_cell
}

/// Runs one write against a fresh screen and returns its cells.
pub(crate) fn render(sx: u32, sy: u32, write: impl FnOnce(&mut ScreenWriter<'_>)) -> Vec<Vec<Cell>> {
    let _options = ScreenOptions::install();
    let mut screen = Screen::default();
    screen.init(_options.core(), sx, sy, 0);
    let mut writer = ScreenWriter::start(_options.core(), &mut screen);
    write(&mut writer);
    writer.finish();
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

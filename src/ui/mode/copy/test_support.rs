use super::copy_mode_state::CopyModeState;
use crate::config::options::OptionDef;
use crate::emulator::grid::Grid;
use crate::emulator::screen::Screen;
use crate::emulator::test_support::grid::standalone_grid;
use crate::kernel::cell::Cell;
use crate::text::utf8::Utf8Char;

pub(crate) fn copy_state(width: u32, height: u32) -> (crate::app::CoreOwner, CopyModeState) {
    let core = crate::app::core::test_support::test_core();
    let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
    let globals = core
        .mux_borrow()
        .globals();
    globals
        .global_options()
        .borrow_mut()
        .set_default(definition, None);
    let mut state = CopyModeState::default();
    state
        .screen_mut()
        .init(
            core.ui_borrow()
                .screen_resources(),
            width,
            height,
            0,
        );
    state
        .backing_mut()
        .init(
            core.ui_borrow()
                .screen_resources(),
            width,
            height,
            0,
        );
    (core, state)
}

/// Copies an existing algorithm fixture into the mode-owned backing, preserving all grid metadata.
pub(crate) fn install_backing(state: &mut CopyModeState, source: &Grid) {
    *state
        .backing_mut()
        .grid_mut() = source.clone();
}

/// An otherwise empty algorithm state with an owned copy of a grid fixture.
pub(crate) fn backed_state(source: &Grid) -> (crate::app::CoreOwner, CopyModeState) {
    let (core, mut state) = copy_state(source.width(), source.height());
    *state.screen_mut() = Screen::default();
    install_backing(&mut state, source);
    (core, state)
}

/// A grid of byte cells, including bytes that are not valid UTF-8.
pub(crate) fn text_grid(width: u32, bytes: &[u8]) -> Grid {
    let rows = bytes.len() as u32 / width;
    let mut grid = standalone_grid(width, rows, 0);
    for (index, &byte) in bytes
        .iter()
        .enumerate()
    {
        grid.set_cell(
            index as u32 % width,
            index as u32 / width,
            &Cell {
                character: Utf8Char::from_byte(byte),
                ..Cell::default()
            },
        );
    }
    grid
}

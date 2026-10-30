use super::copy_mode_state::CopyModeState;
use crate::config::options::OptionDef;
use crate::emulator::grid::Grid;
use crate::emulator::screen::Screen;
use crate::emulator::test_support::grid::{set_cell, standalone_grid};
use crate::kernel::cell::Cell;
use crate::text::utf8::Utf8Char;
use crate::ui::UiBorrow;
use crate::ui::test_support::UiFixture;

/// A ui fixture with the `extended-keys` default that screen initialization reads, and a copy state whose screen and
/// backing are `width`×`height`.
pub fn copy_state(width: u32, height: u32) -> (UiFixture, CopyModeState) {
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
pub fn sized_state(ui: UiBorrow<'_>, width: u32, height: u32) -> CopyModeState {
    let mut state = CopyModeState::default();
    state
        .screen_mut()
        .init(ui.screen_resources(), width, height, 0);
    state
        .backing_mut()
        .init(ui.screen_resources(), width, height, 0);
    state
}

/// Copies an existing algorithm fixture into the mode-owned backing, preserving all grid metadata.
pub fn install_backing(state: &mut CopyModeState, source: &Grid) {
    *state
        .backing_mut()
        .grid_mut() = source.clone();
}

/// An otherwise empty algorithm state with an owned copy of a grid fixture.
pub fn backed_state(source: &Grid) -> (UiFixture, CopyModeState) {
    let (fixture, mut state) = copy_state(source.width(), source.height());
    *state.screen_mut() = Screen::default();
    install_backing(&mut state, source);
    (fixture, state)
}

/// A grid of byte cells, including bytes that are not valid UTF-8.
pub fn text_grid(width: u32, bytes: &[u8]) -> Grid {
    let rows = bytes.len() as u32 / width;
    let mut grid = standalone_grid(width, rows, 0);
    for (index, &byte) in bytes
        .iter()
        .enumerate()
    {
        set_cell(
            &mut grid,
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

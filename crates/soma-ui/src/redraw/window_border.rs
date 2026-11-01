use std::mem;

use bstr::BString;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen::screen::{Screen, ScreenMode};
use soma_emulator::screen_write::border::BorderCellType;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_format::draw::drawing::{FormatDrawInputs, format_draw};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::attributes::CellAttributes;
use soma_kernel::border::PaneBorderLines;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::pane_id::PaneId;
use soma_kernel::style::StyleRange;
use soma_kernel::style_line::{StyleLine, StyleRanges};
use soma_mux::window::appearance::PaneStatus;
use soma_mux::window::panes::Panes;

use crate::redraw::scene::RedrawSpan;
use crate::redraw::screen_redraw::redraw_get_status_border_cell_type;
use crate::ui_borrow::UiBorrow;

/// Copies the matching border range so a later redraw cannot invalidate it.
/// Port of `window_pane_status_get_range()`; returns `None` for no pane, no status row,
/// a different row or an unmatched text range. Option lookup must run outside registry borrows.
pub fn window_pane_status_get_range(
    ui: UiBorrow<'_>,
    key: Option<PaneKey>,
    column: u32,
    row: u32,
) -> Option<StyleRange> {
    let key = key?;
    // Step 1: sample mode facts and resolve mux status and text geometry without retaining model storage.
    let mode = ui
        .formats()
        .pane_mode_facts(key)
        .expect("pane disappeared");
    let status = PaneStatus::for_pane(
        ui.mux()
            .mux(),
        ui.clients()
            .options(),
        key,
        mode,
    );
    let text_column = ui
        .mux()
        .with_registry(|registry| {
            registry
                .pane(key)?
                .status_text_column(column, row, status)
        })?;
    // Step 2: copy the UI-owned range only after geometry admits this status text column.
    ui.with_pane_ui(key, |ui| ui.border_range(text_column))
        .flatten()
}

/// Border styles, fill cells and pane status drawing over live presentation inputs.
/// Uses registry identities across format expansion; UI records own window fill cells and pane border caches.
#[derive(Clone, Copy)]
pub struct WindowBorder<'a> {
    ui: UiBorrow<'a>,
}

impl<'a> WindowBorder<'a> {
    /// Borrows presentation inputs for one border rendering call chain.
    pub fn new(ui: UiBorrow<'a>) -> Self {
        Self {
            ui,
        }
    }

    /// Expands one side's `fill-character` without jobs and draws it into a single-cell temporary screen.
    /// Port of `window_set_fill_cell()`; requires a registered window and publishes the default fill before
    /// format callbacks run. Returns the drawn cell only when it has width one, otherwise the default marker.
    fn window_fill_cell(&self, key: WindowKey, inside: bool) -> Cell {
        let ui = self.ui;
        let mut cell = GRID_DEFAULT_CELL;
        cell.attributes
            .insert(CellAttributes::CHARSET);
        cell.character = BorderCellType::None.single();
        let (id, pane) = ui
            .mux()
            .with_registry(|registry| {
                let window = registry
                    .window(key)
                    .expect("fill window disappeared");
                (window.id(), window.active_key())
            });
        // Preserve the default fill visible to format callbacks before replacing it with the drawn cell.
        ui.with_window_ui_mut(key, |ui| {
            let (mut inside_cell, mut outside_cell) = ui.border_cells();
            if inside {
                inside_cell = cell;
            } else {
                outside_cell = cell;
            }
            ui.set_border_cells(inside_cell, outside_cell);
        })
        .expect("fill window ui disappeared");
        let mut formats = FormatTree::new_for_keys(
            ui.formats(),
            FormatContext::NoJobs,
            None,
            None,
            FormatTag::Window(id),
            FormatFlags::NO_JOBS,
        );
        formats.defaults_by_key(None, None, None, pane);
        formats.add(b"is_inside", |message| write!(message, "{}", i32::from(inside)));
        formats.add(b"is_outside", |message| write!(message, "{}", i32::from(!inside)));
        let fill = ui
            .formats()
            .options(OptionOwner::Window(key))
            .string(b"fill-character");
        let expanded = formats.expand(&fill);
        let mut screen = Screen::default();
        let resources = ui.screen_resources();
        screen.init(resources, 1, 1, 0);
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, &mut screen);
            format_draw(
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                &mut writer,
                &GRID_DEFAULT_CELL,
                1,
                &expanded,
                None,
                false,
            );
            writer.finish();
        });
        let drawn = screen
            .grid()
            .view_cell(0, 0);
        if drawn
            .character
            .width()
            == 1
        {
            cell = drawn;
        }
        screen.free();
        cell
    }

    /// Updates both fill cells in order, exposing the same intermediate values to format callbacks.
    /// Port of `window_set_fill_cells()`; commits the inside cell before computing and committing the outside cell.
    pub fn set_fill_cells(&self, key: WindowKey) {
        let inside = self.window_fill_cell(key, true);
        self.ui
            .with_window_ui_mut(key, |ui| {
                let (_, outside) = ui.border_cells();
                ui.set_border_cells(inside, outside);
            })
            .expect("fill window ui disappeared");
        let outside = self.window_fill_cell(key, false);
        self.ui
            .with_window_ui_mut(key, |ui| {
                let (inside, _) = ui.border_cells();
                ui.set_border_cells(inside, outside);
            })
            .expect("fill window ui disappeared");
    }
    /// Resolves and caches the active or inactive pane border style outside format callbacks.
    /// Port of `window_pane_get_border_style()`; a cache hit returns immediately without needing a client session.
    /// A miss requires registered pane/client/session identities and commits the resolved cell after expansion.
    pub(crate) fn pane_border_style(&self, pane_key: PaneKey, client_key: ClientKey) -> Cell {
        let active = self
            .ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let active = clients
                    .client_current_window(models, client_key)
                    .is_some_and(|window| window.active_key() == Some(pane_key));
                models
                    .pane(pane_key)
                    .expect("border pane disappeared");
                active
            });
        let cached = self
            .ui
            .with_pane_ui(pane_key, |ui| ui.cached_border_cell(active))
            .flatten();
        if let Some(cell) = cached {
            return cell;
        }
        let (session, current) = self
            .ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(client_key)
                    .expect("border client disappeared");
                let session_key = client
                    .session_key()
                    .expect("border client missing session");
                let session = models
                    .session(session_key)
                    .expect("border session disappeared");
                (session_key, session.current_key())
            });
        // Default-only trees do not pin the target client as a job owner.
        let mut formats = FormatTree::new_for_keys(
            self.ui
                .formats(),
            FormatContext::Jobs,
            None,
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        formats.defaults_by_key(Some(client_key), Some(session), current, Some(pane_key));
        let option = if active {
            b"pane-active-border-style".as_slice()
        } else {
            b"pane-border-style".as_slice()
        };
        let links = formats.style_links();
        let style = self
            .ui
            .formats()
            .options(OptionOwner::Pane(pane_key))
            .style(option, links, |text| formats.expand(&text));
        let cell = style
            .unwrap_or_default()
            .cell;
        self.ui
            .with_pane_ui_mut(pane_key, |ui| ui.cache_border_cell(active, cell));
        cell
    }
    /// Rebuilds a pane status screen and reports whether its visible cells changed.
    /// Port of `window_make_pane_status()`; requires registered pane/client/session owners.
    /// Disabled status or zero width returns `false`; otherwise expands formats before detaching storage,
    /// draws border junctions then text, commits screen/ranges, and releases the old screen last.
    /// Status spans must belong to this pane and be ordered by status offset for left-to-right traversal.
    pub(crate) fn make_pane_status(
        &self,
        pane_key: PaneKey,
        client_key: ClientKey,
        width: u32,
        mut spans: &[RedrawSpan],
    ) -> bool {
        // Step 1: resolve live target identities and reject disabled/empty status before expanding formats.
        let ui = self.ui;
        let (session, current, pane_id, window_key) = self.pane_status_target(pane_key, client_key);
        let mode = ui
            .formats()
            .pane_mode_facts(pane_key)
            .expect("status pane disappeared");
        let status = Panes::new(ui.mux()).pane_status(pane_key, mode);
        // A zero-width status line has no cells, just as in the C loop.
        if status == PaneStatus::Off || width == 0 {
            return false;
        }
        let mut formats = FormatTree::new_for_keys(
            ui.formats(),
            FormatContext::Jobs,
            Some(client_key),
            None,
            FormatTag::Pane(pane_id),
            FormatFlags::STATUS,
        );
        formats.defaults_by_key(Some(client_key), Some(session), current, Some(pane_key));
        let border_format = ui
            .formats()
            .options(OptionOwner::Pane(pane_key))
            .string(b"pane-border-format");
        let expanded = formats.expand_time(&border_format);
        let (mut cell, lines, pane_index) = self.pane_status_border(pane_key, client_key, window_key);

        // Step 2: draw into detached screen/ranges so no registry borrow crosses writer effects.
        let (mut old, mut ranges) = self.take_pane_status_storage(pane_key);
        let mut screen = Screen::default();
        let resources = ui.screen_resources();
        screen.init(resources, width, 1, 0);
        screen.set_mode(ScreenMode::empty());
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, &mut screen);
            for column in 0..width {
                let kind = redraw_get_status_border_cell_type(&mut spans, column);
                kind.set_pane_cell(lines, pane_index, &mut cell);
                writer.write_cell(&cell);
            }
            cell.attributes
                .remove(CellAttributes::CHARSET);
            writer.cursor_move(Some(0), Some(0), false);
            ranges.clear();
            format_draw(
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                &mut writer,
                &cell,
                width,
                &expanded,
                Some(&mut ranges),
                false,
            );
            writer.finish();
        });
        drop(formats);
        // Step 3: compare before committing both caches, and release the old screen only afterward.
        let changed = !screen
            .grid()
            .has_same_cells(old.grid());
        self.commit_pane_status(pane_key, screen, expanded, ranges);
        old.free();
        changed
    }

    /// Detaches the old screen before its mouse ranges at the drawing boundary of `window_make_pane_status()`.
    /// Returns owned storage so the writer can run without holding either registry borrow.
    ///
    /// # Panics
    /// Requires a registered pane; an absent UI record keeps the existing empty-range fallback.
    fn take_pane_status_storage(&self, pane_key: PaneKey) -> (Screen, StyleRanges) {
        let screens = self
            .ui
            .mux()
            .screens();
        let old = screens
            .with_pane_mut(pane_key, |pane| mem::take(pane.status_screen_mut()))
            .expect("status pane screens disappeared");
        let ranges = self
            .ui
            .with_pane_ui_mut(pane_key, |ui| {
                mem::take(
                    ui.border_status_line_mut()
                        .ranges_mut(),
                )
            })
            .unwrap_or_default();
        (old, ranges)
    }

    /// Target-capture phase of `window_make_pane_status()` at the original joint-borrow point.
    /// No borrowed model/client objects escape into format expansion.
    ///
    /// # Panics
    /// Requires registered pane/client/session owners and a linked pane window.
    fn pane_status_target(
        &self,
        pane_key: PaneKey,
        client_key: ClientKey,
    ) -> (SessionKey, Option<WinLinkKey>, PaneId, WindowKey) {
        let (session, current, pane_id, window_key) = self
            .ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(client_key)
                    .expect("status client disappeared");
                let session_key = client
                    .session_key()
                    .expect("status client missing session");
                let session = models
                    .session(session_key)
                    .expect("status session disappeared");
                let pane = models
                    .pane(pane_key)
                    .expect("status pane disappeared");
                (
                    session_key,
                    session.current_key(),
                    pane.id(),
                    pane.window_key()
                        .expect("status pane missing window"),
                )
            });
        (session, current, pane_id, window_key)
    }

    /// Border-preparation phase of `window_make_pane_status()`, after text expansion and before detachment.
    /// Only numbered borders read pane-base-index; other line styles have no pane number.
    ///
    /// # Panics
    /// Requires the pane and its window to remain registered across style expansion.
    fn pane_status_border(
        &self,
        pane_key: PaneKey,
        client_key: ClientKey,
        window_key: WindowKey,
    ) -> (Cell, PaneBorderLines, Option<u32>) {
        let cell = self.pane_border_style(pane_key, client_key);
        let lines = Panes::new(
            self.ui
                .mux(),
        )
        .pane_border_lines(pane_key);
        let pane_index = if lines == PaneBorderLines::PANE_LINES_NUMBER {
            let base = self
                .ui
                .formats()
                .options(OptionOwner::Window(window_key))
                .number(b"pane-base-index") as u32;
            self.ui
                .mux()
                .with_registry(|registry| {
                    let window = registry
                        .window_storage(window_key)
                        .expect("status window disappeared");
                    window.pane_index(pane_key, base)
                })
        } else {
            None
        };
        (cell, lines, pane_index)
    }

    /// Commit phase of `window_make_pane_status()`, publishing screen before expanded text/mouse ranges.
    /// Takes ownership only after drawing and format-tree teardown; the caller frees the old screen last.
    ///
    /// # Panics
    /// Requires the pane model to remain registered until the screen is installed.
    fn commit_pane_status(&self, pane_key: PaneKey, screen: Screen, expanded: BString, ranges: StyleRanges) {
        let screens = self
            .ui
            .mux()
            .screens();
        screens
            .with_pane_mut(pane_key, |pane| {
                *pane.status_screen_mut() = screen;
            })
            .expect("status pane screens disappeared");
        self.ui
            .with_pane_ui_mut(pane_key, |ui| {
                *ui.border_status_line_mut() = StyleLine::new(expanded, ranges);
            });
    }
}

/// Test access to pane border-status rebuilding without exposing the internal drawing step.
#[cfg(test)]
pub mod test_hooks {
    use super::{ClientKey, PaneKey, RedrawSpan, WindowBorder};

    /// Rebuilds a pane's border status and reports visible cell changes.
    pub fn make_pane_status(
        border: &WindowBorder<'_>,
        pane_key: PaneKey,
        client_key: ClientKey,
        width: u32,
        spans: &[RedrawSpan],
    ) -> bool {
        border.make_pane_status(pane_key, client_key, width, spans)
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::colour::colour::Colour;
    use soma_text::utf8::utf8_char::Utf8Char;

    use super::*;
    use crate::test_fixtures::{PaneFixture, UiFixture};

    mod cached_styles {
        use super::*;

        /// Given a cached inactive border, when drawn without a session, then the cache bypasses format expansion.
        #[test]
        fn an_inactive_cache_hit_keeps_the_complete_cell() {
            use crate::test_fixtures;
            // Given
            let fixture = UiFixture::new();
            let client = fixture.client(b"border-cache");
            let cell = Cell {
                foreground: Colour::Palette(3),
                background: Colour::Palette(4),
                attributes: CellAttributes::BRIGHT,
                character: Utf8Char::from_byte(b'!'),
                ..GRID_DEFAULT_CELL
            };
            let pane = test_fixtures::pane(fixture.borrow(), Default::default());
            fixture
                .borrow()
                .with_pane_ui_mut(pane, |ui| ui.cache_border_cell(false, cell));

            // When
            let drawn = WindowBorder::new(fixture.borrow()).pane_border_style(pane, client);

            // Then
            assert_eq!(drawn, cell, "a cached cell must not be recomputed or partially copied");
        }
    }

    mod border_characters {
        use super::*;

        /// Given a numbered border, when a pane is present or absent, then digits wrap and fill stays ACS.
        #[test]
        fn numbered_borders_keep_digits_and_the_no_pane_marker() {
            for (kind, pane, bytes, charset) in [
                (BorderCellType::Vertical, Some(0), b"0".as_slice(), false),
                (BorderCellType::Cross, Some(17), b"7".as_slice(), false),
                (BorderCellType::DownRight, None, b"*".as_slice(), false),
                (BorderCellType::None, Some(17), b"~".as_slice(), true),
            ] {
                let mut cell = GRID_DEFAULT_CELL;
                kind.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, pane, &mut cell);
                assert_eq!(
                    cell.character
                        .as_bytes(),
                    bytes
                );
                assert_eq!(
                    cell.attributes
                        .contains(CellAttributes::CHARSET),
                    charset
                );
            }
        }

        /// Given each junction and border style, when selected, then its bytes and charset stay fixed.
        #[test]
        fn every_style_preserves_each_junction() {
            // Given
            let kinds = [
                BorderCellType::Vertical,
                BorderCellType::Horizontal,
                BorderCellType::DownRight,
                BorderCellType::DownLeft,
                BorderCellType::UpRight,
                BorderCellType::UpLeft,
                BorderCellType::DownTee,
                BorderCellType::UpTee,
                BorderCellType::RightTee,
                BorderCellType::LeftTee,
                BorderCellType::Cross,
                BorderCellType::None,
            ];
            let styles = [
                (PaneBorderLines::PANE_LINES_SINGLE, "xqlkmjwvtun~", true),
                (PaneBorderLines::PANE_LINES_SIMPLE, "|-+++++++++.", false),
                (PaneBorderLines::PANE_LINES_DOUBLE, "║═╔╗╚╝╦╩╠╣╬·", false),
                (PaneBorderLines::PANE_LINES_HEAVY, "┃━┏┓┗┛┳┻┣┫╋·", false),
                (PaneBorderLines::PANE_LINES_ROUNDED, "│─╭╮╰╯┳┻├┤╋·", false),
                (PaneBorderLines::PANE_LINES_NONE, "            ", false),
                (PaneBorderLines::PANE_LINES_SPACES, "            ", false),
            ];
            for (style, expected, charset) in styles {
                for (kind, character) in kinds
                    .into_iter()
                    .zip(expected.chars())
                {
                    let mut cell = GRID_DEFAULT_CELL;
                    // When
                    kind.set_pane_cell(style, None, &mut cell);
                    // Then
                    let mut bytes = [0; 4];
                    assert_eq!(
                        cell.character
                            .as_bytes(),
                        character
                            .encode_utf8(&mut bytes)
                            .as_bytes(),
                        "style {style:?}, junction {kind:?}"
                    );
                    assert_eq!(
                        cell.attributes
                            .contains(CellAttributes::CHARSET),
                        charset,
                        "style {style:?}, junction {kind:?}"
                    );
                }
            }
        }
    }

    mod fill_cells {
        use super::*;

        /// Given a double-width fill character, when drawn into one cell, then both sides contain its clipped space.
        #[test]
        fn wide_fill_characters_leave_a_clipped_space() {
            // Given
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let window = ui
                .mux()
                .with_registry(|registry| {
                    registry
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            let globals = ui
                .mux()
                .globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"fill-character", "界".as_bytes(), false);
            // When
            WindowBorder::new(ui).set_fill_cells(window);
            // Then
            let (inside, outside) = ui
                .with_window_ui(window, |ui| ui.border_cells())
                .unwrap();
            for cell in [inside, outside] {
                assert_eq!(
                    cell.character
                        .as_bytes(),
                    b" "
                );
                assert!(
                    !cell
                        .attributes
                        .contains(CellAttributes::CHARSET)
                );
            }
        }
    }

    mod border_status {
        use soma_kernel::geometry::Point;
        use soma_mux::window::appearance::PaneStatus;
        use soma_mux::window::flags::PaneFlags;

        use super::*;
        use crate::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;
        use crate::mode::window_mode_entry::WindowModeEntry;

        #[test]
        fn no_pane_does_not_query_options_models_or_presentation() {
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui
                .mux()
                .mux();
            let _registry = mux
                .registry()
                .borrow_mut();
            ui.with_pane_ui_mut(fixture.pane(), |_| {
                assert_eq!(window_pane_status_get_range(ui, None, 0, 0), None);
            })
            .unwrap();
        }

        #[test]
        fn hidden_status_skips_options_and_returns_no_range() {
            // The pane-number overlay is a real mode that hides pane status.
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let key = fixture.pane();
            let entry = mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.insert_flags(PaneFlags::ZOOMED);
                pane.set_position(Point {
                    x: 4,
                    y: 5,
                });
                WindowModeEntry::new(pane, None, &WINDOW_PANES_MODE, ui.new_mode_instance())
            });
            ui.with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap();
            let no_options = UiFixture::new();
            let no_option_mux = no_options
                .borrow()
                .mux();
            let _models = no_option_mux
                .mux()
                .registry()
                .borrow_mut();
            let _globals = no_option_mux
                .globals()
                .global_window_options()
                .borrow_mut();
            assert_eq!(
                PaneStatus::for_pane(
                    mux.mux(),
                    no_options.option_views(),
                    key,
                    ui.formats()
                        .pane_mode_facts(key)
                        .unwrap(),
                ),
                PaneStatus::Off
            );
            let _globals = mux
                .globals()
                .global_window_options()
                .borrow_mut();
            assert_eq!(window_pane_status_get_range(ui, Some(key), 6, 4), None);
        }

        #[test]
        fn a_different_row_returns_no_cached_range() {
            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let key = fixture.pane();
            ui.mux()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .set_position(Point {
                            x: 4,
                            y: 5,
                        });
                });
            let globals = ui
                .mux()
                .globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"pane-border-status", 1);
            assert_eq!(window_pane_status_get_range(ui, Some(key), 6, 5), None);
        }
    }

    #[test]
    fn numbered_borders_preserve_last_digit_and_missing_pane_marker() {
        let mut cell = GRID_DEFAULT_CELL;
        BorderCellType::Horizontal.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, Some(27), &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"7"
        );
        assert!(
            !cell
                .attributes
                .contains(CellAttributes::CHARSET)
        );
        BorderCellType::Horizontal.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"*"
        );
        BorderCellType::None.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, Some(27), &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"~"
        );
        assert!(
            cell.attributes
                .contains(CellAttributes::CHARSET)
        );
    }

    #[test]
    fn simple_and_single_borders_keep_charset_and_cell_bytes() {
        let mut cell = GRID_DEFAULT_CELL;
        BorderCellType::Cross.set_pane_cell(PaneBorderLines::PANE_LINES_SINGLE, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"n"
        );
        assert!(
            cell.attributes
                .contains(CellAttributes::CHARSET)
        );
        BorderCellType::Cross.set_pane_cell(PaneBorderLines::PANE_LINES_SIMPLE, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"+"
        );
        assert!(
            !cell
                .attributes
                .contains(CellAttributes::CHARSET)
        );
        BorderCellType::Cross.set_pane_cell(PaneBorderLines::PANE_LINES_NONE, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b" "
        );
    }
}

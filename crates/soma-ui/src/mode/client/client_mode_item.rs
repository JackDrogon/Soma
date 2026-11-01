use bstr::BStr;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_format::draw::drawing::{FormatDrawInputs, format_draw};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::style_options::apply_style;
use soma_kernel::border::BoxLines;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::geometry::{Rect, Size};
use soma_kernel::key::key::Key;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_text::c_string;
use soma_tty::term::TermFlags;

use crate::mode::list::tree_draw::TreeDraw;
use crate::mode::mode_ctx::ModeCtx;
use crate::ui_borrow::UiBorrow;

/// Non-owning client identity; the mode state retains its storage through each live tree build.
/// Snapshots do not retain clients or the root and are only read during synchronous mode callbacks.
pub struct ClientModeItem {
    key: ClientKey,
}

const WINDOW_CLIENT_INFO_LINES: [&[u8]; 23] = [
    b"#[fg=themelightgrey]Client Name   #[#{E:tree-mode-border-style},acs]x#[default] #{client_name} #[fg=themelightgrey]#[fg=themelightgrey](PID #{client_pid})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Session       #[#{E:tree-mode-border-style},acs]x#[default] #{session_name}\0"
        .as_slice(),
    b"#[fg=themelightgrey]Attach Time   #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_created} #[fg=themelightgrey](#{t/r:client_created})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_activity} #[fg=themelightgrey](#{t/r:client_activity})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Terminal Type #[#{E:tree-mode-border-style},acs]x#[default] #{?client_termtype,#{client_termtype},Unknown}\0"
        .as_slice(),
    b"#[fg=themelightgrey]TERM          #[#{E:tree-mode-border-style},acs]x#[default] #{client_termname}\0"
        .as_slice(),
    b"#[fg=themelightgrey]Size          #[#{E:tree-mode-border-style},acs]x#[default] #{client_width}x#{client_height} #[fg=themelightgrey](cell #{client_cell_width}x#{client_cell_height})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Bytes Written #[#{E:tree-mode-border-style},acs]x#[default] #{client_written} #[fg=themelightgrey](#{client_discarded} discarded)#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Features      #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:256},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:256}}#[default] #{?#{I/f:RGB},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:RGB}}#[default] #{?#{I/f:bpaste},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:bpaste}}#[default] #{?#{I/f:ccolour},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ccolour}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:clipboard},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:clipboard}}#[default] #{?#{I/f:cstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:cstyle}}#[default] #{?#{I/f:extkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:extkeys}}#[default] #{?#{I/f:focus},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:focus}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:hyperlinks},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:hyperlinks}}#[default] #{?#{I/f:ignorefkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ignorefkeys}}#[default] #{?#{I/f:margins},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:margins}}#[default] #{?#{I/f:mouse},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:mouse}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:osc7},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:osc7}}#[default] #{?#{I/f:overline},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:overline}}#[default] #{?#{I/f:progressbar},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:progressbar}}#[default] #{?#{I/f:rectfill},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:rectfill}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:sixel},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sixel}}#[default] #{?#{I/f:strikethrough},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:strikethrough}}#[default] #{?#{I/f:sync},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sync}}#[default] #{?#{I/f:title},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:title}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:usstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:usstyle}}#[default] #{?#{I/f:utf8},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:utf8}}#[default]\0"
        .as_slice(),
    b"#[#{E:tree-mode-border-style},acs]qqqqqqqqqqqqqqn#{R:q,#{window_width}}#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]prefix        #[#{E:tree-mode-border-style},acs]x#[default] #{prefix}\0"
        .as_slice(),
    b"#[fg=themelightgrey]mouse         #[#{E:tree-mode-border-style},acs]x#[default] #{?mouse,#{?#{I/c:kmous},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/c:kmous},,#[align=right]unavailable: [kmous] missing}\0"
        .as_slice(),
    b"#[fg=themelightgrey]set-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{set-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{set-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_slice(),
    b"#[fg=themelightgrey]get-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{get-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{get-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_slice(),
    b"#[fg=themelightgrey]focus-events  #[#{E:tree-mode-border-style},acs]x#[default] #{?focus-events,#{?#{I/f:focus},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/f:focus},,#[align=right]unavailable: [Enfcs] or [Dcfcs] missing}\0"
        .as_slice(),
    b"#[fg=themelightgrey]extended-keys #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{extended-keys},off},#{?#{I/f:extkeys},,#[fg=themered]}#{extended-keys},#[fg=themelightgrey]off} #{?#{I/f:extkeys},,#[align=right]unavailable: [Eneks] or [Dseks] missing}\0"
        .as_slice(),
    b"#[fg=themelightgrey]set-titles    #[#{E:tree-mode-border-style},acs]x#[default] #{?set-titles,on,#[fg=themelightgrey]off}\0"
        .as_slice(),
    b"#[fg=themelightgrey]escape-time   #[#{E:tree-mode-border-style},acs]x#[default] #{escape-time} ms\0"
        .as_slice(),
];

/// Geometry shared by the pane and status steps, sampled before either screen is copied.
struct ClientPreview {
    area: Rect,
    status_lines: u32,
    status_offset: u32,
}

impl ClientPreview {
    /// Reserves status rows only when they leave room in the preview, as in `window_client_draw()`.
    fn new(area: Rect, status_lines: u32, status_at_top: bool) -> Self {
        let height = area
            .size
            .height;
        let status_lines = if status_lines >= height { 0 } else { status_lines };
        Self {
            area,
            status_lines,
            status_offset: if status_at_top { status_lines } else { 0 },
        }
    }

    /// Copies an optional pane and positions the separator before its style is expanded.
    fn draw_pane(&self, writer: &mut ScreenWriter<'_>, source: Option<&Screen>) {
        let Rect {
            origin,
            size,
        } = self.area;
        writer.cursor_move(Some(origin.x), Some(origin.y + self.status_offset), false);
        if let Some(source) = source {
            writer.preview_rows(
                source,
                size.width,
                size.height
                    .checked_sub(2 + self.status_lines),
            );
        }
        let border_y = if self.status_offset != 0 {
            origin.y + 2
        } else {
            origin.y + size.height - 1 - self.status_lines
        };
        writer.cursor_move(Some(origin.x), Some(border_y), false);
    }

    /// Writes the resolved separator style, then copies the freshly borrowed status screen.
    fn draw_status(&self, writer: &mut ScreenWriter<'_>, border_cell: &Cell, source: &Screen) {
        let Rect {
            origin,
            size,
        } = self.area;
        writer.hline(size.width, false, false, BoxLines::BOX_LINES_DEFAULT, Some(border_cell));
        let status_y = if self.status_offset != 0 {
            origin.y
        } else {
            origin.y + size.height - self.status_lines
        };
        writer.cursor_move(Some(origin.x), Some(status_y), false);
        writer.fast_copy(source, 0, 0, size.width, self.status_lines);
    }
}

impl ClientModeItem {
    /// Records the identity of a candidate already pinned by the mode state.
    pub(crate) fn new(key: ClientKey) -> Self {
        Self {
            key,
        }
    }

    /// Returns the row's client identity without retaining another client pin.
    pub fn client_key(&self) -> ClientKey {
        self.key
    }

    /// Draws client info or pane/status preview, optionally avoiding the pane hosting this mode.
    /// Port of `window_client_draw()`; detached or unresolved clients draw nothing.
    /// Format expansion precedes pure offscreen copies so no registry borrow spans callbacks.
    pub(super) fn draw(
        &self,
        context: &mut ModeCtx<'_>,
        hide_preview_this_pane: bool,
        preview_is_info: bool,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        // Step 1: resolve the live attachment before choosing either preview representation.
        let ui = context.ui();
        let selected = ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client(self.key)?;
                if client
                    .flags()
                    .intersects(ClientFlags::UNATTACHED)
                {
                    return None;
                }
                let window = clients.client_current_window(models, self.key)?;
                let mut pane = window.active_key();
                if hide_preview_this_pane && pane == Some(context.pane_key()) {
                    pane = window
                        .history_keys()
                        .next();
                }
                Some((window.option_owner(), pane))
            });
        let Some((option_owner, pane_key)) = selected else {
            return;
        };
        let cursor = draw.cursor();
        if preview_is_info {
            self.draw_info(ui, draw, width, height);
            return;
        }
        // Step 2: compose pane, separator and status in the original write/format order.
        self.draw_preview(
            context,
            option_owner,
            pane_key,
            draw,
            Rect {
                origin: cursor,
                size: Size {
                    width,
                    height,
                },
            },
        );
    }

    /// Composes the pane/status part of `window_client_draw()` after live target resolution.
    /// Store borrows cover only offscreen copies; style expansion can reenter between them.
    ///
    /// # Panics
    /// Panics if the resolved pane or pinned client disappears before its copy.
    fn draw_preview(
        &self,
        context: &ModeCtx<'_>,
        option_owner: OptionOwner,
        pane_key: Option<PaneKey>,
        draw: &mut TreeDraw<'_>,
        area: Rect,
    ) {
        let ui = context.ui();
        let writer = context
            .input()
            .writer();
        // Step 1: reserve status rows, then lend only the current pane screen to the renderer.
        let status = crate::status::view::StatusView::new(ui);
        let preview = ClientPreview::new(area, status.line_size(self.key), status.at_line(self.key) == Some(0));
        if let Some(pane_key) = pane_key {
            // Tree preview writers have no pane target or callbacks; copying cannot re-enter the registry.
            let mux = ui.mux();
            mux.screens()
                .with_pane(pane_key, |pane| {
                    draw.write(writer, |writer| preview.draw_pane(writer, Some(pane.base())));
                })
                .expect("preview pane screens are registered");
        } else {
            draw.write(writer, |writer| preview.draw_pane(writer, None));
        }
        // Step 2: style expansion follows the pane copy and precedes the status copy.
        let mut gc = GRID_DEFAULT_CELL;
        apply_style(
            &mut gc,
            ui.formats()
                .options(option_owner),
            b"tree-mode-border-style",
            None,
            || FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
        );
        // Step 3: reborrow status after expansion; never freeze it alongside the pane facts.
        ui.with_client_view(self.key, |view| {
            let status = view.status_line();
            draw.write(writer, |writer| preview.draw_status(writer, &gc, status.base_screen()));
        })
        .expect("preview client is pinned");
    }

    /// Expands a client key format with the zero-based visible line number.
    /// Port of `window_client_get_key()`; invalid key names produce `Key::UNKNOWN`.
    pub(super) fn key(&self, context: &mut ModeCtx<'_>, key_format: &BStr, line: u32) -> Key {
        let mut formats = FormatTree::new_for_keys(
            context
                .input()
                .formats(),
            FormatContext::Jobs,
            None,
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        formats.defaults_by_key(Some(self.key), None, None, None);
        formats.add(b"line", |message| write!(message, "{line}"));
        let expanded = formats.expand(key_format);
        Key::from_name(
            context
                .input()
                .widths(),
            context
                .input()
                .characters(),
            &expanded,
        )
        .unwrap_or(Key::UNKNOWN)
    }

    /// Expands client/terminal information into clipped preview rows and extends the separator.
    /// Port of `window_client_draw_info()`; requires the pinned client to have a current window.
    fn draw_info(&self, ui: UiBorrow<'_>, draw: &mut TreeDraw<'_>, width: u32, height: u32) {
        let (option_owner, clipboard_invalid) = ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(self.key)
                    .expect("pinned client");
                let window = clients
                    .client_current_window(models, self.key)
                    .expect("attached client window");
                (
                    window.option_owner(),
                    client
                        .tty()
                        .term()
                        .flags()
                        .contains(TermFlags::INVALID_MS),
                )
            });
        let cursor = draw.cursor();
        let area = Rect {
            origin: cursor,
            size: Size {
                width,
                height,
            },
        };
        let mut ft = FormatTree::new_with_defaults(ui.formats(), None, Some(self.key), None, None, None);
        if clipboard_invalid {
            ft.add(b"clipboard_invalid", |message| message.bytes(b"1"));
        } else {
            ft.add(b"clipboard_invalid", |message| message.bytes(b"0"));
        }
        ui.with_writer(|borrow| {
            draw.write(borrow, |writer| writer.cursor_move(Some(cursor.x), Some(cursor.y), false))
        });
        let mut rows = 0;
        for line in WINDOW_CLIENT_INFO_LINES
            .iter()
            .take(height as usize)
        {
            let format = c_string::c_string_bytes(line);
            let expanded = ft.expand(format);
            ui.with_writer(|borrow| {
                draw.write(borrow, |writer| {
                    draw_client_info_line(
                        &FormatDrawInputs {
                            style_links: ui
                                .formats()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        writer,
                        area,
                        rows,
                        &expanded,
                    );
                })
            });
            rows += 1;
        }
        if width > 14 && rows < height {
            let mut gc = GRID_DEFAULT_CELL;
            apply_style(
                &mut gc,
                ui.formats()
                    .options(option_owner),
                b"tree-mode-border-style",
                None,
                || FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
            );
            ui.with_writer(|borrow| {
                draw.write(borrow, |writer| {
                    writer.cursor_move(Some(cursor.x + 14), Some(cursor.y + rows), false);
                    writer.vline(height - rows, false, false, Some(&gc));
                })
            });
        }
    }
}

/// Draws one expanded info row without choosing a client, target, option owner or format context.
fn draw_client_info_line(
    inputs: &FormatDrawInputs<'_>,
    writer: &mut ScreenWriter<'_>,
    area: Rect,
    row: u32,
    expanded: &[u8],
) {
    writer.cursor_move(
        Some(
            area.origin
                .x,
        ),
        Some(
            area.origin
                .y
                + row,
        ),
        false,
    );
    format_draw(
        inputs,
        writer,
        &GRID_DEFAULT_CELL,
        area.size
            .width,
        expanded,
        None,
        false,
    );
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::ClientModeItem;
    use crate::test_fixtures::UiFixture;

    mod preview {
        use soma_emulator::screen::screen::{Screen, ScreenMode};
        use soma_emulator::screen_write::screen_writer::ScreenWriter;
        use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use soma_kernel::colour::colour::Colour;
        use soma_kernel::geometry::{Point, Rect, Size};

        use super::super::ClientPreview;
        use crate::test_fixtures;

        fn render(status_lines: u32, top: bool, has_pane: bool) -> Vec<Vec<Cell>> {
            test_fixtures::render(12, 8, |ui, writer| {
                let mut pane = Screen::default();
                pane.init(ui.screen_resources(), 12, 6, 0);
                pane.remove_mode(ScreenMode::CURSOR);
                {
                    ui.with_writer(|borrow| {
                        let mut source = ScreenWriter::start(borrow, &mut pane);
                        for row in 0..6 {
                            source.cursor_move(Some(0), Some(row), false);
                            source.puts(&GRID_DEFAULT_CELL, |out| write!(out, "pane-{row}"));
                        }
                        source.finish();
                    });
                }
                for row in 0..8 {
                    writer.cursor_move(Some(0), Some(row), false);
                    writer.puts(&GRID_DEFAULT_CELL, |out| out.bytes(b"............"));
                }
                let preview = ClientPreview::new(
                    Rect {
                        origin: Point {
                            x: 1,
                            y: 1,
                        },
                        size: Size {
                            width: 8,
                            height: 6,
                        },
                    },
                    status_lines,
                    top,
                );
                preview.draw_pane(writer, has_pane.then_some(&pane));
                // Status is prepared after the pane step, just as after live style expansion.
                let mut status = Screen::default();
                status.init(ui.screen_resources(), 12, 2, 0);
                {
                    ui.with_writer(|borrow| {
                        let mut source = ScreenWriter::start(borrow, &mut status);
                        for row in 0..2 {
                            source.cursor_move(Some(0), Some(row), false);
                            source.puts(&GRID_DEFAULT_CELL, |out| write!(out, "status-{row}"));
                        }
                        source.finish();
                    });
                }
                let border_cell = Cell {
                    foreground: Colour::Palette(2),
                    ..GRID_DEFAULT_CELL
                };
                preview.draw_status(writer, &border_cell, &status);
            })
        }

        /// Pane/status previews preserve offsets, clipping and the original top-status separator position.
        #[test]
        fn pane_status_preview_golden() {
            for (top, expected) in [
                (
                    false,
                    [
                        "............",
                        ".pane-0  ...",
                        ".pane-1  ...",
                        ".pane-2  ...",
                        "............",
                        ".qqqqqqqq...",
                        ".status-0...",
                        "............",
                    ],
                ),
                (
                    true,
                    [
                        "............",
                        ".status-0...",
                        ".pane-0  ...",
                        ".qqqqqqqq...",
                        ".pane-2  ...",
                        "............",
                        "............",
                        "............",
                    ],
                ),
            ] {
                let cells = render(1, top, true);
                let rows: Vec<Vec<u8>> = cells
                    .iter()
                    .map(|row| {
                        row.iter()
                            .flat_map(|cell| {
                                cell.character
                                    .as_bytes()
                                    .iter()
                                    .copied()
                            })
                            .collect()
                    })
                    .collect();
                assert_eq!(
                    rows,
                    expected.map(|row| row
                        .as_bytes()
                        .to_vec()),
                    "top={top}"
                );
                let border_y = if top { 3 } else { 5 };
                assert!(
                    cells[border_y][1..9]
                        .iter()
                        .all(|cell| cell.foreground == Colour::Palette(2))
                );
            }
        }

        /// A missing pane still draws status, while a status at least as tall as the area reserves no rows.
        #[test]
        fn missing_pane_and_oversized_status_keep_the_existing_geometry() {
            let cells = render(1, false, false);
            assert_eq!(
                cells[1][1]
                    .character
                    .as_bytes(),
                b"."
            );
            assert_eq!(
                cells[6][1]
                    .character
                    .as_bytes(),
                b"s"
            );
            for top in [false, true] {
                let cells = render(6, top, true);
                assert_eq!(
                    cells[1][1]
                        .character
                        .as_bytes(),
                    b"p"
                );
                assert_eq!(
                    cells[6][1]
                        .character
                        .as_bytes(),
                    b"q"
                );
            }
        }
    }

    /// Snapshots never acquire or return a client pin; the mode state alone owns them.
    #[test]
    fn row_snapshots_do_not_change_client_pins() {
        let fixture = UiFixture::new();
        let key = fixture.client(b"shared-pin");
        let clients = fixture
            .borrow()
            .clients();
        let pin = clients
            .pins()
            .retain(key);
        let item = Rc::new(ClientModeItem::new(key));
        let snapshot = Rc::clone(&item);
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
        drop(item);
        clients
            .pins()
            .release(pin);
        assert_eq!(snapshot.key, key);
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        drop(snapshot);
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        let deferred = fixture
            .borrow()
            .mux()
            .deferred_frees();
        assert_eq!(deferred.turn_cutoff(10), 0);
    }
}

//! Display-panes numbers, preview capture, border maps and scaled/clipped layer writes.

use crate::emulator::screen::Screen;
use crate::emulator::screen_resources::ScreenResources;
use crate::emulator::screen_write::{BorderCellType, ScreenWriter};
use crate::emulator::writer_borrow::WriterBorrow;
use crate::format::{FormatDrawInputs, format_draw};
use crate::kernel::attributes::CellAttributes;
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::geometry::{Point, Rect, Size};
use crate::kernel::model_key::{LayoutNodeKey, WindowKey};
use crate::mux::ModelRegistry;
use crate::mux::layout::LayoutTree;
use crate::mux::window::{LayoutCellKind, Pane, PaneStatus, Window};
use crate::ui::mode::clock::WINDOW_CLOCK_TABLE;
use bstr::BString;

/// A drawn preview's public pane ID and half-open screen rectangle, in draw order.
/// Mirrors `struct window_panes_area`; later floating areas take precedence during mouse lookup.
#[derive(Copy, Clone)]
pub(super) struct DisplayPanesArea {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub sx: u32,
    pub sy: u32,
}

/// Where a display-panes number is drawn inside a pane.
/// Carries the text or five-row box selected by `window_panes_draw_number()` geometry rules.
pub(super) struct PaneDigit {
    /// Big 5x5 clock digits, rather than a single text line.
    pub big: bool,
    pub width: u32,
    /// Offset from the pane origin. The caller adds `x`/`y`.
    pub px: u32,
    pub py: u32,
}

/// C returns without drawing when the pane is narrower than the number.
/// The big-digit box is `len * 6 - 1` wide and 5 rows tall (7 with a format
/// line). A pane that cannot hold it falls back to centred text.
/// Port of the placement rules in `window_panes_draw_number()`; `len` is a nonzero digit count.
pub(super) fn pane_digit_origin(sx: u32, sy: u32, len: u32, llen: u32, has_format: bool) -> Option<PaneDigit> {
    if sx < len {
        return None;
    }
    let big_width = len * 6 - 1;
    let min_sy = if has_format { 7 } else { 5 };
    if sx < big_width || sy < min_sy {
        let mut width = len;
        if llen != 0 && sx > len + llen {
            width += llen + 1;
        }
        return Some(PaneDigit {
            big: false,
            width,
            px: (sx - width) / 2,
            py: sy / 2,
        });
    }
    Some(PaneDigit {
        big: true,
        width: big_width,
        px: (sx - big_width) / 2,
        py: (sy - 5) / 2,
    })
}

/// Owned label, placement and expanded styles/format prepared without holding mode state.
/// Separates reentrant `window_panes_draw_number()` preparation from offscreen writes.
pub(super) struct PreparedPaneNumber {
    pub digit: PaneDigit,
    pub label: String,
    pub letter: Option<u8>,
    pub foreground: Cell,
    pub background: Cell,
    pub has_format: bool,
    pub expanded_format: Option<BString>,
}

impl PreparedPaneNumber {
    /// Writes the prepared text or clock-digit box, then the format and optional letter in upstream order.
    /// Port of the rendering in `window_panes_draw_number()`; the rectangle is the one used for
    /// preparation. Only mutates the supplied screen writer, without model queries or expansion.
    pub(super) fn draw(
        &self,
        inputs: &FormatDrawInputs<'_>,
        writer: &mut ScreenWriter<'_>,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) {
        // Step 1: small panes use text and its optional format row rather than block digits.
        if !self
            .digit
            .big
        {
            let column = x + self
                .digit
                .px;
            let row = y + self
                .digit
                .py;
            writer.cursor_move(Some(column), Some(row), false);
            writer.puts(&self.foreground, |out| {
                out.bytes(
                    self.label
                        .as_bytes(),
                )
            });
            if self
                .digit
                .width as usize
                > self
                    .label
                    .len()
            {
                writer.puts(&self.foreground, |out| {
                    out.bytes(b" ");
                    if let Some(letter) = self.letter {
                        out.bytes(&[letter]);
                    }
                });
            }
            if self.has_format && height > 1 {
                self.draw_format(inputs, writer, x, y, width);
            }
            return;
        }

        // Step 2: draw the five-row digit box before its format and letter annotations.
        let column = self.draw_digits(writer, x, y);
        if height <= 6 {
            return;
        }
        self.draw_format(inputs, writer, x, y, width);
        if let Some(letter) = self.letter {
            let column = x + column - 2;
            let row = y
                + self
                    .digit
                    .py
                + 5;
            writer.cursor_move(Some(column), Some(row), false);
            writer.puts(&self.foreground, |out| out.bytes(&[letter]));
        }
    }

    /// Writes the block-digit phase of `window_panes_draw_number()` without changing writer ownership.
    /// Returns the pane-relative column after the last digit for the trailing letter placement.
    fn draw_digits(&self, writer: &mut ScreenWriter<'_>, x: u32, y: u32) -> u32 {
        let mut column = self
            .digit
            .px;
        for byte in self
            .label
            .bytes()
        {
            if !byte.is_ascii_digit() {
                continue;
            }
            let index = usize::from(byte - b'0');
            for row in 0..5 {
                for digit_column in 0..5 {
                    if WINDOW_CLOCK_TABLE[index][row as usize][digit_column as usize] != 0 {
                        writer.cursor_move(
                            Some(x + column + digit_column),
                            Some(
                                y + self
                                    .digit
                                    .py
                                    + row,
                            ),
                            false,
                        );
                        writer.put_char(&self.background, b' ');
                    }
                }
            }
            column += 6;
        }
        column
    }

    /// Writes the previously expanded format at the pane origin if it is nonempty and has space.
    /// Port of `window_panes_draw_format()`; does not expand formats or finish the caller's writer.
    fn draw_format(
        &self,
        inputs: &FormatDrawInputs<'_>,
        writer: &mut ScreenWriter<'_>,
        x: u32,
        y: u32,
        width: u32,
    ) {
        let Some(expanded) = &self.expanded_format else {
            return;
        };
        if expanded.is_empty() || width == 0 {
            return;
        }
        writer.cursor_move(Some(x), Some(y), false);
        format_draw(inputs, writer, &self.foreground, width, expanded, None, false);
    }
}

/// One visible pane's scaled hit area and optional owned number rendering, ready for offscreen writes.
/// The controller rechecks its public ID and selects the current source screen before drawing.
pub(super) struct PreparedPane {
    pub area: DisplayPanesArea,
    pub number: Option<PreparedPaneNumber>,
}

/// Ordered, formatted preview layers; source identities are rechecked by the controller before each write.
pub(super) struct DisplayPanesScene {
    pub source: Size,
    pub destination: Size,
    pub border_cell: Cell,
    pub tiled: Vec<PreparedPane>,
    pub floating: Vec<PreparedPane>,
}

impl DisplayPanesScene {
    /// Writes one concrete layer and its hit area, clearing below floating content and outlining it last.
    /// Inputs are already revalidated; no format expansion, source selection or callbacks occur here.
    pub(super) fn draw_pane(
        &self,
        pane: &PreparedPane,
        inputs: &FormatDrawInputs<'_>,
        source: &Screen,
        writer: &mut ScreenWriter<'_>,
        areas: &mut Vec<DisplayPanesArea>,
        borders: Option<(Point<i32>, Point<i32>)>,
    ) {
        window_panes_clear_floating_area(writer, borders, self.destination);
        areas.push(pane.area);
        pane.draw(inputs, source, writer, (self.source, self.destination));
        window_panes_draw_floating_border(writer, borders, &self.border_cell, self.destination);
    }
}

impl PreparedPane {
    /// Copies the supplied content, then writes the prepared number without model queries or expansion.
    /// Port of the pure rendering in `window_panes_draw_pane()`; never enlarges source content.
    pub(super) fn draw(
        &self,
        inputs: &FormatDrawInputs<'_>,
        source: &Screen,
        writer: &mut ScreenWriter<'_>,
        (source_size, destination_size): (Size, Size),
    ) {
        let DisplayPanesArea {
            x,
            y,
            sx,
            sy,
            ..
        } = self.area;
        writer.cursor_move(Some(x), Some(y), false);
        if source_size.width <= destination_size.width && source_size.height <= destination_size.height {
            writer.fast_copy(
                source,
                0,
                source
                    .grid()
                    .history_size(),
                sx,
                sy,
            );
        } else {
            writer.preview_rows(source, sx, Some(sy));
        }
        if let Some(number) = &self.number {
            number.draw(inputs, writer, x, y, sx, sy);
        }
    }
}

/// Captures visible base cells without history before the controller temporarily zooms the mode pane.
/// Port of `window_panes_set_preview()`; finishes the offscreen writer before restoring mode and cursor.
pub(super) fn capture_preview(
    source: &Screen,
    resources: ScreenResources,
    writer_borrow: WriterBorrow<'_>,
) -> Box<Screen> {
    let grid = source.grid();
    let width = grid.width();
    let height = grid.height();
    let history_size = grid.history_size();
    let mut preview = Box::new(Screen::default());
    preview.init(resources, width, height, 0);
    let mut writer = ScreenWriter::start(writer_borrow, &mut *preview);
    writer.fast_copy(source, 0, history_size, width, height);
    writer.finish();
    drop(writer);
    preview.set_mode(source.mode());
    preview.set_cursor(source.cursor());
    preview
}

bitflags::bitflags! {
    /// Connections from one preview cell to its neighbours; mirrors `WINDOW_PANES_BORDER_*`.
    /// Marking merges connections so perpendicular lines retain their junctions.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct PaneBorderSides: u8 {
        const LEFT = 0x1;
        const RIGHT = 0x2;
        const UP = 0x4;
        const DOWN = 0x8;
    }
}

/// One draw's row-major border connections, owning exactly one bitmap allocation.
/// The cell count is `size.width * size.height`; marking only ORs bits into visible cells.
/// Encapsulates the temporary map used by `window_panes_draw_borders()` and floating borders.
pub(super) struct BorderMap {
    cells: Vec<PaneBorderSides>,
    size: Size,
}

impl BorderMap {
    /// Allocates an empty destination-sized map, replacing the upstream temporary `xcalloc`.
    pub(super) fn new(size: Size) -> Self {
        Self {
            cells: vec![PaneBorderSides::empty(); size.width as usize * size.height as usize],
            size,
        }
    }

    /// Marks tiled separators, pane-status borders and joins in upstream pass order.
    /// The registry borrow ends before the caller writes this map to its offscreen screen.
    pub(super) fn mark_window_borders(
        &mut self,
        registry: &ModelRegistry,
        window_key: WindowKey,
        root: LayoutNodeKey,
        source: Size,
        status: PaneStatus,
    ) {
        let window = registry
            .window_storage(window_key)
            .expect("display-panes source window");
        self.mark_borders_cell(window.layout(), root, source);
        window_panes_mark_pane_status_borders(self, registry, window_key, root, source, self.size, status);
        self.mark_border_joins_cell(window.layout(), root, source);
    }

    /// Addresses a cell in the row-major bitmap; the caller checks visibility before indexing it.
    fn index(&self, x: u32, y: u32) -> usize {
        let size = self.size;
        (y * size.width + x) as usize
    }

    /// Merges connections into a visible cell; out-of-map coordinates do not write.
    /// Port of `window_panes_mark_border()`.
    fn mark_border(&mut self, x: u32, y: u32, mask: PaneBorderSides) {
        let size = self.size;
        if x < size.width && y < size.height {
            let index = self.index(x, y);
            self.cells[index].insert(mask);
        }
    }

    /// Marks a clipped vertical half-open interval, retaining both sides for a single cell.
    /// Port of `window_panes_mark_vline()`; reversed intervals or an invisible column do nothing.
    fn mark_vline(&mut self, x: i32, mut y: i32, mut y2: i32) {
        let size = self.size;
        if x < 0 || x as u32 >= size.width || y2 <= y {
            return;
        }
        if y < 0 {
            y = 0;
        }
        if y2 as u32 > size.height {
            y2 = size.height as i32;
        }
        let mut yy = y;
        while yy < y2 {
            let mut mask = PaneBorderSides::empty();
            if yy > y {
                mask.insert(PaneBorderSides::UP);
            }
            if yy + 1 < y2 {
                mask.insert(PaneBorderSides::DOWN);
            }
            if mask.is_empty() {
                mask = PaneBorderSides::UP | PaneBorderSides::DOWN;
            }
            self.mark_border(x as u32, yy as u32, mask);
            yy += 1;
        }
    }

    /// Marks a clipped horizontal half-open interval, retaining both sides for a single cell.
    /// Port of `window_panes_mark_hline()`; reversed intervals or an invisible row do nothing.
    fn mark_hline(&mut self, mut x: i32, mut x2: i32, y: i32) {
        let size = self.size;
        if y < 0 || y as u32 >= size.height || x2 <= x {
            return;
        }
        if x < 0 {
            x = 0;
        }
        if x2 as u32 > size.width {
            x2 = size.width as i32;
        }
        let mut xx = x;
        while xx < x2 {
            let mut mask = PaneBorderSides::empty();
            if xx > x {
                mask.insert(PaneBorderSides::LEFT);
            }
            if xx + 1 < x2 {
                mask.insert(PaneBorderSides::RIGHT);
            }
            if mask.is_empty() {
                mask = PaneBorderSides::LEFT | PaneBorderSides::RIGHT;
            }
            self.mark_border(xx as u32, y as u32, mask);
            xx += 1;
        }
    }

    /// Marks tiled separators in post-order, skipping separators after the final tiled sibling.
    /// Port of `window_panes_mark_borders_cell()`; `cell` belongs to `tree` and `source` is its
    /// original extent. Uses the parent's scaling rules without changing layout or querying panes.
    fn mark_borders_cell(&mut self, tree: &LayoutTree, cell: LayoutNodeKey, source: Size) {
        if tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return;
        }
        let size = self.size;
        let (dsx, dsy) = (size.width, size.height);
        for &child in tree.children(cell) {
            self.mark_borders_cell(tree, child, source);
            if tree.is_floating(child) || window_panes_next_tiled_cell(tree, child).is_none() {
                continue;
            }
            let geometry = tree.geometry(cell);
            let child_geometry = tree.geometry(child);
            if tree.kind(cell) == LayoutCellKind::LAYOUT_LEFTRIGHT {
                let x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, source.width, dsx);
                let y = window_panes_map_y(geometry.yoff as u32, source.height, dsy);
                let y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, source.height, dsy);
                self.mark_vline(x, y, y2);
            } else {
                let x = window_panes_map_x(geometry.xoff as u32, source.width, dsx);
                let x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, source.width, dsx);
                let y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, source.height, dsy);
                self.mark_hline(x, x2, y);
            }
        }
    }

    /// Connects separator endpoints to existing perpendicular borders in post-order.
    /// Port of `window_panes_mark_border_joins_cell()`; call after separator and pane-status
    /// marking. `cell` and `source` have the same ownership and scaling contract as the first pass.
    fn mark_border_joins_cell(&mut self, tree: &LayoutTree, cell: LayoutNodeKey, source: Size) {
        if tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return;
        }
        let size = self.size;
        let (dsx, dsy) = (size.width, size.height);
        for &child in tree.children(cell) {
            self.mark_border_joins_cell(tree, child, source);
            if tree.is_floating(child) || window_panes_next_tiled_cell(tree, child).is_none() {
                continue;
            }
            let geometry = tree.geometry(cell);
            let child_geometry = tree.geometry(child);
            if tree.kind(cell) == LayoutCellKind::LAYOUT_LEFTRIGHT {
                let x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, source.width, dsx);
                let y = window_panes_map_y(geometry.yoff as u32, source.height, dsy);
                let y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, source.height, dsy);
                if x < 0 || x as u32 >= dsx {
                    continue;
                }
                if y > 0 && window_panes_border_has_horizontal(self.cells[self.index(x as u32, (y - 1) as u32)])
                {
                    self.mark_border(x as u32, (y - 1) as u32, PaneBorderSides::DOWN);
                    self.mark_border(x as u32, y as u32, PaneBorderSides::UP);
                }
                if (y2 as u32) < dsy
                    && window_panes_border_has_horizontal(self.cells[self.index(x as u32, y2 as u32)])
                {
                    self.mark_border(x as u32, y2 as u32, PaneBorderSides::UP);
                    self.mark_border(x as u32, (y2 - 1) as u32, PaneBorderSides::DOWN);
                }
            } else {
                let x = window_panes_map_x(geometry.xoff as u32, source.width, dsx);
                let x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, source.width, dsx);
                let y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, source.height, dsy);
                if y < 0 || y as u32 >= dsy {
                    continue;
                }
                if x > 0 && window_panes_border_has_vertical(self.cells[self.index((x - 1) as u32, y as u32)]) {
                    self.mark_border((x - 1) as u32, y as u32, PaneBorderSides::RIGHT);
                    self.mark_border(x as u32, y as u32, PaneBorderSides::LEFT);
                }
                if (x2 as u32) < dsx
                    && window_panes_border_has_vertical(self.cells[self.index(x2 as u32, y as u32)])
                {
                    self.mark_border(x2 as u32, y as u32, PaneBorderSides::LEFT);
                    self.mark_border((x2 - 1) as u32, y as u32, PaneBorderSides::RIGHT);
                }
            }
        }
    }

    /// Writes nonempty cells in row-major order with the template style and single-line ACS glyphs.
    /// Port of the bitmap drawing loops in `window_panes_draw_borders()` and
    /// `window_panes_draw_floating_border()`; moves the supplied writer cursor but does not finish it.
    pub(super) fn draw(&self, writer: &mut ScreenWriter<'_>, cell: &Cell) {
        let size = self.size;
        for y in 0..size.height {
            for x in 0..size.width {
                let mask = self.cells[self.index(x, y)];
                if mask.is_empty() {
                    continue;
                }
                let cell_type = window_panes_border_cell_type(mask);
                let mut border = *cell;
                border
                    .attributes
                    .insert(CellAttributes::CHARSET);
                border.character = cell_type.single();
                writer.cursor_move(Some(x), Some(y), false);
                writer.write_cell(&border);
            }
        }
    }
}

/// Finds the next nonfloating sibling without changing traversal order, or `None` at the end.
/// Port of `window_panes_next_tiled_cell()`; the key must belong to the supplied tree.
fn window_panes_next_tiled_cell(tree: &LayoutTree, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
    let mut next = tree.next(cell);
    while let Some(cell) = next {
        if !tree.is_floating(cell) {
            return Some(cell);
        }
        next = tree.next(cell);
    }
    None
}

/// Maps connection bits to the upstream junction, including one-sided lines and the empty mask.
/// Port of `window_panes_border_cell_type()`, matching `redraw_get_cell_type()`.
fn window_panes_border_cell_type(mask: PaneBorderSides) -> BorderCellType {
    let sides = (
        mask.contains(PaneBorderSides::LEFT),
        mask.contains(PaneBorderSides::RIGHT),
        mask.contains(PaneBorderSides::UP),
        mask.contains(PaneBorderSides::DOWN),
    );
    match sides {
        (true, true, true, true) => BorderCellType::Cross,
        (true, true, true, false) => BorderCellType::UpTee,
        (true, true, false, true) => BorderCellType::DownTee,
        (true, _, false, false) | (_, true, false, false) => BorderCellType::Horizontal,
        (true, false, true, true) => BorderCellType::LeftTee,
        (true, false, true, false) => BorderCellType::UpLeft,
        (true, false, false, true) => BorderCellType::DownLeft,
        (false, true, true, true) => BorderCellType::RightTee,
        (false, true, true, false) => BorderCellType::UpRight,
        (false, true, false, true) => BorderCellType::DownRight,
        (false, false, true, _) | (false, false, _, true) => BorderCellType::Vertical,
        _ => BorderCellType::None,
    }
}

fn window_panes_border_has_horizontal(mask: PaneBorderSides) -> bool {
    mask.intersects(PaneBorderSides::LEFT | PaneBorderSides::RIGHT)
}

fn window_panes_border_has_vertical(mask: PaneBorderSides) -> bool {
    mask.intersects(PaneBorderSides::UP | PaneBorderSides::DOWN)
}

/// Classifies a preview using the saved unzoomed cell before the current cell.
/// Port of `window_panes_pane_floating()`; a pane without either cell is not floating.
pub(super) fn is_preview_pane_floating(window: &Window, pane: &Pane) -> bool {
    let cell = match pane.saved_layout_cell() {
        Some(cell) => Some(cell),
        None => pane.layout_cell(),
    };
    let Some(cell) = cell else {
        return false;
    };
    window
        .layout()
        .is_floating(cell)
}
/// Scales and clips a pane rectangle, reserving the applicable pane-status row.
/// Port of `window_panes_get_geometry()`; `root` and the pane's cell belong to `window`.
/// Returns `None` for absent cells, empty source/destination sizes or invisible rectangles.
pub(super) fn window_panes_get_geometry(
    pane: &Pane,
    window: &Window,
    root: LayoutNodeKey,
    source: Size,
    destination: Size,
    status: PaneStatus,
) -> Option<Rect> {
    let cell = pane
        .saved_layout_cell()
        .or_else(|| pane.layout_cell())?;
    if source.width == 0 || source.height == 0 || destination.width == 0 || destination.height == 0 {
        return None;
    }
    let geometry = window
        .layout()
        .geometry(cell);
    let scaled_x = geometry.xoff as u32;
    let scaled_y = geometry.yoff as u32;
    let (x, mut y, mut x2, mut y2) = if source.width <= destination.width && source.height <= destination.height
    {
        (scaled_x, scaled_y, scaled_x + geometry.sx, scaled_y + geometry.sy)
    } else {
        (
            scaled_x * destination.width / source.width,
            scaled_y * destination.height / source.height,
            (scaled_x + geometry.sx) * destination.width / source.width,
            (scaled_y + geometry.sy) * destination.height / source.height,
        )
    };
    if x >= destination.width || y >= destination.height {
        return None;
    }
    if x2 <= x {
        x2 = x + 1;
    }
    if y2 <= y {
        y2 = y + 1;
    }
    x2 = x2.min(destination.width);
    y2 = y2.min(destination.height);
    let width = x2 - x;
    let mut height = y2 - y;
    if width == 0 || height == 0 {
        return None;
    }
    if window
        .layout()
        .add_horizontal_border(root, cell, status)
        && height > 1
    {
        if status == PaneStatus::Top {
            y += 1;
        }
        height -= 1;
    }
    Some(Rect {
        origin: Point {
            x,
            y,
        },
        size: Size {
            width,
            height,
        },
    })
}
/// Maps a source column without enlargement, truncating only when the preview is narrower.
/// Port of `window_panes_map_x()`; layout coordinates and extents fit the terminal grid range.
fn window_panes_map_x(x: u32, osx: u32, dsx: u32) -> i32 {
    if osx <= dsx {
        return x as i32;
    }
    // osx > dsx, so osx != 0. The scaled column is at most x.
    (x * dsx / osx) as i32
}
/// Maps a source row without enlargement, truncating only when the preview is shorter.
/// Port of `window_panes_map_y()`; layout coordinates and extents fit the terminal grid range.
fn window_panes_map_y(y: u32, osy: u32, dsy: u32) -> i32 {
    if osy <= dsy {
        return y as i32;
    }
    (y * dsy / osy) as i32
}
/// Adds visible source panes' status boundaries between the separator and join passes.
/// Port of `window_panes_mark_pane_status_borders()`; window/root must be live in `registry`
/// and `destination` must match the map. Status-off or ineligible panes do not mark cells.
fn window_panes_mark_pane_status_borders(
    map: &mut BorderMap,
    registry: &ModelRegistry,
    window_key: WindowKey,
    root: LayoutNodeKey,
    source: Size,
    destination: Size,
    status: PaneStatus,
) {
    if status == PaneStatus::Off {
        return;
    }
    let window = registry
        .window_storage(window_key)
        .expect("display-panes source window");
    for key in window.pane_keys() {
        let pane = registry
            .pane(key)
            .expect("display-panes source pane");
        if pane
            .saved_layout_cell()
            .is_none()
            && !pane.is_visible(window)
        {
            continue;
        }
        let cell = pane
            .saved_layout_cell()
            .or_else(|| pane.layout_cell());
        let Some(cell) = cell else { continue };
        if !window
            .layout()
            .add_horizontal_border(root, cell, status)
        {
            continue;
        }
        let geometry = window
            .layout()
            .geometry(cell);
        let x = window_panes_map_x(geometry.xoff as u32, source.width, destination.width);
        let x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, source.width, destination.width);
        let y = if status == PaneStatus::Top {
            window_panes_map_y(geometry.yoff as u32, source.height, destination.height)
        } else {
            window_panes_map_y(geometry.yoff as u32 + geometry.sy, source.height, destination.height) - 1
        };
        map.mark_hline(x, x2, y);
    }
}
/// Derives scaled floating border endpoints, using `-1` for absent top/left borders at the edge.
/// Port of `window_panes_get_floating_borders()`; returns `None` for missing or tiled cells.
/// Uses the saved unzoomed layout when present and does not mutate pane geometry.
pub(super) fn window_panes_get_floating_borders(
    pane: &Pane,
    window: &Window,
    source: Size,
    destination: Size,
) -> Option<(Point<i32>, Point<i32>)> {
    let cell = pane
        .saved_layout_cell()
        .or_else(|| pane.layout_cell())?;
    if !window
        .layout()
        .is_floating(cell)
    {
        return None;
    }
    let geometry = window
        .layout()
        .geometry(cell);
    let x = if geometry.xoff == 0 {
        -1
    } else {
        window_panes_map_x((geometry.xoff - 1) as u32, source.width, destination.width)
    };
    let y = if geometry.yoff == 0 {
        -1
    } else {
        window_panes_map_y((geometry.yoff - 1) as u32, source.height, destination.height)
    };
    let x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, source.width, destination.width);
    let y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, source.height, destination.height);
    Some((
        Point {
            x,
            y,
        },
        Point {
            x: x2,
            y: y2,
        },
    ))
}
/// Clips content away from visible floating borders; leaves tiled rectangles unchanged.
/// Port of `window_panes_clip_floating_pane()`; `area` is a nonempty scaled pane rectangle.
/// Returns false if borders consume all content, otherwise updates the rectangle in place.
pub(super) fn window_panes_clip_floating_pane(
    borders: Option<(Point<i32>, Point<i32>)>,
    destination: Size,
    area: &mut Rect,
) -> bool {
    let Some((start, end)) = borders else { return true };
    let mut x = area
        .origin
        .x as i32;
    let mut y = area
        .origin
        .y as i32;
    let mut x2 = x + area
        .size
        .width as i32
        - 1;
    let mut y2 = y + area
        .size
        .height as i32
        - 1;
    if start.x >= 0 && x <= start.x {
        x = start.x + 1;
    }
    if start.y >= 0 && y <= start.y {
        y = start.y + 1;
    }
    if (end.x as u32) < destination.width && x2 >= end.x {
        x2 = end.x - 1;
    }
    if (end.y as u32) < destination.height && y2 >= end.y {
        y2 = end.y - 1;
    }
    if x2 < x || y2 < y {
        return false;
    }
    *area = Rect {
        origin: Point {
            x: x as u32,
            y: y as u32,
        },
        size: Size {
            width: (x2 - x + 1) as u32,
            height: (y2 - y + 1) as u32,
        },
    };
    true
}
/// Draws one floating outline after its content, marking top/bottom before left/right.
/// Port of `window_panes_draw_floating_border()`; absent borders or empty destinations do nothing.
/// Uses one temporary map and leaves writer finishing to the screen orchestration.
pub(super) fn window_panes_draw_floating_border(
    writer: &mut ScreenWriter<'_>,
    borders: Option<(Point<i32>, Point<i32>)>,
    cell: &Cell,
    destination: Size,
) {
    if destination.width == 0 || destination.height == 0 {
        return;
    }
    let Some((start, end)) = borders else { return };
    let mut map = BorderMap::new(destination);
    map.mark_hline(start.x, end.x + 1, start.y);
    map.mark_hline(start.x, end.x + 1, end.y);
    map.mark_vline(start.x, start.y, end.y + 1);
    map.mark_vline(end.x, start.y, end.y + 1);
    map.draw(writer, cell);
}

/// Blanks the clipped inclusive floating outline and its interior before preview content is copied.
/// Port of `window_panes_clear_floating_area()`; destination is nonempty when borders exist.
/// Missing or wholly invisible borders do not write; uses the default cell, not the border style.
pub(super) fn window_panes_clear_floating_area(
    writer: &mut ScreenWriter<'_>,
    borders: Option<(Point<i32>, Point<i32>)>,
    destination: Size,
) {
    let Some((start, end)) = borders else { return };
    let x = start
        .x
        .max(0);
    let y = start
        .y
        .max(0);
    let x2 = if end.x as u32 >= destination.width {
        (destination.width - 1) as i32
    } else {
        end.x
    };
    let y2 = if end.y as u32 >= destination.height {
        (destination.height - 1) as i32
    } else {
        end.y
    };
    if x2 < x || y2 < y {
        return;
    }
    for row in y..=y2 {
        writer.cursor_move(Some(x as u32), Some(row as u32), false);
        for _ in x..=x2 {
            writer.put_char(&GRID_DEFAULT_CELL, b' ');
        }
    }
}

#[cfg(test)]
mod tests {
    mod border_map {
        use super::super::{BorderMap, PaneBorderSides, window_panes_border_cell_type};
        use crate::emulator::screen_write::BorderCellType;
        use crate::emulator::test_support::screen_write::render;
        use crate::kernel::attributes::CellAttributes;
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::Colour;
        use crate::kernel::geometry::Size;
        use crate::mux::layout::LayoutTree;
        use crate::mux::test_support::layout_tree;
        use crate::mux::window::LayoutCellKind;
        use crate::text::utf8::Utf8Char;

        mod border_mapping {
            use super::{BorderCellType, Utf8Char, render, window_panes_border_cell_type};
            use super::{BorderMap, Cell, CellAttributes, Colour, GRID_DEFAULT_CELL, PaneBorderSides, Size};

            /// Given every preview border mask, when drawn, then ACS bytes and the supplied style are preserved.
            #[test]
            fn every_border_mask_draws_the_upstream_glyph() {
                // Given
                let map = BorderMap {
                    cells: (0..16)
                        .map(PaneBorderSides::from_bits_truncate)
                        .collect(),
                    size: Size {
                        width: 16,
                        height: 1,
                    },
                };
                let template = Cell {
                    attributes: CellAttributes::BRIGHT,
                    foreground: Colour::Palette(2),
                    ..GRID_DEFAULT_CELL
                };
                // When
                let rows = render(16, 1, |writer| map.draw(writer, &template));
                // Then
                assert_eq!(rows[0][0], GRID_DEFAULT_CELL, "an empty mask must not draw");
                for (cell, glyph) in rows[0][1..]
                    .iter()
                    .zip(*b"qqqxjmvxklwxutn")
                {
                    let mut expected = template;
                    expected.character = Utf8Char::from_byte(glyph);
                    expected
                        .attributes
                        .insert(CellAttributes::CHARSET);
                    assert_eq!(*cell, expected, "preview glyph {}", char::from(glyph));
                }
            }

            /// Given every reachable border mask, when rendered, then joins and one-sided lines keep their glyphs.
            #[test]
            fn every_border_mask_keeps_its_cell_type() {
                // Given
                let expected = [
                    BorderCellType::None,
                    BorderCellType::Horizontal,
                    BorderCellType::Horizontal,
                    BorderCellType::Horizontal,
                    BorderCellType::Vertical,
                    BorderCellType::UpLeft,
                    BorderCellType::UpRight,
                    BorderCellType::UpTee,
                    BorderCellType::Vertical,
                    BorderCellType::DownLeft,
                    BorderCellType::DownRight,
                    BorderCellType::DownTee,
                    BorderCellType::Vertical,
                    BorderCellType::LeftTee,
                    BorderCellType::RightTee,
                    BorderCellType::Cross,
                ];
                for (mask, expected) in expected
                    .into_iter()
                    .enumerate()
                {
                    // When / Then
                    assert_eq!(
                        window_panes_border_cell_type(PaneBorderSides::from_bits_truncate(mask as u8)),
                        expected,
                        "mask {mask:#x}"
                    );
                }
            }

            /// Given an existing border, when perpendicular clipped lines meet, then both directions survive.
            #[test]
            fn intersecting_lines_preserve_existing_border_bits() {
                // Given
                let mut map = BorderMap::new(Size {
                    width: 3,
                    height: 3,
                });
                map.cells[4] = PaneBorderSides::LEFT;

                // When
                map.mark_hline(-1, 4, 1);
                map.mark_vline(1, -1, 4);

                // Then
                assert_eq!(map.cells, [0, 8, 0, 2, 15, 1, 0, 4, 0].map(PaneBorderSides::from_bits_truncate));
            }

            /// Given a visible map, when empty or reversed lines are marked, then no cell changes.
            #[test]
            fn empty_and_reversed_lines_leave_the_map_unchanged() {
                // Given
                let mut map = BorderMap::new(Size {
                    width: 2,
                    height: 2,
                });
                map.cells
                    .fill(PaneBorderSides::LEFT | PaneBorderSides::RIGHT | PaneBorderSides::UP);

                // When
                map.mark_hline(1, 1, 0);
                map.mark_hline(1, 0, 0);
                map.mark_vline(0, 1, 1);
                map.mark_vline(0, 1, 0);

                // Then
                assert_eq!(map.cells, [7; 4].map(PaneBorderSides::from_bits_truncate));
            }
        }

        #[test]
        fn border_lines_clip_to_the_visible_map() {
            let mut map = BorderMap::new(Size {
                width: 3,
                height: 2,
            });
            map.mark_hline(-2, 5, 0);
            map.mark_vline(1, -1, 4);
            assert_eq!(map.cells, [2, 11, 1, 0, 4, 0].map(PaneBorderSides::from_bits_truncate));
        }

        #[test]
        fn single_cell_lines_keep_both_directions() {
            let mut map = BorderMap::new(Size {
                width: 1,
                height: 1,
            });
            map.mark_hline(0, 1, 0);
            map.mark_vline(0, 0, 1);
            assert_eq!(map.cells, [15].map(PaneBorderSides::from_bits_truncate));
        }

        #[test]
        fn lines_outside_the_map_do_not_write() {
            let mut map = BorderMap::new(Size {
                width: 2,
                height: 2,
            });
            map.mark_hline(0, 2, -1);
            map.mark_vline(2, 0, 2);
            assert_eq!(map.cells, [0; 4].map(PaneBorderSides::from_bits_truncate));
        }

        /// Given nested splits and floating siblings, both passes preserve joins before and after scaling.
        #[test]
        fn nested_layouts_keep_both_join_axes_at_scaled_sizes() {
            let mut tree = LayoutTree::default();
            let root = layout_tree::create(&mut tree, None);
            layout_tree::set_kind(&mut tree, root, LayoutCellKind::LAYOUT_TOPBOTTOM);
            tree.set_size(root, 7, 7, 0, 0);
            let upper = layout_tree::create(&mut tree, Some(root));
            layout_tree::set_kind(&mut tree, upper, LayoutCellKind::LAYOUT_LEFTRIGHT);
            tree.set_size(upper, 7, 3, 0, 0);
            layout_tree::append(&mut tree, root, upper);
            let floating = layout_tree::create(&mut tree, Some(root));
            tree.set_size(floating, 2, 2, 1, 1);
            tree.set_floating(floating, true);
            layout_tree::append(&mut tree, root, floating);
            let lower = layout_tree::create(&mut tree, Some(root));
            tree.set_size(lower, 7, 3, 0, 4);
            layout_tree::append(&mut tree, root, lower);

            let left = layout_tree::create(&mut tree, Some(upper));
            tree.set_size(left, 3, 3, 0, 0);
            layout_tree::append(&mut tree, upper, left);
            let right = layout_tree::create(&mut tree, Some(upper));
            layout_tree::set_kind(&mut tree, right, LayoutCellKind::LAYOUT_TOPBOTTOM);
            tree.set_size(right, 3, 3, 4, 0);
            layout_tree::append(&mut tree, upper, right);
            for y in [0, 2] {
                let leaf = layout_tree::create(&mut tree, Some(right));
                tree.set_size(leaf, 3, 1, 4, y);
                layout_tree::append(&mut tree, right, leaf);
            }
            let trailing_float = layout_tree::create(&mut tree, Some(upper));
            tree.set_size(trailing_float, 1, 1, 5, 1);
            tree.set_floating(trailing_float, true);
            layout_tree::append(&mut tree, upper, trailing_float);

            let source = Size {
                width: 7,
                height: 7,
            };
            let mut full = BorderMap::new(source);
            full.mark_borders_cell(&tree, root, source);
            full.mark_hline(0, 7, 0);
            full.mark_hline(0, 7, 6);
            full.mark_border_joins_cell(&tree, root, source);
            assert_eq!(
                full.cells,
                [
                    2, 3, 3, 11, 3, 3, 1, 0, 0, 0, 14, 3, 3, 1, 0, 0, 0, 12, 0, 0, 0, 2, 3, 3, 7, 3, 3, 1, 0, 0,
                    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 3, 3, 3, 3, 1,
                ]
                .map(PaneBorderSides::from_bits_truncate)
            );

            let mut scaled = BorderMap::new(Size {
                width: 3,
                height: 3,
            });
            scaled.mark_borders_cell(&tree, root, source);
            scaled.mark_hline(0, 3, 0);
            scaled.mark_hline(0, 3, 2);
            scaled.mark_border_joins_cell(&tree, root, source);
            assert_eq!(scaled.cells, [2, 15, 1, 2, 7, 1, 2, 3, 1].map(PaneBorderSides::from_bits_truncate));
        }
    }
}

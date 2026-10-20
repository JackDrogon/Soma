use super::scene::{RedrawLine, RedrawScene, RedrawSceneInit, RedrawSpan};
use crate::format::FormatTree;
use crate::format::pane_styles::PaneStyles;
use crate::format::{FormatFlags, FormatTag};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::geometry::{Point, Rect};
use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
use crate::mux::ModelRegistry;
use crate::mux::window::Panes;
use crate::platform::log::{LogBytes, log_get_level};
use crate::ui::UiBorrow;

use crate::emulator::screen::Screen;
use crate::emulator::screen::ScreenMode;
use crate::emulator::screen_output::CellStyle;
use crate::emulator::screen_write::BorderCellType;
use crate::emulator::screen_write::ScreenWriter;
use crate::emulator::screen_write::screen_write_stop_sync;
use crate::kernel::attributes::CellAttributes;
use crate::kernel::border::PaneBorderLines;
use crate::kernel::cell::Cell;
use crate::kernel::option_choices::BORDER_COLOUR_INDICATOR;
use crate::mux::window::{LayoutCellKind, Pane, Window};
use crate::mux::window::{PaneStatus, ScrollbarPosition};
use crate::text::utf8::Utf8Char;
use crate::tty::{TtyCode, TtyOutputCommand};

use crate::emulator::screen_write::drawing_screen::DrawingScreen;
use crate::ui::overlay::menu::menu_styles;
use crate::ui::pane::PaneUi;
use crate::ui::prompt::PromptDrawContext;
use crate::ui::redraw::WindowBorder;
use crate::ui::status::view::StatusView;

/// Geometry-only drawing payload replacing tmux's tagged `struct redraw_span_data` union.
/// Pane references are non-owning registry identities; styles and screen content are resolved at draw time.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum RedrawSpanContent {
    Pane(RedrawPaneCell),
    /// Visible cells beyond the window bounds, using the outside fill cell.
    Outside,
    /// Unoccupied cells within the window, using its inside fill cell.
    Empty,
    Status(RedrawStatusCell),
    Border(RedrawBorderCell),
    Scrollbar(RedrawScrollbarCell),
    Menu(RedrawMenuCell),
}
/// Menu-local source column and row for a span in the scene's single window menu.
/// Corresponds to `redraw_span_data.m`; the scene's window owns the menu.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawMenuCell {
    pub px: u32,
    pub py: u32,
}
/// Pane scrollbar source row, total visible height and side/overlay policy, from `redraw_span_data.sb`.
/// Production scrollbar spans carry a pane key; slider state and style are resolved when drawn.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawScrollbarCell {
    pub pane: Option<PaneKey>,
    pub y: u32,
    pub height: u32,
    pub left: bool,
    pub overlay: bool,
}
/// Pane status source-column offset and underlying border junction, from `redraw_span_data.st`.
/// Production status spans carry a pane key; offsets address its separately owned one-row status screen.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawStatusCell {
    pub pane: Option<PaneKey>,
    pub offset: u32,
    pub cell_type: BorderCellType,
}
/// Shared border adjacency, connection mask and style ownership, from `redraw_span_data.b`.
/// Multiple panes may contribute connections; arrow cells remain individual spans instead of merging.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct RedrawBorderCell {
    pub top_pane: Option<PaneKey>,
    pub bottom_pane: Option<PaneKey>,
    pub left_pane: Option<PaneKey>,
    pub right_pane: Option<PaneKey>,
    /// Explicit style owner for the split-colour two-pane indicator; otherwise chosen at draw time.
    pub style_pane: Option<PaneKey>,
    pub cell_type: BorderCellType,
    pub cell_mask: i32,
    pub top_lines: PaneBorderLines,
    pub bottom_lines: PaneBorderLines,
    pub left_lines: PaneBorderLines,
    pub right_lines: PaneBorderLines,
    pub is_arrow: bool,
}
/// Pane-local screen coordinates at a content span's start, from `redraw_span_data.p`.
/// Production pane spans carry a pane key; no screen content or pane lifetime is retained here.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawPaneCell {
    pub pane: Option<PaneKey>,
    pub px: u32,
    pub py: u32,
}
/// Stable bucket indices matching tmux's `enum redraw_span_type` and the scene's per-row drawing order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RedrawSpanKind {
    Pane,
    Outside,
    Empty,
    Status,
    Border,
    Scrollbar,
    Menu,
}

/// Borrowed scene draw state with current pane markers, status placement and lazy default border style.
/// Mirrors `struct redraw_draw_ctx`; model borrows are reacquired briefly and never span TTY output or formats.
#[derive(Copy, Clone)]
pub struct RedrawContext<'a> {
    ui: UiBorrow<'a>,
    client: ClientKey,
    scene: &'a RedrawScene,
    active_pane: Option<PaneKey>,
    marked_pane: Option<PaneKey>,
    status_lines: u32,
    pane_lines: PaneBorderLines,
    default_gc: Cell,
    status_top: bool,
    isolates: bool,
    default_set: bool,
}
/// Owned temporary row-major cell grid used to compose geometry before joining it into scene spans.
/// Mirrors `struct redraw_build_ctx`; later pane/menu marks overwrite earlier layers in build order.
struct RedrawBuildContext {
    viewport: SceneViewport,
    ind: i32,
    cells: Vec<RedrawSpanContent>,
}

/// Pane identity and geometry snapshot for scene construction, without retaining a model borrow.
/// Signed window-relative offsets permit floating panes to extend beyond the window.
#[derive(Clone, Copy)]
struct ScenePane {
    key: PaneKey,
    xoff: i32,
    yoff: i32,
    sx: u32,
    sy: u32,
}

/// Window geometry and stacking snapshot for one scene build, captured under a joint model/client borrow.
/// Pane keys retain no model objects; styles and visibility are still read at their original marking points.
struct SceneWindow {
    key: WindowKey,
    id: u32,
    generation: u64,
    viewport: SceneViewport,
    scrollbar_position: ScrollbarPosition,
    panes: Vec<PaneKey>,
    indicator_layout: Option<LayoutCellKind>,
}

/// Pass-local POD styles kept in the redraw's existing pane-list allocation, never in the cached scene.
struct PaneDrawStyle {
    key: PaneKey,
    colours: Option<(Cell, u32)>,
    border: Option<Cell>,
    status_refreshed: bool,
}

impl From<&Pane> for ScenePane {
    /// Captures a registered pane's key, signed position and visible content dimensions.
    fn from(pane: &Pane) -> Self {
        let position = pane.position();
        let size = pane.size();
        Self {
            key: pane.model_key(),
            xoff: position.x,
            yoff: position.y,
            sx: size.width,
            sy: size.height,
        }
    }
}

impl RedrawBorderCell {
    /// Initializes an unconnected border with no adjacent/style owners and default single-line policies.
    /// Border-reset portion of `redraw_mark_border_cell()`.
    fn empty() -> Self {
        Self {
            top_pane: None,
            bottom_pane: None,
            left_pane: None,
            right_pane: None,
            style_pane: None,
            cell_type: BorderCellType::None,
            cell_mask: 0,
            top_lines: PaneBorderLines::PANE_LINES_SINGLE,
            bottom_lines: PaneBorderLines::PANE_LINES_SINGLE,
            left_lines: PaneBorderLines::PANE_LINES_SINGLE,
            right_lines: PaneBorderLines::PANE_LINES_SINGLE,
            is_arrow: false,
        }
    }
    /// Tests adjacency on any side, independently of the explicit style owner.
    /// Port of `redraw_data_has_pane()` for border data.
    fn contains_pane(&self, pane: PaneKey) -> bool {
        let pane = Some(pane);
        self.top_pane == pane || self.bottom_pane == pane || self.left_pane == pane || self.right_pane == pane
    }

    /// Chooses explicit ownership, then an adjacent active pane, then top/bottom/left/right in order.
    /// Port of `redraw_get_pane_for_border_style()`; returns `None` for an unowned border.
    fn style_owner(&self, active: Option<PaneKey>) -> Option<PaneKey> {
        if self
            .style_pane
            .is_some()
        {
            return self.style_pane;
        }
        if let Some(active) = active
            && self.contains_pane(active)
        {
            return Some(active);
        }
        for pane in [self.top_pane, self.bottom_pane, self.left_pane, self.right_pane] {
            if pane.is_some() {
                return pane;
            }
        }
        None
    }

    /// Replaces an eligible border glyph with an ACS arrow toward an adjacent active pane.
    /// Port of `redraw_draw_border_arrow()`; no arrow flag or nonadjacent/missing active pane leaves it unchanged.
    fn apply_arrow(&self, active: Option<PaneKey>, cell: &mut Cell) {
        let Some(active) = active else { return };
        if !self.is_arrow {
            return;
        }
        let active = Some(active);
        let character = if self.left_pane == active {
            b','
        } else if self.right_pane == active {
            b'+'
        } else if self.top_pane == active {
            b'-'
        } else if self.bottom_pane == active {
            b'.'
        } else {
            return;
        };
        cell.character = Utf8Char::from_byte(character);
        cell.attributes
            .insert(CellAttributes::CHARSET);
    }
}

/// Inclusive horizontal scrollbar extent in signed window coordinates, including its reserved padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollbarExtent {
    start: i32,
    end: i32,
}

impl ScrollbarExtent {
    /// Places positive-width scrollbar space inside an overlay pane or outside a reserved-space pane.
    /// Geometry portion of `redraw_mark_pane_scrollbar()`; `end` is inclusive.
    fn new(pane_x: i32, pane_width: u32, width: i32, left: bool, overlay: bool) -> Self {
        let start = match (left, overlay) {
            (true, true) => pane_x,
            (false, true) => pane_x + pane_width as i32 - width,
            (true, false) => pane_x - width,
            (false, false) => pane_x + pane_width as i32,
        };
        Self {
            start,
            end: start + width - 1,
        }
    }
}

/// Union of tmux's four `REDRAW_BORDER_*` connections used to select a border junction glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BorderMask(i32);

impl BorderMask {
    /// Maps connection combinations to the upstream junction table; unrecognized masks have no border glyph.
    /// Port of `redraw_get_cell_type()`.
    fn cell_type(self) -> BorderCellType {
        match self.0 {
            15 => BorderCellType::Cross,
            7 => BorderCellType::UpTee,
            11 => BorderCellType::DownTee,
            3 | REDRAW_BORDER_L | REDRAW_BORDER_R => BorderCellType::Horizontal,
            13 => BorderCellType::LeftTee,
            5 => BorderCellType::UpLeft,
            9 => BorderCellType::DownLeft,
            14 => BorderCellType::RightTee,
            6 => BorderCellType::UpRight,
            10 => BorderCellType::DownRight,
            12 | REDRAW_BORDER_U | REDRAW_BORDER_D => BorderCellType::Vertical,
            _ => BorderCellType::None,
        }
    }
}

/// Window bounds plus the scene's visible offset and extent, excluding the client status area.
/// Geometry from `struct redraw_build_ctx`; window-edge coordinates may represent tiled border cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneViewport {
    window_width: u32,
    window_height: u32,
    ox: u32,
    oy: u32,
    sx: u32,
    sy: u32,
}

impl SceneViewport {
    /// Translates a window position into visible scene coordinates, or `None` when clipped on either axis.
    /// Port of `redraw_window_to_scene()`.
    fn position(self, wx: i32, wy: i32) -> Option<(u32, u32)> {
        let x = redraw_visible_axis(wx, self.window_width, self.ox, self.sx)?;
        let y = redraw_visible_axis(wy, self.window_height, self.oy, self.sy)?;
        Some((x, y))
    }

    /// Translates pane-local coordinates, additionally clipping floating content at crossed window edges.
    /// Port of `redraw_pane_to_scene()`; returns `None` for clipped window or viewport positions.
    fn pane_position(self, pane: &ScenePane, floating: bool, px: i32, py: i32) -> Option<(u32, u32)> {
        let wx = pane.xoff + px;
        let wy = pane.yoff + py;
        if floating {
            let left = pane.xoff - 1;
            let right = pane.xoff + pane.sx as i32;
            let top = pane.yoff - 1;
            let bottom = pane.yoff + pane.sy as i32;
            if (left < 0 && wx < 0)
                || (right > self.window_width as i32 && wx >= self.window_width as i32)
                || (top < 0 && wy < 0)
                || (bottom > self.window_height as i32 && wy >= self.window_height as i32)
            {
                return None;
            }
        }
        self.position(wx, wy)
    }
}

/// Resolves the shared split orientation for exactly two nonfloating layout panes.
/// Port of `redraw_check_two_pane_colours()`; missing parents or other pane counts return `None`.
fn border_indicator_layout(window: &Window, registry: &ModelRegistry) -> Option<LayoutCellKind> {
    let mut count = 0;
    let mut kind = None;
    for key in window.panes() {
        let pane = registry
            .pane(*key)
            .expect("window pane disappeared during scene build");
        let Some(cell) = pane.layout_cell() else { continue };
        if window
            .layout()
            .is_floating(cell)
        {
            continue;
        }
        count += 1;
        let parent = window
            .layout()
            .parent(cell)?;
        if count > 2 {
            return None;
        }
        kind = Some(
            window
                .layout()
                .kind(parent),
        );
    }
    if count == 2 { kind } else { None }
}
pub const PANE_BORDER_ARROWS: i32 = 2;
pub const PANE_BORDER_BOTH: i32 = 3;
use crate::mux::window::WINDOW_PANE_NO_MODE;

pub const REDRAW_SPAN_TYPES: usize = 7;
pub const REDRAW_BORDER_L: i32 = 1;
pub const REDRAW_BORDER_R: i32 = 2;
pub const REDRAW_BORDER_U: i32 = 4;
pub const REDRAW_BORDER_D: i32 = 8;
bitflags::bitflags! {
    /// Requested redraw layers corresponding to tmux's `REDRAW_*` operations.
    /// `ALL` is the distinct full-redraw marker, not merely the union of named visible layers.
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct DrawFlags: u32 {
        const PANE = 0x1;
        const OUTSIDE = 0x2;
        const EMPTY = 0x4;
        const BORDER = 0x8;
        const PANE_STATUS = 0x10;
        const SCROLLBAR = 0x20;
        const STATUS = 0x40;
        const MENU = 0x80;
        // The full-redraw marker must remain distinct from the union of visible buckets.
        const ALL = 0x7fffffff;
    }
}
pub const REDRAW_START_ISOLATE: &[u8] = b"\xe2\x81\xa6";
pub const REDRAW_END_ISOLATE: &[u8] = b"\xe2\x81\xa9";
impl DrawFlags {
    /// Formats the draw stages in the fixed debug-log order.
    fn log_labels(self) -> Vec<u8> {
        let mut message = Vec::new();
        for (flag, label) in [
            (Self::STATUS, b"status".as_slice()),
            (Self::PANE, b"pane"),
            (Self::BORDER, b"border"),
            (Self::PANE_STATUS, b"pane-status"),
            (Self::SCROLLBAR, b"scrollbar"),
            (Self::MENU, b"menu"),
            (Self::ALL, b"all"),
        ] {
            if !self.contains(flag) {
                continue;
            }
            if !message.is_empty() {
                message.push(b' ');
            }
            message.extend_from_slice(label);
        }
        message
    }
}
/// Expands viewport dimensions to cover the terminal's window area, retaining its existing offset.
/// Port of `redraw_get_window_offset()`; status-height subtraction keeps upstream unsigned wrapping.
fn redraw_get_window_offset(mut view: Rect, width: u32, height: u32, status_lines: u32) -> Rect {
    // A terminal size reply may be shorter than the configured status area.
    let available_height = height.wrapping_sub(status_lines);
    view.size
        .width = view
        .size
        .width
        .max(width);
    view.size
        .height = view
        .size
        .height
        .max(available_height);
    view
}
impl RedrawBuildContext {
    /// Allocates an empty visible grid, marking cells beyond window bounds as outside fill.
    /// Initialization portion of `redraw_build_cells()`; an overflowing cell count is fatal.
    fn new(viewport: SceneViewport, ind: i32) -> Self {
        let Some(count) = (viewport.sx as usize).checked_mul(viewport.sy as usize) else {
            crate::fatalx!("redraw_build_cells: too many cells");
        };
        let mut context = Self {
            viewport,
            ind,
            cells: vec![RedrawSpanContent::Empty; count],
        };
        for y in 0..viewport.sy {
            for x in 0..viewport.sx {
                if viewport.ox + x >= viewport.window_width || viewport.oy + y >= viewport.window_height {
                    *context.cell_mut(x, y) = RedrawSpanContent::Outside;
                }
            }
        }
        context
    }

    /// Addresses one row-major scene cell; coordinates must be inside the allocated viewport.
    /// Port of `redraw_get_build_cell()`.
    fn cell_mut(&mut self, x: u32, y: u32) -> &mut RedrawSpanContent {
        &mut self.cells[y as usize
            * self
                .viewport
                .sx as usize
            + x as usize]
    }

    /// Overwrites visible pane-interior cells with source coordinates, clipping floating content as needed.
    /// Port of `redraw_mark_pane_inside()`; caller order establishes pane stacking.
    fn mark_pane_inside(&mut self, pane: &ScenePane, floating: bool) {
        let key = Some(pane.key);
        for py in 0..pane.sy {
            for px in 0..pane.sx {
                if let Some((x, y)) = self
                    .viewport
                    .pane_position(pane, floating, px as i32, py as i32)
                {
                    *self.cell_mut(x, y) = RedrawSpanContent::Pane(RedrawPaneCell {
                        pane: key,
                        px,
                        py,
                    });
                }
            }
        }
    }

    /// Marks visible scrollbar/padding cells after pane content and borders, with their pane-relative row.
    /// Port of `redraw_mark_pane_scrollbar()`; zero width does nothing.
    fn mark_scrollbar(&mut self, pane: &ScenePane, width: i32, left: bool, overlay: bool) {
        if width == 0 {
            return;
        }
        let extent = ScrollbarExtent::new(pane.xoff, pane.sx, width, left, overlay);
        let key = Some(pane.key);
        for row in 0..pane.sy {
            for wx in extent.start..=extent.end {
                if let Some((x, y)) = self
                    .viewport
                    .position(wx, pane.yoff + row as i32)
                {
                    *self.cell_mut(x, y) = RedrawSpanContent::Scrollbar(RedrawScrollbarCell {
                        pane: key,
                        y: row,
                        height: pane.sy,
                        left,
                        overlay,
                    });
                }
            }
        }
    }

    /// Adds border adjacency and ORs connections at one visible window position.
    /// Port of `redraw_mark_border_cell()`; tiled borders only replace empty/outside cells, while unrelated
    /// floating borders replace lower layers. Invisible positions are ignored and junctions are recomputed.
    fn mark_border_cell(
        &mut self,
        position: Point<i32>,
        pane: &ScenePane,
        [top_owner, bottom_owner]: [bool; 2],
        mask: i32,
        lines: PaneBorderLines,
        floating: bool,
    ) {
        let Point {
            x: wx,
            y: wy,
        } = position;
        let Some((x, y)) = self
            .viewport
            .position(wx, wy)
        else {
            return;
        };
        let key = pane.key;
        let cell = self.cell_mut(x, y);
        let reset = match cell {
            RedrawSpanContent::Border(border) => floating && !border.contains_pane(key),
            RedrawSpanContent::Empty | RedrawSpanContent::Outside => true,
            _ if floating => true,
            _ => return,
        };
        if reset {
            *cell = RedrawSpanContent::Border(RedrawBorderCell::empty());
        }
        let RedrawSpanContent::Border(border) = cell else {
            unreachable!()
        };
        if top_owner {
            border.top_pane = Some(key);
            border.top_lines = lines;
        }
        if bottom_owner {
            border.bottom_pane = Some(key);
            border.bottom_lines = lines;
        }
        if mask & (REDRAW_BORDER_U | REDRAW_BORDER_D) != 0 {
            if wx < pane.xoff {
                border.right_pane = Some(key);
                border.right_lines = lines;
            } else if wx >= pane.xoff + pane.sx as i32 {
                border.left_pane = Some(key);
                border.left_lines = lines;
            }
        }
        border.cell_mask |= mask;
        border.cell_type = BorderMask(border.cell_mask).cell_type();
    }

    /// Converts the pane's status-bearing horizontal border cells into status-source offsets.
    /// Port of `redraw_mark_border_status()`; disabled status, clipping and nonborder cells are left unchanged.
    fn mark_border_status(&mut self, pane: &ScenePane, status: PaneStatus, right: i32, top: i32, bottom: i32) {
        if status == PaneStatus::Off {
            return;
        }
        let wy = if status == PaneStatus::Top { top } else { bottom };
        let start = pane.xoff + 2;
        for wx in start..right {
            let Some((x, y)) = self
                .viewport
                .position(wx, wy)
            else {
                continue;
            };
            let cell = self.cell_mut(x, y);
            if let RedrawSpanContent::Border(border) = cell {
                *cell = RedrawSpanContent::Status(RedrawStatusCell {
                    pane: Some(pane.key),
                    offset: (wx - start) as u32,
                    cell_type: border.cell_type,
                });
            }
        }
    }

    /// Marks eligible one-cell arrow sites on remaining border cells when arrow indicators are enabled.
    /// Port of `redraw_mark_border_arrows()`; status cells and clipped sites are not replaced.
    fn mark_border_arrows(&mut self, pane: &ScenePane, left: i32, right: i32, top: i32, bottom: i32) {
        if !matches!(self.ind, PANE_BORDER_ARROWS | PANE_BORDER_BOTH) {
            return;
        }
        let wx = pane.xoff + 1;
        let wy = pane.yoff + 1;
        let positions = [
            (wx, top, wx >= left && wx <= right),
            (wx, bottom, wx >= left && wx <= right),
            (left, wy, wy >= top && wy <= bottom),
            (right, wy, wy >= top && wy <= bottom),
        ];
        for (wx, wy, eligible) in positions {
            if !eligible {
                continue;
            }
            if let Some((x, y)) = self
                .viewport
                .position(wx, wy)
                && let RedrawSpanContent::Border(border) = self.cell_mut(x, y)
            {
                border.is_arrow = true;
            }
        }
    }

    /// Marks horizontal then vertical pane borders, followed by status offsets and arrow eligibility.
    /// Port of `redraw_mark_pane_borders()`; accounts for reserved scrollbar space, tiled status ownership,
    /// and floating edge clipping. Borderless floating panes contribute no border cells.
    fn mark_pane_borders(
        &mut self,
        pane: &ScenePane,
        lines: PaneBorderLines,
        status: PaneStatus,
        floating: bool,
        scrollbar_width: i32,
        scrollbar_left: bool,
    ) {
        // Step 1: resolve visible edge ownership before clipping floating borders to the window.
        if floating && lines == PaneBorderLines::PANE_LINES_NONE {
            return;
        }
        let mut left = pane.xoff - 1;
        let mut right = pane.xoff + pane.sx as i32;
        if scrollbar_left {
            left -= scrollbar_width;
        } else {
            right += scrollbar_width;
        }
        let mut top = pane.yoff - 1;
        let mut bottom = pane.yoff + pane.sy as i32;
        let mark_left = left >= 0;
        let mut mark_top = top >= 0;
        let mark_right;
        let mut mark_bottom;
        if floating {
            mark_right = right
                < self
                    .viewport
                    .window_width as i32;
            mark_bottom = bottom
                < self
                    .viewport
                    .window_height as i32;
            left = left.max(0);
            right = right.min(
                self.viewport
                    .window_width as i32
                    - 1,
            );
            top = top.max(0);
            bottom = bottom.min(
                self.viewport
                    .window_height as i32
                    - 1,
            );
        } else {
            mark_right = right
                <= self
                    .viewport
                    .window_width as i32;
            mark_bottom = bottom
                <= self
                    .viewport
                    .window_height as i32;
            if status == PaneStatus::Top
                && bottom
                    < self
                        .viewport
                        .window_height as i32
            {
                mark_bottom = false;
            } else if status == PaneStatus::Bottom {
                mark_top = false;
            }
        }
        // Step 2: mark horizontal then vertical connections so shared junctions retain both masks.
        self.mark_border_edges(
            pane,
            lines,
            floating,
            [left, right, top, bottom],
            [mark_left, mark_right, mark_top, mark_bottom],
        );
        // Step 3: status ownership and arrows refine the completed border, never pane content.
        self.mark_border_status(pane, status, right, top, bottom);
        self.mark_border_arrows(pane, left, right, top, bottom);
    }

    /// Edge-marking phase of `redraw_mark_pane_borders()` after clipping and status ownership decisions.
    /// Bounds and enable bits are ordered left/right/top/bottom; horizontal edges precede vertical ones.
    fn mark_border_edges(
        &mut self,
        pane: &ScenePane,
        lines: PaneBorderLines,
        floating: bool,
        [left, right, top, bottom]: [i32; 4],
        [mark_left, mark_right, mark_top, mark_bottom]: [bool; 4],
    ) {
        for (wy, marked, top_owner, bottom_owner) in
            [(top, mark_top, false, true), (bottom, mark_bottom, true, false)]
        {
            if !marked {
                continue;
            }
            for wx in left..=right {
                let mask =
                    if wx > left { REDRAW_BORDER_L } else { 0 } | if wx < right { REDRAW_BORDER_R } else { 0 };
                self.mark_border_cell(
                    Point {
                        x: wx,
                        y: wy,
                    },
                    pane,
                    [top_owner, bottom_owner],
                    mask,
                    lines,
                    floating,
                );
            }
        }
        for (wx, marked) in [(left, mark_left), (right, mark_right)] {
            if !marked {
                continue;
            }
            for wy in top..=bottom {
                let mask =
                    if wy > top { REDRAW_BORDER_U } else { 0 } | if wy < bottom { REDRAW_BORDER_D } else { 0 };
                self.mark_border_cell(
                    Point {
                        x: wx,
                        y: wy,
                    },
                    pane,
                    [false, false],
                    mask,
                    lines,
                    floating,
                );
            }
        }
    }

    /// Assigns opposite halves of a two-pane dividing border to their style owners.
    /// Port of `redraw_mark_two_pane_colours()`; absent split orientation or disabled colour indicators does nothing.
    fn mark_two_pane_colours(&mut self, kind: Option<LayoutCellKind>) {
        if !matches!(self.ind, BORDER_COLOUR_INDICATOR | PANE_BORDER_BOTH) {
            return;
        }
        let Some(kind) = kind else {
            return;
        };
        for y in 0..self
            .viewport
            .sy
        {
            for x in 0..self
                .viewport
                .sx
            {
                let wx = self
                    .viewport
                    .ox
                    + x;
                let wy = self
                    .viewport
                    .oy
                    + y;
                let width = self
                    .viewport
                    .window_width;
                let height = self
                    .viewport
                    .window_height;
                let RedrawSpanContent::Border(border) = self.cell_mut(x, y) else {
                    continue;
                };
                if kind == LayoutCellKind::LAYOUT_LEFTRIGHT
                    && border
                        .left_pane
                        .is_some()
                    && border
                        .right_pane
                        .is_some()
                {
                    border.style_pane = if wy <= height / 2 {
                        border.left_pane
                    } else {
                        border.right_pane
                    };
                } else if kind == LayoutCellKind::LAYOUT_TOPBOTTOM
                    && border
                        .top_pane
                        .is_some()
                    && border
                        .bottom_pane
                        .is_some()
                {
                    border.style_pane = if wx <= width / 2 {
                        border.top_pane
                    } else {
                        border.bottom_pane
                    };
                }
            }
        }
    }

    /// Overwrites visible window-menu cells last, recording menu-local source coordinates.
    /// Port of `redraw_mark_menu()`; positions outside the viewport are ignored.
    fn mark_menu(&mut self, mx: u32, my: u32, width: u32, height: u32) {
        for py in 0..height {
            for px in 0..width {
                if let Some((x, y)) = self
                    .viewport
                    .position((mx + px) as i32, (my + py) as i32)
                {
                    *self.cell_mut(x, y) = RedrawSpanContent::Menu(RedrawMenuCell {
                        px,
                        py,
                    });
                }
            }
        }
    }

    /// Span-coalescing phase of `redraw_make_scene()` over the fully composed row-major build grid.
    /// Appends one row per viewport row; compatible neighbours join only within their stable type bucket.
    ///
    /// # Panics
    /// The cell buffer must contain the complete viewport allocated by `new()`.
    fn join_scene_rows(&self, rows: &mut Vec<RedrawLine>) {
        let SceneViewport {
            sx,
            sy,
            ..
        } = self.viewport;
        for y in 0..sy {
            let mut line = RedrawLine::default();
            let start = y as usize * sx as usize;
            let cells = &self.cells[start..start + sx as usize];
            let mut x = 0;
            while x < sx {
                let x0 = x;
                x += 1;
                while x < sx && cells[x as usize - 1].joins(cells[x as usize]) {
                    x += 1;
                }
                let data = cells[x0 as usize];
                line.spans[data.kind() as usize].push(RedrawSpan {
                    x: x0,
                    width: x - x0,
                    data,
                });
            }
            rows.push(line);
        }
    }
}

impl RedrawSpanContent {
    /// Selects the stable per-line bucket for this tagged payload.
    fn kind(self) -> RedrawSpanKind {
        match self {
            Self::Pane(_) => RedrawSpanKind::Pane,
            Self::Outside => RedrawSpanKind::Outside,
            Self::Empty => RedrawSpanKind::Empty,
            Self::Status(_) => RedrawSpanKind::Status,
            Self::Border(_) => RedrawSpanKind::Border,
            Self::Scrollbar(_) => RedrawSpanKind::Scrollbar,
            Self::Menu(_) => RedrawSpanKind::Menu,
        }
    }

    /// Tests whether the next horizontal cell can continue this run without losing source/owner information.
    /// Port of `redraw_compare_data()`; source coordinates must advance, and arrow borders never join.
    fn joins(self, next: Self) -> bool {
        match (self, next) {
            (Self::Pane(left), Self::Pane(right)) => {
                left.pane == right.pane && left.py == right.py && left.px + 1 == right.px
            }
            (Self::Border(left), Self::Border(right)) => left == right && !left.is_arrow,
            (Self::Status(left), Self::Status(right)) => {
                left.pane == right.pane && left.offset + 1 == right.offset && left.cell_type == right.cell_type
            }
            (Self::Scrollbar(left), Self::Scrollbar(right)) => left == right,
            // A scene belongs to one window, which has at most one menu.
            (Self::Menu(left), Self::Menu(right)) => left.py == right.py && left.px + 1 == right.px,
            (Self::Outside, Self::Outside) | (Self::Empty, Self::Empty) => true,
            _ => false,
        }
    }
}

/// Clips a window coordinate to one scene axis, permitting the window-edge coordinate for tiled borders.
/// Returns `None` for negative, beyond-window or outside-viewport positions; otherwise returns a scene offset.
fn redraw_visible_axis(window_position: i32, window_size: u32, view_offset: u32, view_size: u32) -> Option<u32> {
    if window_position < 0 {
        return None;
    }
    let position = window_position as u32;
    if position > window_size || position < view_offset {
        return None;
    }
    let visible_position = position - view_offset;
    (visible_position < view_size).then_some(visible_position)
}

impl<'a> RedrawContext<'a> {
    /// Captures current active/marked panes, status placement and terminal bidi capability for this scene.
    /// Port of `redraw_set_draw_context()`; requires a registered client with session/current window owners.
    fn new(ui: UiBorrow<'a>, scene: &'a RedrawScene) -> Self {
        let client_key = scene.client();
        let (session_key, winlink_key, active_pane, isolates) = ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(client_key)
                    .expect("redraw client");
                let session_key = client
                    .session_key()
                    .expect("redraw client session");
                let session = models
                    .session(session_key)
                    .expect("redraw session");
                let winlink_key = session.current_key();
                let winlink = models
                    .winlink(winlink_key.expect("redraw current winlink"))
                    .expect("redraw winlink");
                let window = models
                    .window_storage(
                        winlink
                            .window_key()
                            .expect("redraw window key"),
                    )
                    .expect("redraw window");
                let isolates = client
                    .flags()
                    .contains(ClientFlags::UTF8)
                    && client
                        .tty()
                        .term()
                        .has(TtyCode::TTYC_BIDI);
                (session_key, winlink_key, window.active_key(), isolates)
            });
        let mux = ui
            .mux()
            .mux();
        let marked = mux.marked();
        let marked_pane = if mux.is_marked(Some(session_key), winlink_key, marked.pane_key()) {
            marked.pane_key()
        } else {
            None
        };
        let status_top = ui
            .formats()
            .options(crate::config::options::OptionOwner::Session(session_key))
            .number(b"status-position")
            == 0;
        let status_lines = StatusView::new(ui).line_size(client_key);
        Self {
            ui,
            client: client_key,
            scene,
            active_pane,
            marked_pane,
            status_lines,
            pane_lines: PaneBorderLines::PANE_LINES_SINGLE,
            default_gc: Cell::ZEROED,
            status_top,
            isolates,
            default_set: false,
        }
    }

    /// Offsets a scene row past top status lines; bottom status leaves window rows unchanged.
    fn terminal_row(&self, row: u32) -> u32 {
        if self.status_top { self.status_lines + row } else { row }
    }

    /// Copies styles for the requested scene content before any span loop; no owner borrow crosses expansion.
    fn prepare_pane_styles(&self, styles: &mut [PaneDrawStyle], flags: DrawFlags, target: Option<PaneKey>) {
        for style in styles {
            if target.is_some_and(|target| target != style.key) {
                continue;
            }
            let mut needs_colours = false;
            let mut needs_border = false;
            for line in self
                .scene
                .lines()
            {
                needs_colours |= flags.contains(DrawFlags::PANE)
                    && line.spans[RedrawSpanKind::Pane as usize].iter().any(|span| {
                        matches!(span.data, RedrawSpanContent::Pane(data) if data.pane == Some(style.key))
                    });
                needs_colours |= flags.contains(DrawFlags::SCROLLBAR)
                    && line.spans[RedrawSpanKind::Scrollbar as usize].iter().any(|span| {
                        matches!(span.data, RedrawSpanContent::Scrollbar(data) if data.pane == Some(style.key))
                    });
                needs_border |= target.is_none()
                    && flags.contains(DrawFlags::BORDER)
                    && line.spans[RedrawSpanKind::Border as usize]
                        .iter()
                        .any(|span| {
                            matches!(span.data, RedrawSpanContent::Border(data)
                            if data.style_owner(self.active_pane) == Some(style.key))
                        });
            }
            if needs_colours {
                style.colours = Some(
                    PaneStyles::new(
                        self.ui
                            .formats(),
                        style.key,
                    )
                    .colours(),
                );
            }
            if needs_border {
                style.border = Some(WindowBorder::new(self.ui).pane_border_style(style.key, self.client));
            }
        }
    }

    /// Captures a pane source row and palette/hyperlinks, then sends its clipped run to the client TTY.
    /// Port of `redraw_draw_pane_span()`; the pane key must resolve and `x` addresses a subrange of the span.
    fn draw_pane_span(
        &self,
        span: &RedrawSpan,
        data: RedrawPaneCell,
        x: u32,
        y: u32,
        width: u32,
        colours: (Cell, u32),
    ) {
        let key = data
            .pane
            .expect("pane span key");
        let (defaults, dim) = colours;
        let screens = self
            .ui
            .mux()
            .screens();
        let (screen, palette, hyperlinks) = screens
            .with_pane(key, |pane| {
                self.ui
                    .with_pane_uis(|uis| {
                        let capture = |screen: &Screen| {
                            (
                                DrawingScreen::capture(screen, data.py, data.py),
                                pane.colour_palette()
                                    .clone(),
                                screen
                                    .hyperlinks()
                                    .cloned(),
                            )
                        };
                        match uis
                            .get(key)
                            .and_then(PaneUi::visible_mode)
                        {
                            Some(mode) => mode.with_screen(capture),
                            None => capture(pane.base()),
                        }
                    })
            })
            .expect("pane span screens are registered");
        let style = CellStyle::new(&defaults, Some(&palette), dim, hyperlinks.as_ref());
        let px = data.px + (x - span.x);
        self.ui
            .clients()
            .output()
            .send(
                self.client,
                TtyOutputCommand::DrawLine {
                    screen: &screen,
                    source: Point {
                        x: px,
                        y: data.py,
                    },
                    count: width,
                    destination: Point {
                        x,
                        y,
                    },
                    style: Some(style),
                },
            );
    }

    /// Lazily expands and caches this draw context's window-default border style and line policy.
    /// Port of `redraw_get_default_border_style()`; requires the scene window and permits format reentry on a miss.
    fn default_border_style(&mut self) -> (Cell, PaneBorderLines) {
        if !self.default_set {
            let owner = crate::config::options::OptionOwner::Window(
                self.scene
                    .window()
                    .expect("redraw missing window"),
            );
            let mut formats = FormatTree::new_for_keys(
                self.ui
                    .formats(),
                crate::format::FormatContext::Jobs,
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            formats.defaults_by_key(Some(self.client), None, None, None);
            let links = formats.style_links();
            let style = self
                .ui
                .formats()
                .options(owner)
                .style(b"pane-border-style", links, |text| formats.expand(&text));
            self.default_gc = style
                .unwrap_or_default()
                .cell;
            self.pane_lines = PaneBorderLines::from_option(
                self.ui
                    .formats()
                    .options(owner)
                    .number(b"pane-border-lines"),
            );
            self.default_set = true;
        }
        (self.default_gc, self.pane_lines)
    }

    /// Sends a border or inside/outside fill run with resolved ownership, marked-pane reversal and arrows.
    /// Port of `redraw_draw_border_span()`; style expansion precedes TTY writes, and vertical bidi borders
    /// emit end-isolate before their cells and start-isolate afterward when the terminal supports it.
    fn draw_border_span(&mut self, span: &RedrawSpan, x: u32, y: u32, width: u32, styles: &[PaneDrawStyle]) {
        // Step 1: resolve style ownership and glyph before any terminal output can re-enter.
        let border = match span.data {
            RedrawSpanContent::Border(border) => Some(border),
            _ => None,
        };
        let owner = border.and_then(|border| border.style_owner(self.active_pane));
        let cell_type = match border {
            Some(border) => border.cell_type,
            None => BorderCellType::None,
        };
        let mut cell;
        if let Some(owner) = owner {
            cell = styles
                .iter()
                .find(|style| style.key == owner)
                .and_then(|style| style.border)
                .expect("border style prepared for this pass");
            let lines = Panes::new(
                self.ui
                    .mux(),
            )
            .pane_border_lines(owner);
            let index = if lines == PaneBorderLines::PANE_LINES_NUMBER && cell_type != BorderCellType::None {
                self.border_pane_index(owner)
            } else {
                None
            };
            cell_type.set_pane_cell(lines, index, &mut cell);
        } else {
            let (default, mut lines) = self.default_border_style();
            cell = default;
            match span.data {
                RedrawSpanContent::Outside => {
                    cell.apply_fill(
                        &self
                            .scene
                            .outside_cell(),
                    );
                }
                RedrawSpanContent::Empty => {
                    cell.apply_fill(
                        &self
                            .scene
                            .inside_cell(),
                    );
                }
                _ => {
                    if border.is_none() {
                        lines = PaneBorderLines::PANE_LINES_SINGLE;
                    }
                    cell_type.set_pane_cell(lines, None, &mut cell);
                }
            }
        }
        // Step 2: marked reversal and active arrows modify the resolved cell, not its style cache.
        if let Some(border) = border {
            if self
                .marked_pane
                .is_some_and(|pane| border.contains_pane(pane))
            {
                cell.attributes
                    .toggle(CellAttributes::REVERSE);
            }
            border.apply_arrow(self.active_pane, &mut cell);
        }
        // Step 3: preserve cursor, bidi-isolate and cell emission order for the entire run.
        let isolates = cell_type == BorderCellType::Vertical && self.isolates;
        let output = self
            .ui
            .clients()
            .output();
        output.send(self.client, TtyOutputCommand::Cursor(x, y));
        if isolates {
            output.send(self.client, TtyOutputCommand::Bytes(REDRAW_END_ISOLATE));
        }
        for _ in 0..width {
            output.send(self.client, TtyOutputCommand::Cell(&cell, CellStyle::default()));
        }
        if isolates {
            output.send(self.client, TtyOutputCommand::Bytes(REDRAW_START_ISOLATE));
        }
    }

    /// Resolves the numbered-border index at draw time, after style selection has finished.
    /// Numbering phase of `redraw_draw_border_span()`; the configured base is window-owned.
    ///
    /// # Panics
    /// Requires a registered pane linked to a registered window.
    fn border_pane_index(&self, owner: PaneKey) -> Option<u32> {
        let window_key = self
            .ui
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(owner)
                    .expect("border pane")
                    .window_key()
                    .expect("border pane missing window")
            });
        let base = self
            .ui
            .formats()
            .options(crate::config::options::OptionOwner::Window(window_key))
            .number(b"pane-base-index") as u32;
        self.ui
            .mux()
            .with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .expect("border window")
                    .pane_index(owner, base)
            })
    }

    /// Sends a clipped source run from the pane-owned status screen, preserving its hyperlinks.
    /// Port of `redraw_draw_status_span()`; requires a pane key and skips offsets beyond the status width.
    fn draw_status_span(&self, span: &RedrawSpan, data: RedrawStatusCell, x: u32, y: u32, width: u32) {
        let screens = self
            .ui
            .mux()
            .screens();
        let (screen, screen_width, hyperlinks) = screens
            .with_pane(
                data.pane
                    .expect("status pane key"),
                |pane| {
                    let status_screen = pane.status_screen();
                    let width = status_screen
                        .grid()
                        .width();
                    (
                        DrawingScreen::capture(status_screen, 0, 0),
                        width,
                        status_screen
                            .hyperlinks()
                            .cloned(),
                    )
                },
            )
            .expect("status pane screens are registered");
        let px = data.offset + (x - span.x);
        if px >= screen_width {
            return;
        }
        self.ui
            .clients()
            .output()
            .send(
                self.client,
                TtyOutputCommand::DrawLine {
                    screen: &screen,
                    source: Point {
                        x: px,
                        y: 0,
                    },
                    count: width.min(screen_width - px),
                    destination: Point {
                        x,
                        y,
                    },
                    style: Some(CellStyle::default().with_hyperlinks(hyperlinks.as_ref())),
                },
            );
    }

    /// Computes and stores slider geometry, then sends track, inverted slider and pane-coloured padding cells.
    /// Port of `redraw_draw_scrollbar_span()`; missing mode state or zero total height skips output.
    /// Requires the span's pane to remain registered; live history and copy mode use distinct offset rules.
    fn draw_scrollbar_span(
        &self,
        span: &RedrawSpan,
        data: RedrawScrollbarCell,
        x: u32,
        y: u32,
        width: u32,
        pad_cell: Cell,
    ) {
        // Step 1: resolve live history/copy-mode extent before borrowing scrollbar style or emitting cells.
        let Some(slider) = self.scrollbar_slider(data) else {
            return;
        };
        // Step 2: publish hit-test geometry before output; padding retains the pane's default colours.
        let (cell, scrollbar_width, pad) = self
            .ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(
                        data.pane
                            .expect("scrollbar pane key"),
                    )
                    .expect("scrollbar pane");
                let style = pane.scrollbar_style();
                (style.cell, style.scrollbar_width() as u32, style.scrollbar_pad() as u32)
            });
        self.ui
            .with_pane_ui_mut(
                data.pane
                    .expect("scrollbar pane key"),
                |ui| {
                    ui.set_scrollbar_slider(slider.y, slider.height);
                },
            );
        let mut slider_cell = cell;
        slider_cell.foreground = cell.background;
        slider_cell.background = cell.foreground;
        let offset = x - span.x;
        // Step 3: emit the clipped run in column order, choosing padding before slider/track cells.
        self.ui
            .clients()
            .output()
            .send(self.client, TtyOutputCommand::Cursor(x, y));
        for column in 0..width {
            let in_pad = if data.left {
                offset + column >= scrollbar_width && offset + column < scrollbar_width + pad
            } else {
                offset + column < pad
            };
            let chosen = if in_pad {
                &pad_cell
            } else if data.y >= slider.y && data.y < slider.y + slider.height {
                &slider_cell
            } else {
                &cell
            };
            self.ui
                .clients()
                .output()
                .send(self.client, TtyOutputCommand::Cell(chosen, CellStyle::default()));
        }
    }

    /// Extent-resolution phase of `redraw_draw_scrollbar_span()`, without output or slider-cache mutation.
    /// Live history anchors at the bottom; copy mode supplies its own offset. Missing mode/empty extent skips drawing.
    ///
    /// # Panics
    /// Requires the span's pane key to name a registered pane.
    fn scrollbar_slider(&self, data: RedrawScrollbarCell) -> Option<ScrollbarSlider> {
        let (screen_height, no_mode, mode) = self
            .ui
            .mux()
            .with_registry_and_screens(|registry, screens| {
                let pane = registry
                    .pane(
                        data.pane
                            .expect("scrollbar pane key"),
                    )
                    .expect("scrollbar pane");
                self.ui
                    .with_pane_uis(|uis| {
                        let ui = uis.get(pane.model_key());
                        let height = |screen: &Screen| {
                            let grid = screen.grid();
                            grid.height() + grid.history_size()
                        };
                        let height = match ui.and_then(PaneUi::visible_mode) {
                            Some(mode) => mode.with_screen(height),
                            None => height(
                                screens
                                    .get(pane.model_key())
                                    .expect("scrollbar pane screens are registered")
                                    .base(),
                            ),
                        };
                        (
                            height,
                            ui.is_none_or(|ui| ui.mode() == WINDOW_PANE_NO_MODE),
                            ui.and_then(PaneUi::current_mode_id),
                        )
                    })
            });
        let (total_height, offset) = if no_mode {
            (screen_height, None)
        } else {
            let mode = mode?;
            let (offset, size) = self
                .ui
                .with_pane_ui(mode.pane(), |ui| ui.copy_mode_offset(mode))
                .flatten()?;
            (size + data.height, Some(offset as i32))
        };
        ScrollbarSlider::new(data.height, total_height, offset)
    }

    /// Captures the current window menu's source row and sends this clipped run with its hyperlinks.
    /// Port of `redraw_draw_menu_span()`; requires the scene window and menu to still exist.
    fn draw_menu_span(&self, span: &RedrawSpan, data: RedrawMenuCell, x: u32, y: u32, width: u32) {
        let (screen, hyperlinks) = self
            .ui
            .with_window_ui_mut(
                self.scene
                    .window()
                    .expect("scene window"),
                |ui| {
                    let menu = ui
                        .menu_mut()
                        .as_deref_mut()
                        .expect("menu span without window menu");
                    let screen = menu.screen();
                    (
                        DrawingScreen::capture(screen, data.py, data.py),
                        screen
                            .hyperlinks()
                            .cloned(),
                    )
                },
            )
            .expect("scene window ui");
        self.ui
            .clients()
            .output()
            .send(
                self.client,
                TtyOutputCommand::DrawLine {
                    screen: &screen,
                    source: Point {
                        x: data.px + (x - span.x),
                        y: data.py,
                    },
                    count: width,
                    destination: Point {
                        x,
                        y,
                    },
                    style: Some(CellStyle::default().with_hyperlinks(hyperlinks.as_ref())),
                },
            );
    }

    /// Draws the full scene span; pane and menu visibility is already encoded by the scene.
    /// Port of `redraw_draw_span()`; clean pane-status spans produce no output.
    fn draw_span(&mut self, span: &RedrawSpan, y: u32, styles: &[PaneDrawStyle]) {
        if let RedrawSpanContent::Status(status) = span.data {
            let key = status
                .pane
                .expect("status pane key");
            let dirty = self
                .ui
                .mux()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("status pane");
                    pane.flags()
                        .contains(crate::mux::window::PaneFlags::NEWSTATUS)
                });
            if !dirty {
                return;
            }
        }
        let x = span.x;
        let width = span.width;
        match span.data {
            RedrawSpanContent::Pane(data) => {
                let colours = styles
                    .iter()
                    .find(|style| Some(style.key) == data.pane)
                    .and_then(|style| style.colours)
                    .expect("pane style prepared for this pass");
                self.draw_pane_span(span, data, x, y, width, colours);
            }
            RedrawSpanContent::Border(_) | RedrawSpanContent::Outside | RedrawSpanContent::Empty => {
                self.draw_border_span(span, x, y, width, styles)
            }
            RedrawSpanContent::Status(data) => self.draw_status_span(span, data, x, y, width),
            RedrawSpanContent::Scrollbar(data) => {
                let (cell, _) = styles
                    .iter()
                    .find(|style| Some(style.key) == data.pane)
                    .and_then(|style| style.colours)
                    .expect("scrollbar style prepared for this pass");
                self.draw_scrollbar_span(span, data, x, y, width, cell)
            }
            RedrawSpanContent::Menu(data) => self.draw_menu_span(span, data, x, y, width),
        }
    }

    /// Sends requested content and scrollbar buckets belonging only to one pane's visible rows.
    /// Port of `redraw_draw_pane_lines()`; requires a registered pane and uses terminal rows after status placement.
    fn draw_pane_lines(&mut self, key: PaneKey, flags: DrawFlags, styles: &[PaneDrawStyle]) {
        let (top, bottom) = self
            .ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("redraw pane disappeared");
                let position = pane.position();
                let size = pane.size();
                let top = (position.y
                    - self
                        .scene
                        .oy() as i32)
                    .max(0);
                let bottom = (position.y + size.height as i32
                    - self
                        .scene
                        .oy() as i32)
                    .max(0)
                    .min(
                        self.scene
                            .sy() as i32,
                    );
                (top, bottom)
            });
        for y in top..bottom {
            let line = &self
                .scene
                .lines()[y as usize];
            let cy = self.terminal_row(y as u32);
            if flags.contains(DrawFlags::PANE) {
                for span in &line.spans[RedrawSpanKind::Pane as usize] {
                    if let RedrawSpanContent::Pane(data) = span.data
                        && data.pane == Some(key)
                    {
                        self.draw_span(span, cy, styles);
                    }
                }
            }
            if flags.contains(DrawFlags::SCROLLBAR) {
                for span in &line.spans[RedrawSpanKind::Scrollbar as usize] {
                    if let RedrawSpanContent::Scrollbar(data) = span.data
                        && data.pane == Some(key)
                    {
                        self.draw_span(span, cy, styles);
                    }
                }
            }
        }
    }

    /// Draws requested scene buckets row by row in pane/outside/empty/status/border/scrollbar/menu order.
    /// Port of `redraw_draw_lines()`; the exact full-redraw marker includes every bucket.
    fn draw_lines(&mut self, flags: DrawFlags, styles: &[PaneDrawStyle]) {
        // Bucket order is observable: pane, outside, empty, status, border, scrollbar, menu.
        let bucket_flags = [
            DrawFlags::PANE,
            DrawFlags::OUTSIDE,
            DrawFlags::EMPTY,
            DrawFlags::PANE_STATUS,
            DrawFlags::BORDER,
            DrawFlags::SCROLLBAR,
            DrawFlags::MENU,
        ];
        for y in 0..self
            .scene
            .sy()
        {
            let line = &self
                .scene
                .lines()[y as usize];
            let cy = self.terminal_row(y);
            for (index, required) in bucket_flags
                .into_iter()
                .enumerate()
            {
                if flags != DrawFlags::ALL && !flags.contains(required) {
                    continue;
                }
                for span in &line.spans[index] {
                    self.draw_span(span, cy, styles);
                }
            }
        }
    }

    /// Sends only the scene's menu buckets, restoring the window menu above previously drawn pane content.
    /// Port of `redraw_draw_menu_lines()`.
    fn draw_menu_lines(&mut self) {
        for y in 0..self
            .scene
            .sy()
        {
            let cy = self.terminal_row(y);
            for span in &self
                .scene
                .lines()[y as usize]
                .spans[RedrawSpanKind::Menu as usize]
            {
                self.draw_span(span, cy, &[]);
            }
        }
    }

    /// Maps a pane's top/bottom status border row into scene space, returning `None` when disabled or clipped.
    /// Port of `redraw_pane_status_line()`; the result excludes any top client-status offset.
    fn pane_status_line(&self, pane: &Pane, status: PaneStatus) -> Option<u32> {
        if status == PaneStatus::Off {
            return None;
        }
        let position = pane.position();
        let wy = if status == PaneStatus::Top {
            position.y - 1
        } else {
            position.y
                + pane
                    .size()
                    .height as i32
        };
        if wy < 0
            || wy
                < self
                    .scene
                    .oy() as i32
        {
            return None;
        }
        let y = wy as u32
            - self
                .scene
                .oy();
        if y >= self
            .scene
            .sy()
        {
            None
        } else {
            Some(y)
        }
    }

    /// Copies one pane's visible status spans and computes the greatest source-column end needed to draw them.
    /// Port of `redraw_pane_status_width()` with an owned span list; disabled/clipped status yields empty/zero.
    fn pane_status_spans(&self, key: PaneKey) -> (Vec<RedrawSpan>, u32) {
        let mode = self
            .ui
            .formats()
            .pane_mode_facts(key)
            .expect("status pane disappeared");
        let status = Panes::new(
            self.ui
                .mux(),
        )
        .pane_status(key, mode);
        let row = self
            .ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("status pane disappeared");
                self.pane_status_line(pane, status)
            });
        let Some(y) = row else {
            return (Vec::new(), 0);
        };
        let mut width = 0;
        let mut spans = Vec::new();
        for span in &self
            .scene
            .lines()[y as usize]
            .spans[RedrawSpanKind::Status as usize]
        {
            if let RedrawSpanContent::Status(data) = span.data
                && data.pane == Some(key)
            {
                width = width.max(data.offset + span.width);
                spans.push(*span);
            }
        }
        (spans, width)
    }

    /// Draws an owned prompt projection on the pane's selected edge row and sends its visible run to the TTY.
    /// Port of `redraw_draw_pane_prompt()`; absent prompts, zero-size panes and clipped areas do nothing.
    /// Format callbacks run without an owner borrow; the resulting prompt column is recorded before output.
    fn draw_pane_prompt(&self, key: PaneKey) {
        let ui = self.ui;
        let scene = self.scene;
        let (pane_x, pane_y, pane_width, pane_height) = self
            .ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("prompt pane");
                let position = pane.position();
                let size = pane.size();
                (position.x, position.y, size.width, size.height)
            });
        let has_prompt = ui
            .with_pane_ui(key, |ui| ui.has_prompt())
            .unwrap_or(false);
        if !has_prompt || pane_width == 0 || pane_height == 0 {
            return;
        }
        let (ox, oy, sx, sy) = (scene.ox() as i32, scene.oy() as i32, scene.sx() as i32, scene.sy() as i32);
        let wy = if self.status_top {
            pane_y
        } else {
            pane_y + pane_height as i32 - 1
        };
        if wy < oy || wy >= oy + sy || pane_x + pane_width as i32 <= ox || pane_x >= ox + sx {
            return;
        }
        let offset = if pane_x < ox { ox - pane_x } else { 0 };
        let px = (pane_x - ox).max(0);
        let width = (pane_width as i32 - offset).min(sx - px);
        let cy = self.terminal_row((wy - oy) as u32);
        let mut screen = self.make_pane_prompt(key, pane_width);
        ui.clients()
            .output()
            .send(
                self.client,
                TtyOutputCommand::DrawLine {
                    screen: &screen,
                    source: Point {
                        x: offset as u32,
                        y: 0,
                    },
                    count: width as u32,
                    destination: Point {
                        x: px as u32,
                        y: cy,
                    },
                    style: None,
                },
            );
        screen.free();
    }

    /// Builds the pane's one-row prompt overlay while leaving its live owner available to format callbacks.
    /// Port of `redraw_make_pane_prompt()`; commits the drawn cursor column and transfers screen ownership.
    ///
    /// # Panics
    /// Requires a live pane UI record with an installed prompt.
    fn make_pane_prompt(&self, key: PaneKey, pane_width: u32) -> Screen {
        let ui = self.ui;
        let mut screen = Screen::default();
        screen.init(ui.screen_resources(), pane_width, 1, 0);
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, &mut screen);
            let prompt = ui
                .with_pane_ui(key, |pane_ui| {
                    pane_ui
                        .prompt()
                        .expect("prompt pane has a prompt")
                        .drawing(
                            ui.formats()
                                .widths(),
                        )
                })
                .expect("prompt pane");
            let mut context = PromptDrawContext {
                cursor_x: 0,
                area_x: 0,
                area_width: pane_width,
                prompt_line: 0,
            };
            let prepared = prompt.prepare(
                ui.formats(),
                ui.formats()
                    .widths(),
                &context,
            );
            prompt.draw(
                &crate::format::FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                &mut writer,
                &mut context,
                prepared,
            );
            ui.with_pane_ui_mut(key, |ui| ui.set_prompt_column(context.cursor_x));
            writer.finish();
        });
        screen
    }

    /// Restores a prompt only where a damaged pane span intersects its configured top/bottom prompt row.
    /// Port of `redraw_damage_draw_pane_prompt()`; clips source columns and frees its temporary screen after output.
    ///
    /// # Panics
    /// Requires pane span identity and, when a prompt exists, a registered pane.
    fn draw_damage_prompt(&self, span: &RedrawSpan, data: RedrawPaneCell, y: u32) {
        let key = data
            .pane
            .expect("pane span key");
        if !self
            .ui
            .with_pane_ui(key, |ui| ui.has_prompt())
            .unwrap_or(false)
        {
            return;
        }
        let size = self
            .ui
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("prompt pane")
                    .size()
            });
        if size.width == 0 || size.height == 0 || data.py != if self.status_top { 0 } else { size.height - 1 } {
            return;
        }
        let mut screen = self.make_pane_prompt(key, size.width);
        if data.px < size.width {
            self.ui
                .clients()
                .output()
                .send(
                    self.client,
                    TtyOutputCommand::DrawLine {
                        screen: &screen,
                        source: Point {
                            x: data.px,
                            y: 0,
                        },
                        count: span
                            .width
                            .min(size.width - data.px),
                        destination: Point {
                            x: span.x,
                            y,
                        },
                        style: None,
                    },
                );
        }
        screen.free();
    }

    /// Redraws spans intersecting window-coordinate damage after clipping to the cached scene viewport.
    /// Port of `redraw_draw_damage_rectangle()`; spans remain atomic for wide cells and border/status runs.
    /// Refreshes pane status at most once per pass, then restores prompts immediately after their pane span.
    fn draw_damage_rectangle(&mut self, area: Rect, styles: &mut [PaneDrawStyle]) {
        // Step 1: intersect window damage with the scene before translating to scene-relative rows/columns.
        let scene = self.scene;
        let x0 = area
            .origin
            .x
            .max(scene.ox());
        let y0 = area
            .origin
            .y
            .max(scene.oy());
        let x1 = (area
            .origin
            .x
            + area
                .size
                .width)
            .min(scene.ox() + scene.sx());
        let y1 = (area
            .origin
            .y
            + area
                .size
                .height)
            .min(scene.oy() + scene.sy());
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let left = x0
            - self
                .scene
                .ox();
        let right = x1
            - self
                .scene
                .ox();
        // Step 2: keep row/bucket/span order and refresh status before its first damaged span is emitted.
        for row in y0
            - self
                .scene
                .oy()
            ..y1 - self
                .scene
                .oy()
        {
            let y = self.terminal_row(row);
            for bucket in &self
                .scene
                .lines()[row as usize]
                .spans
            {
                for span in bucket {
                    if span.x >= right || span.x + span.width <= left {
                        continue;
                    }
                    if let RedrawSpanContent::Status(data) = span.data {
                        self.refresh_damage_status(data, styles);
                    }
                    // Step 3: restore the prompt after pane content so it remains the topmost pane layer.
                    self.draw_span(span, y, styles);
                    if let RedrawSpanContent::Pane(data) = span.data {
                        self.draw_damage_prompt(span, data, y);
                    }
                }
            }
        }
    }

    /// Status-refresh phase of `redraw_draw_damage_rectangle()`; zero-width status remains unrefreshed.
    /// Caches completion in the existing pass-local style entry, without adding another registry borrow.
    ///
    /// # Panics
    /// Requires a live status pane with a prepared style entry for this pass.
    fn refresh_damage_status(&self, data: RedrawStatusCell, styles: &mut [PaneDrawStyle]) {
        let key = data
            .pane
            .expect("status pane key");
        let style = styles
            .iter_mut()
            .find(|style| style.key == key)
            .expect("status pane style");
        if style.status_refreshed {
            return;
        }
        let (spans, width) = self.pane_status_spans(key);
        if width == 0 {
            return;
        }
        WindowBorder::new(self.ui).make_pane_status(key, self.client, width, &spans);
        self.ui
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .expect("status pane")
                    .insert_flags(crate::mux::window::PaneFlags::NEWSTATUS)
            });
        style.status_refreshed = true;
    }
}

/// Scrollbar thumb's first row and height in visible scrollbar cells; nonempty results have height at least one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollbarSlider {
    y: u32,
    height: u32,
}

impl ScrollbarSlider {
    /// Scales the visible height against history/copy extent, retaining upstream floating-point truncation.
    /// Slider geometry from `redraw_draw_scrollbar_span()`; requires positive visible height.
    /// Returns `None` for zero total height; `None` offset anchors live history at the bottom.
    fn new(height: u32, total_height: u32, offset: Option<i32>) -> Option<Self> {
        if total_height == 0 {
            return None;
        }
        let fraction = f64::from(height) / f64::from(total_height);
        let slider_height = (f64::from(height) * fraction) as u32;
        let y = match offset {
            None => height - slider_height,
            Some(offset) => (f64::from(height + 1) * (f64::from(offset) / f64::from(total_height))) as u32,
        };
        Some(Self {
            y: y.min(height - 1),
            height: slider_height.max(1),
        })
    }
}

/// Finds the underlying junction at status column `x`, advancing past exhausted spans in place.
/// Port of `redraw_get_status_border_cell_type()`; status spans must be ordered by source offset and queried
/// left to right. Gaps, an empty list or an initial nonstatus span use a horizontal border.
pub fn redraw_get_status_border_cell_type(spans: &mut &[RedrawSpan], x: u32) -> BorderCellType {
    if !matches!(
        spans
            .first()
            .map(|span| span.data),
        Some(RedrawSpanContent::Status(_))
    ) {
        return BorderCellType::Horizontal;
    }
    while let Some((span, remaining)) = spans.split_first() {
        let RedrawSpanContent::Status(status) = span.data else {
            unreachable!()
        };
        let end = status.offset + span.width;
        if x >= status.offset && x < end {
            return status.cell_type;
        }
        if status.offset > x {
            break;
        }
        *spans = remaining;
    }
    BorderCellType::Horizontal
}

/// Client scene ownership and redraw ordering over live presentation inputs.
/// Detaches cached scenes during rendering and restores them afterward, without retaining registry borrows.
#[derive(Clone, Copy)]
pub struct ScreenRedraw<'a> {
    ui: UiBorrow<'a>,
}

impl<'a> ScreenRedraw<'a> {
    /// Borrows presentation inputs for one redraw call chain.
    pub fn new(ui: UiBorrow<'a>) -> Self {
        Self {
            ui,
        }
    }

    /// Invalidates every cached window scene after geometry or border options change.
    /// Port of `redraw_invalidate_all_scenes()`; increments window generations without dropping client caches yet.
    pub fn invalidate_all_scenes(&self) {
        self.ui
            .mux()
            .with_registry_mut(|registry| {
                let mut key = registry.first_window_key();
                while let Some(current) = key {
                    let window = registry
                        .window_mut(current)
                        .expect("indexed window");
                    let id = window.id();
                    window.bump_redraw_scene_generation();
                    key = registry.next_window_key(id);
                }
            });
    }

    /// Builds geometry cells in pane stacking order, then colours/menu, and joins adjacent cells into buckets.
    /// Port of `redraw_make_scene()` and `redraw_build_cells()`; returns `None` for missing/suspended clients
    /// or clients without a current window. The owned result captures generation/viewport, not live screen bytes.
    fn make_scene(&self, client_key: ClientKey) -> Option<Box<RedrawScene>> {
        // Step 1: capture window geometry only after rejecting absent/suspended clients.
        let ui = self.ui;
        let clients = ui.clients();
        let suspended = clients.with_clients(|clients| {
            clients
                .client(client_key)
                .is_none_or(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::SUSPENDED)
                })
        });
        if suspended {
            return None;
        }
        let status_lines = StatusView::new(ui).line_size(client_key);
        let window = self.scene_window(client_key, status_lines)?;
        let (menu_geometry, inside_cell, outside_cell) = ui.with_window_ui(window.key, |ui| {
            let (inside, outside) = ui.border_cells();
            (
                ui.menu()
                    .map(|menu| menu.area()),
                inside,
                outside,
            )
        })?;
        let SceneViewport {
            ox,
            oy,
            sx,
            sy,
            ..
        } = window.viewport;
        let owner = crate::config::options::OptionOwner::Window(window.key);
        let ind = ui
            .formats()
            .options(owner)
            .number(b"pane-border-indicators") as i32;
        // Step 2: compose panes back-to-front, then split-colour ownership and the topmost menu.
        let mut context = self.build_scene_cells(client_key, &window, ind);
        let mut scene = Box::new(RedrawScene::new(RedrawSceneInit {
            client: client_key,
            window: Some(window.key),
            generation: window.generation,
            menu_geometry,
            inside_cell,
            outside_cell,
            sx,
            sy,
            ox,
            oy,
        }));
        if let Some(area) = scene.menu_geometry() {
            context.mark_menu(
                area.origin
                    .x,
                area.origin
                    .y,
                area.size
                    .width,
                area.size
                    .height,
            );
        }
        // Step 3: coalesce only adjacent compatible cells, preserving row/bucket emission order.
        context.join_scene_rows(scene.lines_mut());
        clients.with_clients(|clients| {
            crate::log_debug!(
                "{}: finished building @{} scene",
                LogBytes::new(
                    clients
                        .client(client_key)
                        .expect("redraw client")
                        .name()
                ),
                window.id
            )
        });
        Some(scene)
    }

    /// Cell-composition phase of `redraw_build_cells()`, logging after allocation but before pane marking.
    /// Leaves menu marking to the caller after scene allocation, preserving the existing build order.
    ///
    /// # Panics
    /// Requires the build's client/window/pane identities to remain registered.
    fn build_scene_cells(&self, client_key: ClientKey, window: &SceneWindow, ind: i32) -> RedrawBuildContext {
        let ui = self.ui;
        let SceneViewport {
            ox,
            oy,
            sx,
            sy,
            ..
        } = window.viewport;
        let mut context = RedrawBuildContext::new(window.viewport, ind);
        ui.clients()
            .with_clients(|clients| {
                crate::log_debug!(
                    "{}: building @{} scene ({}x{} {},{}; generation {})",
                    LogBytes::new(
                        clients
                            .client(client_key)
                            .expect("redraw client")
                            .name()
                    ),
                    window.id,
                    sx,
                    sy,
                    ox,
                    oy,
                    window.generation
                )
            });
        self.mark_scene_panes(window, &mut context);
        context.mark_two_pane_colours(window.indicator_layout);
        context
    }

    /// Geometry-capture phase of `redraw_make_scene()` before any style or pane marking work.
    /// Returns `None` without a current window; copies the existing z-order list once.
    ///
    /// # Panics
    /// A current window must carry a registered model key and live pane identities.
    fn scene_window(&self, client_key: ClientKey, status_lines: u32) -> Option<SceneWindow> {
        self.ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client(client_key)?;
                let window = clients.client_current_window(models, client_key)?;
                let tty = client.tty();
                let size = window.size();
                let tty_size = tty.size();
                let view = redraw_get_window_offset(
                    tty.viewport()
                        .area,
                    tty_size.width,
                    tty_size.height,
                    status_lines,
                );
                Some(SceneWindow {
                    key: window
                        .key()
                        .expect("redraw window missing key"),
                    id: window
                        .id()
                        .get(),
                    generation: window.redraw_scene_generation(),
                    viewport: SceneViewport {
                        window_width: size.width,
                        window_height: size.height,
                        ox: view
                            .origin
                            .x,
                        oy: view
                            .origin
                            .y,
                        sx: view
                            .size
                            .width,
                        sy: view
                            .size
                            .height,
                    },
                    scrollbar_position: window
                        .scrollbar()
                        .1,
                    panes: window
                        .z_order()
                        .to_vec(),
                    indicator_layout: border_indicator_layout(window, models),
                })
            })
    }

    /// Pane-composition phase of `redraw_build_cells()`, with live visibility/style reads per pane.
    /// Preserves reverse z-order and inside/border/scrollbar overwrite order without another allocation.
    ///
    /// # Panics
    /// Requires the captured window and each captured pane to remain registered during the build.
    fn mark_scene_panes(&self, window: &SceneWindow, context: &mut RedrawBuildContext) {
        let ui = self.ui;
        let window_key = window.key;
        let owner = crate::config::options::OptionOwner::Window(window_key);
        for key in window
            .panes
            .iter()
            .rev()
        {
            let facts = ui
                .mux()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(*key)
                        .expect("scene pane disappeared");
                    let window = registry
                        .window_storage(window_key)
                        .expect("scene window disappeared");
                    if !pane.is_visible(window) {
                        return None;
                    }
                    let modes = pane.scrollbar_modes(registry, window);
                    let auto_visible = pane
                        .scrollbar_facts()
                        .visible;
                    let alternate = ui
                        .mux()
                        .screens()
                        .is_alternate(*key);
                    let overlay = pane.scrollbar_overlay(window, modes, alternate);
                    let mut scrollbar_width = 0;
                    if pane.scrollbar_visible(window, modes, auto_visible, alternate) {
                        let style = pane.scrollbar_style();
                        let pane_width = pane
                            .size()
                            .width as i32;
                        scrollbar_width = style.scrollbar_width() + style.scrollbar_pad();
                        if overlay && scrollbar_width > pane_width {
                            scrollbar_width = style
                                .scrollbar_width()
                                .min(pane_width);
                        }
                    }
                    let floating = pane.is_floating(window.layout());
                    let line_owner = if floating {
                        crate::config::options::OptionOwner::Pane(*key)
                    } else {
                        owner
                    };
                    Some((ScenePane::from(pane), overlay, scrollbar_width, floating, line_owner))
                });
            let Some((pane, overlay, scrollbar_width, floating, line_owner)) = facts else {
                continue;
            };
            let mode = ui
                .formats()
                .pane_mode_facts(*key)
                .expect("scene pane disappeared");
            let status = Panes::new(ui.mux()).pane_status(*key, mode);
            let lines = PaneBorderLines::from_option(
                ui.formats()
                    .options(line_owner)
                    .number(b"pane-border-lines"),
            );
            let scrollbar_left = scrollbar_width != 0 && window.scrollbar_position == ScrollbarPosition::Left;
            context.mark_pane_inside(&pane, floating);
            context.mark_pane_borders(
                &pane,
                lines,
                status,
                floating,
                if overlay { 0 } else { scrollbar_width },
                scrollbar_left,
            );
            context.mark_scrollbar(&pane, scrollbar_width, scrollbar_left, overlay);
        }
    }

    /// Takes the client's cached scene and rebuilds it if window, generation, offset or extent changed.
    /// Port of `redraw_get_scene()` with detached ownership; returns `None` when no drawable current window exists.
    /// A returned scene must be restored after drawing, including early exits once ownership has been taken.
    fn take_client_redraw_scene(&self, client_key: ClientKey) -> Option<Box<RedrawScene>> {
        let ui = self.ui;
        let mut scene = ui.with_client_view_mut(client_key, |view| view.take_redraw_scene())?;
        let status_lines = StatusView::new(ui).line_size(client_key);
        let (view, window_key, generation) = ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client(client_key)?;
                let window = clients.client_current_window(models, client_key)?;
                let tty = client.tty();
                let size = tty.size();
                Some((
                    redraw_get_window_offset(
                        tty.viewport()
                            .area,
                        size.width,
                        size.height,
                        status_lines,
                    ),
                    window.key(),
                    window.redraw_scene_generation(),
                ))
            })?;
        let (offset_x, offset_y, width, height) = (
            view.origin
                .x,
            view.origin
                .y,
            view.size
                .width,
            view.size
                .height,
        );
        let reason = match scene.as_deref() {
            None => Some(b"missing".as_slice()),
            Some(scene) if scene.window() != window_key => Some(b"window changed".as_slice()),
            Some(scene) if scene.generation() != generation => Some(b"generation changed".as_slice()),
            Some(scene) if scene.ox() != offset_x || scene.oy() != offset_y => {
                Some(b"offset changed".as_slice())
            }
            Some(scene) if scene.sx() != width || scene.sy() != height => Some(b"size changed".as_slice()),
            Some(_) => None,
        };
        if let Some(reason) = reason {
            ui.clients()
                .with_registry_and_clients(|models, clients| {
                    crate::log_debug!(
                        "{}: @{} scene invalid: {}",
                        LogBytes::new(
                            clients
                                .client(client_key)
                                .expect("redraw client")
                                .name()
                        ),
                        models
                            .window_storage(window_key.expect("redraw window"))
                            .expect("redraw window")
                            .id()
                            .get(),
                        LogBytes::new(reason),
                    )
                });
            scene = self.make_scene(client_key);
        }
        scene
    }

    /// Returns a detached scene only if its client survives and no reentrant redraw installed a newer cache.
    /// Otherwise drops the old scene rather than overwriting replacement state.
    fn restore_client_redraw_scene(&self, client_key: ClientKey, scene: Box<RedrawScene>) {
        let mut scene = Some(scene);
        self.ui
            .with_client_view_mut(client_key, |view| {
                if view
                    .redraw_scene()
                    .is_none()
                {
                    view.cache_redraw_scene(
                        scene
                            .take()
                            .expect("detached scene is present"),
                    );
                }
            });
        drop(scene);
    }

    /// Orchestrates requested client layers while temporarily owning its cached scene outside the registry.
    /// Port of `redraw_draw()`; missing/suspended clients or no current window do nothing.
    /// Rebuilds status/menu/pane-status first, ends pane sync, then emits sync-start, mode, scene/pane prompts,
    /// menu, client status, popup and reset in order. Restores the scene on completion and detached early exits.
    fn draw_client(&self, client_key: ClientKey, pane_target: Option<PaneKey>, mut flags: DrawFlags) {
        // Step 1: refresh status before taking a scene; unchanged status may eliminate all requested work.
        if !self.prepare_client_status(client_key, &mut flags) {
            return;
        }
        let Some(window_key) = self
            .ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                clients
                    .client_current_window(models, client_key)
                    .and_then(|window| window.key())
            })
        else {
            return;
        };
        self.log_client_redraw(client_key, window_key, Some(flags));
        let Some(scene_owner) = self.take_client_redraw_scene(client_key) else {
            return;
        };
        let mut context = RedrawContext::new(self.ui, scene_owner.as_ref());

        // Step 2: prepare menu and pane status while the detached scene remains owned by this pass.
        self.update_window_menu(window_key);
        let mut pane_styles: Vec<_> = self
            .ui
            .mux()
            .with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .expect("redraw window")
                    .panes()
                    .iter()
                    .map(|key| PaneDrawStyle {
                        key: *key,
                        colours: None,
                        border: None,
                        status_refreshed: false,
                    })
                    .collect()
            });
        if flags.intersects(DrawFlags::BORDER | DrawFlags::PANE_STATUS) {
            for style in &pane_styles {
                self.ui
                    .with_pane_ui_mut(style.key, |ui| ui.clear_border_cells());
            }
        }
        if !self.prepare_pane_status(&context, &pane_styles, &mut flags) {
            self.restore_client_redraw_scene(client_key, scene_owner);
            return;
        }

        // Step 3: retire pane sync before emitting layers, then restore the scene after reset and logging.
        if flags.contains(DrawFlags::PANE) {
            self.stop_pane_sync(window_key, pane_target, &pane_styles);
        }
        self.draw_client_layers(&mut context, window_key, flags, pane_target, &mut pane_styles);
        self.log_client_redraw(client_key, window_key, None);
        self.restore_client_redraw_scene(client_key, scene_owner);
    }

    /// Status-preparation phase of `redraw_draw()` before scene ownership is detached.
    /// Returns false for absent/suspended clients or when unchanged status exhausts the requested layers.
    ///
    /// # Panics
    /// A client that survives status expansion must remain registered for the forced-redraw check.
    fn prepare_client_status(&self, client_key: ClientKey, flags: &mut DrawFlags) -> bool {
        let Some((has_message, has_prompt)) = self
            .ui
            .with_client_and_view_mut(client_key, |client, view| {
                let client_flags = client.flags();
                if client_flags.intersects(ClientFlags::SUSPENDED) {
                    return None;
                }
                Some((
                    view.message_string()
                        .is_some(),
                    view.prompt()
                        .is_some(),
                ))
            })
            .flatten()
        else {
            return false;
        };
        if flags.contains(DrawFlags::STATUS) {
            let redraw = if has_message {
                StatusView::new(self.ui).redraw_message(client_key)
            } else if has_prompt {
                StatusView::new(self.ui).redraw_prompt(client_key)
            } else {
                StatusView::new(self.ui).redraw(client_key)
            };
            let forced = self
                .ui
                .clients()
                .with_clients(|clients| {
                    clients
                        .client(client_key)
                        .expect("redraw client")
                        .flags()
                        .contains(ClientFlags::REDRAW_STATUS_ALWAYS)
                });
            if redraw == 0 && !forced && *flags != DrawFlags::ALL {
                flags.remove(DrawFlags::STATUS);
                if flags.is_empty() {
                    return false;
                }
            }
        }
        true
    }

    /// Emits the existing start/end diagnostic at the caller's original redraw boundary.
    /// A start includes requested layer names; disabled logging must not sample client/window state.
    ///
    /// # Panics
    /// Enabled logging requires the client and window to remain registered.
    fn log_client_redraw(&self, client_key: ClientKey, window_key: WindowKey, flags: Option<DrawFlags>) {
        if log_get_level() != 0 {
            let (window_id, client_name) = self
                .ui
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let window = models
                        .window_storage(window_key)
                        .expect("redraw window");
                    let client = clients
                        .client(client_key)
                        .expect("redraw client");
                    (
                        window
                            .id()
                            .get(),
                        client
                            .name()
                            .to_vec(),
                    )
                });
            if let Some(flags) = flags {
                let redraw_flags = flags.log_labels();
                crate::log_debug!(
                    "{}: starting @{} redraw ({})",
                    LogBytes::new(&client_name),
                    window_id,
                    LogBytes::new(&redraw_flags)
                );
            } else {
                crate::log_debug!("{}: finished @{} redraw", LogBytes::new(&client_name), window_id);
            }
        }
    }

    /// Menu-preparation phase of `redraw_draw()`; expands styles before mutably borrowing the menu.
    /// Rechecks the installed menu after expansion, so a replacement receives the same prepared styles.
    ///
    /// # Panics
    /// Requires the window's UI record to remain registered.
    fn update_window_menu(&self, window_key: WindowKey) {
        let menu_styles_snapshot = self
            .ui
            .with_window_ui(window_key, |ui| {
                ui.menu()
                    .map(|menu| menu.style_snapshot())
            })
            .expect("redraw window ui");
        let Some((target, overrides)) = menu_styles_snapshot else {
            return;
        };
        // Style expansion precedes the mutable menu borrow; the detached screen draw has no callbacks.
        let styles = menu_styles(self.ui, &target, &overrides);
        self.ui
            .with_window_ui_mut(window_key, |ui| {
                if let Some(menu) = ui
                    .menu_mut()
                    .as_deref_mut()
                {
                    self.ui
                        .with_writer(|borrow| {
                            menu.update(
                                borrow,
                                &crate::format::FormatDrawInputs {
                                    style_links: self
                                        .ui
                                        .formats()
                                        .style_links(),
                                    screen_resources: self
                                        .ui
                                        .screen_resources(),
                                },
                                styles,
                            )
                        });
                }
            })
            .expect("redraw window ui");
    }

    /// Pane-status phase of `redraw_draw()` after border caches are cleared, before pane sync stops.
    /// Returns false only when unchanged pane status removes the last requested layer.
    ///
    /// # Panics
    /// The context's pane list and client must still be registered throughout format expansion.
    fn prepare_pane_status(
        &self,
        context: &RedrawContext<'_>,
        pane_styles: &[PaneDrawStyle],
        flags: &mut DrawFlags,
    ) -> bool {
        let client_key = context.client;
        if flags.contains(DrawFlags::PANE_STATUS) {
            let mut changed = false;
            for style in pane_styles {
                let key = style.key;
                self.ui
                    .mux()
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(key)
                            .expect("redraw pane disappeared");
                        pane.set_flags(crate::mux::window::PaneFlags::NEWSTATUS, *flags == DrawFlags::ALL);
                    });
                let (spans, width) = context.pane_status_spans(key);
                if width != 0 && WindowBorder::new(self.ui).make_pane_status(key, client_key, width, &spans) {
                    self.ui
                        .mux()
                        .with_registry_mut(|registry| {
                            let pane = registry
                                .pane_mut(key)
                                .expect("redraw pane disappeared");
                            pane.insert_flags(crate::mux::window::PaneFlags::NEWSTATUS);
                        });
                    changed = true;
                }
            }
            if !changed && *flags != DrawFlags::ALL {
                flags.remove(DrawFlags::PANE_STATUS);
                if flags.is_empty() {
                    return false;
                }
            }
        }
        true
    }

    /// Pane-sync retirement phase of `redraw_draw()`, preserving per-pane stop-before-clear ordering.
    /// A specific target bypasses visibility checks; untargeted redraw visits visible panes in list order.
    ///
    /// # Panics
    /// Requires registered pane/window identities from the current redraw pass.
    fn stop_pane_sync(
        &self,
        window_key: WindowKey,
        pane_target: Option<PaneKey>,
        pane_styles: &[PaneDrawStyle],
    ) {
        for style in pane_styles {
            let key = style.key;
            if pane_target.is_some_and(|target| target != key) {
                continue;
            }
            let visible = self
                .ui
                .mux()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("redraw pane");
                    pane_target.is_some()
                        || pane.is_visible(
                            registry
                                .window_storage(window_key)
                                .expect("redraw window"),
                        )
                });
            if !visible {
                continue;
            }
            self.ui
                .with_pane_writer(key, |borrow| screen_write_stop_sync(borrow, key));
            self.ui
                .mux()
                .screens()
                .with_pane_mut(key, |pane| {
                    pane.sync_output_mut()
                        .clear();
                });
        }
    }

    /// Output phase of `redraw_draw()` after all requested pane sync has stopped.
    /// Reuses the pass's style allocation and preserves sync-start/mode/content/prompt/menu/status/reset order.
    ///
    /// # Panics
    /// Requires registered client/window/panes matching the detached scene and prepared style list.
    fn draw_client_layers(
        &self,
        context: &mut RedrawContext<'_>,
        window_key: WindowKey,
        flags: DrawFlags,
        pane_target: Option<PaneKey>,
        pane_styles: &mut [PaneDrawStyle],
    ) {
        let client_key = context.client;
        self.ui
            .clients()
            .output()
            .send(client_key, TtyOutputCommand::SyncStart);
        let mode = self
            .ui
            .clients()
            .with_clients(|clients| {
                clients
                    .client(client_key)
                    .expect("redraw client")
                    .tty()
                    .mode()
                    .difference(ScreenMode::CURSOR_MODES)
            });
        self.ui
            .clients()
            .output()
            .send(client_key, TtyOutputCommand::Mode(mode, None));
        // Resolve once per pane without changing row/bucket emission order or allocating another list.
        context.prepare_pane_styles(pane_styles, flags, pane_target);
        if let Some(key) = pane_target {
            context.draw_pane_lines(key, flags, pane_styles);
        } else {
            context.draw_lines(flags, pane_styles);
        }
        if flags.contains(DrawFlags::PANE) {
            if let Some(key) = pane_target {
                context.draw_pane_prompt(key);
            } else {
                for style in pane_styles {
                    let key = style.key;
                    let visible = self
                        .ui
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .pane(key)
                                .expect("redraw pane")
                                .is_visible(
                                    registry
                                        .window_storage(window_key)
                                        .expect("redraw window"),
                                )
                        });
                    if visible {
                        context.draw_pane_prompt(key);
                    }
                }
            }
        }
        let has_menu = self
            .ui
            .with_window_ui(window_key, |ui| {
                ui.menu()
                    .is_some()
            })
            .expect("redraw window ui");
        if has_menu && flags.contains(DrawFlags::MENU) {
            context.draw_menu_lines();
        }
        if flags.contains(DrawFlags::STATUS) {
            self.draw_status_lines(client_key, context);
        }
        self.ui
            .clients()
            .output()
            .send(client_key, TtyOutputCommand::Reset);
    }

    /// Captures the active status/message/prompt screen and sends each overlay-clipped terminal row.
    /// Client-status portion of `redraw_draw()`; absent clients or zero status height skip output,
    /// unless a message/prompt needs one row. Bottom placement retains unsigned wrapping for short terminals.
    fn draw_status_lines(&self, client_key: ClientKey, context: &RedrawContext<'_>) {
        // Capture cells and their link registry together before clipping or TTY output can re-enter.
        let Some((lines, screen, hyperlinks, tty_height, tty_width)) = self
            .ui
            .with_client_and_view_mut(client_key, |client, view| {
                let mut lines = context.status_lines;
                if view
                    .message_string()
                    .is_some()
                    || view
                        .prompt()
                        .is_some()
                {
                    lines = lines.max(1);
                }
                if lines == 0 {
                    return None;
                }
                let screen = view
                    .status_line()
                    .active_screen();
                let size = client
                    .tty()
                    .size();
                Some((
                    lines,
                    DrawingScreen::capture(screen, 0, lines - 1),
                    screen
                        .hyperlinks()
                        .cloned(),
                    size.height,
                    size.width,
                ))
            })
            .flatten()
        else {
            return;
        };
        // Terminal size replies may place the status area below a zero-height tty.
        let status_y = if context.status_top {
            0
        } else {
            tty_height.wrapping_sub(lines)
        };
        let style = CellStyle::default().with_hyperlinks(hyperlinks.as_ref());
        for row in 0..lines {
            // The bottom status row can wrap into the top when the reported tty is too short.
            let terminal_y = status_y.wrapping_add(row);
            self.ui
                .clients()
                .output()
                .send(
                    client_key,
                    TtyOutputCommand::DrawLine {
                        screen: &screen,
                        source: Point {
                            x: 0,
                            y: row,
                        },
                        count: tty_width,
                        destination: Point {
                            x: 0,
                            y: terminal_y,
                        },
                        style: Some(style),
                    },
                );
        }
    }
    /// Selects the status, border and overlay layers requested by the client's redraw flags.
    /// Port of `redraw_screen()`; no client/current window means no output. An existing window menu is included,
    /// and full-window redraw excludes popup output unless overlay redraw is also requested.
    pub fn screen(&self, client_key: ClientKey) {
        let ui = self.ui;
        let Some((client_flags, window_key)) = ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client(client_key)?;
                let window = clients.client_current_window(models, client_key)?;
                Some((
                    client.flags(),
                    window
                        .key()
                        .expect("redraw window missing key"),
                ))
            })
        else {
            return;
        };
        let has_menu = ui
            .with_window_ui(window_key, |ui| {
                ui.menu()
                    .is_some()
            })
            .expect("redraw window ui");
        let mut flags = DrawFlags::empty();
        if client_flags.intersects(ClientFlags::REDRAW_BORDERS) {
            flags.insert(DrawFlags::BORDER | DrawFlags::PANE_STATUS);
        }
        if client_flags.intersects(ClientFlags::REDRAW_STATUS | ClientFlags::REDRAW_STATUS_ALWAYS) {
            flags.insert(DrawFlags::STATUS | DrawFlags::PANE_STATUS);
        }
        if client_flags.intersects(ClientFlags::REDRAW_MENU) {
            flags.insert(DrawFlags::MENU);
        }
        if has_menu {
            flags.insert(DrawFlags::MENU);
        }
        if client_flags.intersects(ClientFlags::REDRAW_WINDOW) {
            flags = DrawFlags::ALL;
        }
        if !flags.is_empty() {
            self.draw_client(client_key, None, flags);
        }
    }
    /// Draws pane content and its scrollbar before restoring any window menu above them.
    /// Port of `redraw_pane()`; uses scene clipping and leaves client status/overlay layers to their own requests.
    pub fn pane(&self, client: ClientKey, pane: PaneKey) {
        self.draw_client(client, Some(pane), DrawFlags::PANE | DrawFlags::SCROLLBAR);
        let window_key = self
            .ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                clients
                    .client_current_window(models, client)
                    .map(|window| {
                        window
                            .key()
                            .expect("redraw window missing key")
                    })
            });
        let Some(window_key) = window_key else {
            return;
        };
        let has_menu = self
            .ui
            .with_window_ui(window_key, |ui| {
                ui.menu()
                    .is_some()
            })
            .expect("redraw window ui");
        if has_menu {
            self.draw_client(client, None, DrawFlags::MENU);
        }
    }
    /// Redraws only the scrollbar, leaving pane content untouched.
    /// Port of `redraw_pane_scrollbar()`; resolves its slider and sends only this pane's visible scrollbar spans.
    pub fn pane_scrollbar(&self, client: ClientKey, pane: PaneKey) {
        self.draw_client(client, Some(pane), DrawFlags::SCROLLBAR);
    }

    /// Draws pending window damage for one client; the client loop clears it after all clients.
    pub fn damage(&self, client: ClientKey) {
        let ui = self.ui;
        let Some((window, damage)) = ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let window = clients.client_current_window(models, client)?;
                if window
                    .damage()
                    .is_empty()
                {
                    return None;
                }
                Some((
                    window
                        .key()
                        .expect("damage window key"),
                    window
                        .damage()
                        .to_vec(),
                ))
            })
        else {
            return;
        };
        let Some(scene) = self.take_client_redraw_scene(client) else {
            return;
        };
        let mut context = RedrawContext::new(ui, &scene);
        let mut styles: Vec<_> = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .window_storage(window)
                    .expect("damage window")
                    .pane_keys()
                    .map(|key| PaneDrawStyle {
                        key,
                        colours: None,
                        border: None,
                        status_refreshed: false,
                    })
                    .collect()
            });
        for style in &styles {
            ui.with_pane_ui_mut(style.key, |ui| ui.clear_border_cells());
        }
        context.prepare_pane_styles(&mut styles, DrawFlags::ALL, None);
        ui.clients()
            .output()
            .send(client, TtyOutputCommand::SyncStart);
        let mode = ui
            .clients()
            .with_clients(|clients| {
                clients
                    .client(client)
                    .expect("damage client")
                    .tty()
                    .mode()
                    .difference(ScreenMode::CURSOR_MODES)
            });
        ui.clients()
            .output()
            .send(client, TtyOutputCommand::Mode(mode, None));
        for area in damage {
            context.draw_damage_rectangle(area, &mut styles);
        }
        self.restore_client_redraw_scene(client, scene);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::Windows;

    #[test]
    fn screen_redraw_preserves_sync_mode_content_reset_order() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::cell::GRID_DEFAULT_CELL;
        use crate::tty::term::TermCaps;
        use crate::tty::test_support::tty_bytes;

        for full_screen in [true, false] {
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let clients = core.client_borrow();
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            let mut term = Box::new(TermCaps::new(b"redraw-order", None));
            for capability in
                [b"cup=C%i%p1%d;%p2%d;".as_slice(), b"el=E", b"civis=<mode>", b"bold=<bold>", b"sgr0=<reset>"]
            {
                term.apply(capability, false);
            }
            if full_screen {
                term.apply(b"Sync=S%p1%d;", false);
            }
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(client)
                    .unwrap();
                client
                    .tty_mut()
                    .install_term(term);
                client.request_redraw();
            });
            // Step 1: make mode and final reset observable without generating any setup bytes.
            clients
                .output()
                .send(client, TtyOutputCommand::Invalidate);
            assert!(tty_bytes(core, client).is_empty());
            let cell = Cell {
                attributes: CellAttributes::BRIGHT,
                ..GRID_DEFAULT_CELL
            };
            core.mux_borrow()
                .screens()
                .with_pane_mut(fixture.pane(), |screens| {
                    for row in 0..5 {
                        screens
                            .base_mut()
                            .grid_mut()
                            .view_set_cells(0, row, &cell, b"XXXXXXXXXXXXXXXXXXXX");
                    }
                });

            // Step 2: exercise the public renderer paths, including a terminal without sync capability.
            let redraw = ScreenRedraw::new(core.ui_borrow());
            if full_screen {
                redraw.screen(client);
            } else {
                redraw.pane(client, fixture.pane());
            }
            let bytes = tty_bytes(core, client);
            let mode = bytes
                .windows(6)
                .position(|part| part == b"<mode>")
                .unwrap();
            let content = bytes
                .windows(20)
                .position(|part| part == b"XXXXXXXXXXXXXXXXXXXX")
                .unwrap();
            let last_content = bytes
                .iter()
                .rposition(|byte| *byte == b'X')
                .unwrap();
            let reset = bytes
                .windows(7)
                .rposition(|part| part == b"<reset>")
                .unwrap();
            assert!(mode < content && last_content < reset, "redraw bytes: {bytes:?}");
            assert!(bytes.ends_with(b"<reset>"), "final reset: {bytes:?}");
            if full_screen {
                assert!(bytes.starts_with(b"S1;<mode>"), "full redraw: {bytes:?}");
            } else {
                assert!(bytes.starts_with(b"<mode>"), "pane redraw without sync: {bytes:?}");
                assert!(
                    !bytes
                        .windows(3)
                        .any(|part| part == b"S1;" || part == b"S2;")
                );
            }
        }
    }

    #[test]
    fn moving_floating_pane_redraws_damage_without_untouched_rows() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::server::layout_fix::fix_panes;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let client = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys()[0]);
        fixture.parse(b"UNTOUCHED\r\nBODY\r\nBODY\r\nBODY");
        let window = mux.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let floating = crate::server::pane_create::add_pane(
            core.server_borrow(),
            window,
            None,
            0,
            crate::mux::spawn::SpawnFlags::FLOATING,
        );
        let cell = mux.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            let cell = window
                .layout_mut()
                .create(None);
            window
                .layout_mut()
                .set_size(cell, 5, 1, 5, 2);
            window
                .layout_mut()
                .set_floating(cell, true);
            window
                .layout_mut()
                .make_leaf(cell, floating);
            window.move_pane_in_z_order(floating, 0);
            registry
                .pane_mut(floating)
                .unwrap()
                .set_layout_cell(Some(cell));
            cell
        });
        fix_panes(core.server_borrow(), window, None);
        mux.with_registry_and_screens_mut(|_, screens| {
            screens
                .get_mut(floating)
                .unwrap()
                .remove_flags(
                    crate::emulator::pane_screens::ScreenFlags::REDRAW
                        | crate::emulator::pane_screens::ScreenFlags::REDRAWSCROLLBAR,
                );
            screens
                .get_mut(floating)
                .unwrap()
                .base_mut()
                .grid_mut()
                .view_set_cells(0, 0, &crate::kernel::cell::GRID_DEFAULT_CELL, b"FLOAT");
        });
        ScreenRedraw::new(core.ui_borrow()).draw_client(client, None, DrawFlags::ALL);
        let before = fixture
            .tty_bytes(0)
            .len();
        let old = mux.with_registry_mut(|registry| {
            let pane = registry
                .pane(floating)
                .unwrap();
            let old = Rect {
                origin: pane.position(),
                size: pane.size(),
            };
            registry
                .window_mut(window)
                .unwrap()
                .layout_mut()
                .set_xoff(cell, 7);
            old
        });
        fix_panes(core.server_borrow(), window, None);
        let mut fx = crate::mux::MuxEffects::new();
        Windows::new(mux).redraw_floating_pane(floating, old, &mut fx);
        crate::server::mux_effects::flush(core.server_borrow(), &mut fx);
        ScreenRedraw::new(core.ui_borrow()).damage(client);
        let bytes = fixture.tty_bytes(0);
        let damage = &bytes[before..];
        assert!(
            damage
                .windows(5)
                .any(|bytes| bytes == b"FLOAT")
        );
        assert!(
            !damage
                .windows(9)
                .any(|bytes| bytes == b"UNTOUCHED")
        );
        mux.with_registry(|registry| {
            assert!(
                !registry
                    .window(window)
                    .unwrap()
                    .damage()
                    .is_empty()
            )
        });
    }

    #[test]
    fn offset_pane_prompt_draws_source_columns_on_its_only_row() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::ui::pane::prompt::PanePrompt;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{Prompt, PromptKind};
        use std::rc::Rc;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let ui = core.ui_borrow();
        let client = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys()[0]);
        let prompt = Prompt::new(
            ui.prompt(),
            PromptOptions {
                prompt: b"0123456789"
                    .as_slice()
                    .into(),
                continuation: Some(crate::app::test_support::inert_prompt_continuation()),
                ..PromptOptions::from_options(
                    core.format_borrow(),
                    crate::config::options::OptionOwner::GlobalSession,
                )
            },
        );
        ui.with_pane_ui_mut(fixture.pane(), |ui| {
            let _ = ui.install_prompt(prompt, Rc::new(PanePrompt::new(Some(client), PromptKind::default())));
        });
        let mut scene = ScreenRedraw::new(ui)
            .make_scene(client)
            .unwrap();
        let mut offset_scene = RedrawScene::new(RedrawSceneInit {
            client: scene.client(),
            window: scene.window(),
            generation: scene.generation(),
            menu_geometry: scene.menu_geometry(),
            inside_cell: scene.inside_cell(),
            outside_cell: scene.outside_cell(),
            sx: 17,
            sy: scene.sy(),
            ox: 3,
            oy: scene.oy(),
        });
        *offset_scene.lines_mut() = std::mem::take(scene.lines_mut());

        RedrawContext::new(ui, &offset_scene).draw_pane_prompt(fixture.pane());

        let output = fixture.tty_bytes(0);
        assert!(
            output
                .windows(7)
                .any(|bytes| bytes == b"3456789"),
            "clipped prompt: {output:?}"
        );
    }

    mod draw_flags {
        use super::*;

        /// Given combined draw flags, when logged, then labels keep their ordering and the full-redraw marker.
        #[test]
        fn labels_keep_order_and_full_redraw_marker() {
            // When / Then
            assert_eq!(DrawFlags::empty().log_labels(), b"");
            assert_eq!(
                (DrawFlags::STATUS | DrawFlags::SCROLLBAR | DrawFlags::PANE).log_labels(),
                b"status pane scrollbar"
            );
            assert_eq!(DrawFlags::ALL.log_labels(), b"status pane border pane-status scrollbar menu all");
            assert_eq!(
                (DrawFlags::STATUS
                    | DrawFlags::PANE
                    | DrawFlags::BORDER
                    | DrawFlags::PANE_STATUS
                    | DrawFlags::SCROLLBAR
                    | DrawFlags::MENU)
                    .log_labels(),
                b"status pane border pane-status scrollbar menu"
            );
        }
    }

    mod scrollbar {
        use super::*;

        /// Redraw reads the current copy viewport at each draw, not the base extent or a scene snapshot.
        #[test]
        fn redraw_reads_the_live_copy_offset() {
            use crate::command::interaction::mode::copy::window_copy_pageup;
            use crate::emulator::grid::GridFlags;
            use crate::emulator::test_support::input::PaneFixture;
            use crate::language::Args;
            use crate::ui::mode::copy::WINDOW_COPY_MODE;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let pane = fixture.pane();
            core.mux_borrow()
                .screens()
                .with_pane_mut(pane, |screens| {
                    let grid = screens
                        .base_mut()
                        .grid_mut();
                    grid.set_history_limit(20);
                    grid.insert_grid_flags(GridFlags::HISTORY);
                });
            fixture.parse(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n11\r\n12\r\n13\r\n14");
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            let scene = ScreenRedraw::new(core.ui_borrow())
                .make_scene(client)
                .unwrap();
            let context = RedrawContext::new(core.ui_borrow(), &scene);
            let data = RedrawScrollbarCell {
                pane: Some(pane),
                y: 0,
                height: 5,
                left: false,
                overlay: false,
            };
            assert_eq!(context.scrollbar_slider(data), ScrollbarSlider::new(5, 15, None));

            let mut arguments = Args::default();
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                &WINDOW_COPY_MODE,
                None,
                None,
                Some(&mut arguments),
            ));
            assert_eq!(context.scrollbar_slider(data), ScrollbarSlider::new(5, 15, Some(10)));
            window_copy_pageup(core.command_borrow(), pane, 0);
            assert_eq!(context.scrollbar_slider(data), ScrollbarSlider::new(5, 15, Some(7)));
            window_copy_pageup(core.command_borrow(), pane, 0);
            assert_eq!(context.scrollbar_slider(data), ScrollbarSlider::new(5, 15, Some(4)));
            crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
            assert_eq!(context.scrollbar_slider(data), ScrollbarSlider::new(5, 15, None));
        }

        /// Given a fractional copy offset, when drawing its slider, then C rounding and clipping are preserved.
        #[test]
        fn fractional_offsets_round_down_and_clip_to_the_last_row() {
            // When / Then
            assert_eq!(
                ScrollbarSlider::new(6, 10, Some(3)),
                Some(ScrollbarSlider {
                    y: 2,
                    height: 3
                })
            );
            assert_eq!(
                ScrollbarSlider::new(6, 10, Some(10)),
                Some(ScrollbarSlider {
                    y: 5,
                    height: 3
                })
            );
            assert_eq!(
                ScrollbarSlider::new(1, 100, None),
                Some(ScrollbarSlider {
                    y: 0,
                    height: 1
                })
            );
        }

        /// Given live history or a copy offset, when calculating the slider, then its minimum size and endpoint agree.
        #[test]
        fn history_and_copy_offsets_keep_slider_bounds() {
            // Given / When / Then
            assert_eq!(ScrollbarSlider::new(5, 0, None), None);
            assert_eq!(
                ScrollbarSlider::new(5, 100, None),
                Some(ScrollbarSlider {
                    y: 4,
                    height: 1
                })
            );
            assert_eq!(
                ScrollbarSlider::new(5, 100, Some(0)),
                Some(ScrollbarSlider {
                    y: 0,
                    height: 1
                })
            );
            assert_eq!(
                ScrollbarSlider::new(5, 5, None),
                Some(ScrollbarSlider {
                    y: 0,
                    height: 5
                })
            );
        }
    }

    mod scene_building {
        use super::*;
        use crate::client::test_support::{register_test_client, register_test_client_with_flags};

        /// Given an unattached client, when a screen redraw is requested, then no scene is cached.
        #[test]
        fn unattached_clients_skip_screen_redraw() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"unattached");
            // When
            ScreenRedraw::new(core.ui_borrow()).screen(client);
            // Then
            assert!(
                core.ui_borrow()
                    .with_client_view(client, |view| {
                        view.redraw_scene()
                            .is_none()
                    })
                    .unwrap()
            );
        }

        /// Given a suspended client without a session, when building a scene, then no model traversal occurs.
        #[test]
        fn suspended_clients_do_not_build_a_scene() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client_with_flags(&core, b"suspended-redraw", ClientFlags::SUSPENDED);
            // When
            let scene = ScreenRedraw::new(core.ui_borrow()).make_scene(key);
            // Then
            assert!(scene.is_none());
        }

        /// Menu geometry and fill cells are sampled once; later UI mutations cannot rewrite a built scene.
        #[test]
        fn menu_and_fill_cells_remain_scene_snapshots() {
            use crate::emulator::test_support::input::PaneFixture;
            use crate::kernel::border::BoxLines;
            use crate::kernel::cell::GRID_DEFAULT_CELL;
            use crate::kernel::geometry::Size;
            use crate::server::window_menu::display_menu as menu_display;
            use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap();
                    (
                        client,
                        window
                            .key()
                            .unwrap(),
                    )
                });
            assert_eq!(
                menu_display(
                    core.server_borrow(),
                    Menu::new(
                        core.mux_borrow()
                            .widths(),
                        b"menu"
                    ),
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::empty(),
                        starting_choice: -1,
                        event: None,
                        position: Point {
                            x: 6,
                            y: 2
                        },
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    },
                ),
                Some(())
            );
            let inside = Cell {
                character: Utf8Char::from_byte(b'i'),
                ..GRID_DEFAULT_CELL
            };
            let outside = Cell {
                character: Utf8Char::from_byte(b'o'),
                ..GRID_DEFAULT_CELL
            };
            let area = core
                .ui_borrow()
                .with_window_ui_mut(window, |ui| {
                    ui.set_border_cells(inside, outside);
                    ui.menu()
                        .unwrap()
                        .area()
                })
                .unwrap();
            let scene = ScreenRedraw::new(core.ui_borrow())
                .make_scene(client)
                .unwrap();
            assert_eq!(scene.menu_geometry(), Some(area));
            assert_eq!((scene.inside_cell(), scene.outside_cell()), (inside, outside));
            let spans = &scene.lines()[area
                .origin
                .y as usize]
                .spans[RedrawSpanKind::Menu as usize];
            let first = spans
                .first()
                .unwrap();
            assert_eq!(
                (first.x, first.width),
                (
                    area.origin
                        .x,
                    area.size
                        .width
                )
            );
            assert!(
                first.data
                    == RedrawSpanContent::Menu(RedrawMenuCell {
                        px: 0,
                        py: 0
                    })
            );

            let resized_area = core
                .ui_borrow()
                .with_window_ui_mut(window, |ui| {
                    ui.set_border_cells(outside, inside);
                    let menu = ui
                        .menu_mut()
                        .as_deref_mut()
                        .unwrap();
                    menu.resize(Size {
                        width: 4,
                        height: 2,
                    });
                    menu.area()
                })
                .unwrap();

            assert_ne!(resized_area, area);
            assert_eq!(scene.menu_geometry(), Some(area));
            assert_eq!((scene.inside_cell(), scene.outside_cell()), (inside, outside));
            assert_eq!(
                (first.x, first.width),
                (
                    area.origin
                        .x,
                    area.size
                        .width
                )
            );
        }

        /// Given a viewport beyond the window, when initialized, then outside cells remain separate from empty cells.
        #[test]
        fn clipped_viewports_preserve_inside_and_outside_cells() {
            // Given
            let viewport = SceneViewport {
                window_width: 3,
                window_height: 2,
                ox: 2,
                oy: 1,
                sx: 3,
                sy: 2,
            };
            // When
            let build = RedrawBuildContext::new(viewport, 0);
            // Then
            assert!(build.cells[0] == RedrawSpanContent::Empty);
            assert!(
                build.cells[1..]
                    .iter()
                    .all(|cell| *cell == RedrawSpanContent::Outside)
            );
        }
    }

    mod border_positions {
        use super::*;

        /// Given separated status spans, when traversed left to right, then cells follow the half-open spans.
        #[test]
        fn spans_select_junctions_and_gaps_select_horizontal_cells() {
            // Given
            let spans =
                [status_span(1, 2, BorderCellType::UpLeft), status_span(5, 1, BorderCellType::DownRight)];
            let mut remaining = spans.as_slice();
            let expected = [
                BorderCellType::Horizontal,
                BorderCellType::UpLeft,
                BorderCellType::UpLeft,
                BorderCellType::Horizontal,
                BorderCellType::Horizontal,
                BorderCellType::DownRight,
                BorderCellType::Horizontal,
            ];
            for (column, expected) in expected
                .into_iter()
                .enumerate()
            {
                // When
                let selected = redraw_get_status_border_cell_type(&mut remaining, column as u32);
                // Then
                assert_eq!(selected, expected, "column {column}");
            }
        }
    }

    #[test]
    fn border_masks_keep_the_upstream_junction_mapping() {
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
            assert_eq!(BorderMask(mask as i32).cell_type(), expected);
        }
    }

    #[test]
    fn scrollbar_extent_keeps_overlay_inside_and_reserved_space_outside() {
        assert_eq!(
            ScrollbarExtent::new(10, 20, 3, true, true),
            ScrollbarExtent {
                start: 10,
                end: 12
            }
        );
        assert_eq!(
            ScrollbarExtent::new(10, 20, 3, false, true),
            ScrollbarExtent {
                start: 27,
                end: 29
            }
        );
        assert_eq!(
            ScrollbarExtent::new(10, 20, 3, true, false),
            ScrollbarExtent {
                start: 7,
                end: 9
            }
        );
        assert_eq!(
            ScrollbarExtent::new(10, 20, 3, false, false),
            ScrollbarExtent {
                start: 30,
                end: 32
            }
        );
        assert_eq!(
            ScrollbarExtent::new(-2, 20, 3, true, false),
            ScrollbarExtent {
                start: -5,
                end: -3
            }
        );
    }

    fn status_span(offset: u32, width: u32, cell_type: BorderCellType) -> RedrawSpan {
        RedrawSpan {
            x: offset,
            width,
            data: RedrawSpanContent::Status(RedrawStatusCell {
                pane: None,
                offset,
                cell_type,
            }),
        }
    }

    #[test]
    fn border_left_of_window_and_scrolled_off_client_is_not_drawn() {
        assert_eq!(redraw_visible_axis(-1, 80, 0, 20), None);
        assert_eq!(redraw_visible_axis(0, 80, 5, 20), None);
        assert_eq!(redraw_visible_axis(5, 80, 5, 20), Some(0));
        assert_eq!(redraw_visible_axis(25, 80, 5, 20), None);
    }

    #[test]
    fn redraw_line_spans_start_empty_and_keep_append_order() {
        let line = RedrawLine::default();
        assert!(
            line.spans
                .iter()
                .all(Vec::is_empty)
        );

        let spans = [status_span(0, 2, BorderCellType::UpLeft), status_span(4, 3, BorderCellType::DownRight)];
        assert_eq!(
            spans
                .iter()
                .map(|span| span.x)
                .collect::<Vec<_>>(),
            [0, 4]
        );

        let mut remaining = spans.as_slice();
        assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 0), BorderCellType::UpLeft);
        assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 2), BorderCellType::Horizontal);
        assert_eq!(remaining.len(), 1);
        assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 4), BorderCellType::DownRight);
        let mut empty = &[][..];
        assert_eq!(redraw_get_status_border_cell_type(&mut empty, 0), BorderCellType::Horizontal);
    }

    #[test]
    fn adjacent_spans_merge_by_payload_and_arrows_remain_single_cells() {
        let left = status_span(0, 1, BorderCellType::Horizontal);
        let right = status_span(1, 1, BorderCellType::Horizontal);
        assert!(
            left.data
                .joins(right.data)
        );
        assert!(
            !left
                .data
                .joins(status_span(2, 1, BorderCellType::Horizontal).data)
        );
        assert!(
            !left
                .data
                .joins(RedrawSpanContent::Outside)
        );
        let mut border = RedrawBorderCell::empty();
        assert!(RedrawSpanContent::Border(border).joins(RedrawSpanContent::Border(border)));
        border.is_arrow = true;
        assert!(!RedrawSpanContent::Border(border).joins(RedrawSpanContent::Border(border)));
    }

    #[test]
    fn scrollbar_slider_matches_normal_history_and_copy_offset() {
        assert_eq!(
            ScrollbarSlider::new(10, 20, None),
            Some(ScrollbarSlider {
                y: 5,
                height: 5
            })
        );
        assert_eq!(
            ScrollbarSlider::new(10, 20, Some(4)),
            Some(ScrollbarSlider {
                y: 2,
                height: 5
            })
        );
        assert_eq!(
            ScrollbarSlider::new(10, 1000, None),
            Some(ScrollbarSlider {
                y: 9,
                height: 1
            })
        );
        assert_eq!(ScrollbarSlider::new(10, 0, None), None);
    }
}

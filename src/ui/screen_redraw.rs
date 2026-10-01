#![allow(unsafe_code)]

use crate::app::core::CoreState;
use crate::app::log::{LogBytes, log_get_level};
use crate::app::server::{marked_pane_state, server_is_marked};
use crate::app::server_client::{dispatch_client_tty_output, server_client_draw_overlay};
use crate::config::options::number as option_number;
pub use crate::format::FormatTree;
use crate::geometry::{Point, Rect};
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, WindowKey};

pub use crate::mux::window::{LayoutCellKind, Pane, PaneBorderLines, Window};
use crate::mux::window::{window_pane_get_pane_status, window_pane_mode};
use crate::terminal::grid::{Cell, CellAttributes};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_clear_dirty, screen_write_stop_sync};
use crate::terminal::tty::TtyPaneStyle;
use crate::terminal::tty::{TtyCellStyle, TtyClip, TtyOutputCommand};
use crate::terminal::tty_draw::TtyDrawingScreen;
use crate::terminal::utf8::Utf8Char;
use crate::ui::menu::{menu_styles, menu_update};
pub use crate::ui::prompt::PromptDrawContext;
use crate::ui::status_view::StatusView;
use crate::ui::window_border::WindowBorder;
use crate::ui::window_copy::window_copy_get_current_offset;
use std::ptr;

pub struct RedrawScene {
    client: ClientKey,
    window: Option<WindowKey>,
    lines: Vec<RedrawLine>,
    pub generation: u64,
    pub sx: u32,
    pub sy: u32,
    pub ox: u32,
    pub oy: u32,
}
#[derive(Default)]
pub struct RedrawLine {
    spans: [Vec<RedrawSpan>; REDRAW_SPAN_TYPES],
}
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct RedrawSpan {
    pub x: u32,
    pub width: u32,
    pub data: RedrawSpanContent,
}
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum RedrawSpanContent {
    Pane(RedrawPaneCell),
    Outside,
    Empty,
    Status(RedrawStatusCell),
    Border(RedrawBorderCell),
    Scrollbar(RedrawScrollbarCell),
    Menu(RedrawMenuCell),
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawMenuCell {
    pub px: u32,
    pub py: u32,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawScrollbarCell {
    pub pane: Option<PaneKey>,
    pub y: u32,
    pub height: u32,
    pub left: bool,
    pub overlay: bool,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawStatusCell {
    pub pane: Option<PaneKey>,
    pub offset: u32,
    pub cell_type: BorderCellType,
}
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct RedrawBorderCell {
    pub top_pane: Option<PaneKey>,
    pub bottom_pane: Option<PaneKey>,
    pub left_pane: Option<PaneKey>,
    pub right_pane: Option<PaneKey>,
    pub style_pane: Option<PaneKey>,
    pub cell_type: BorderCellType,
    pub cell_mask: i32,
    pub top_lines: PaneBorderLines,
    pub bottom_lines: PaneBorderLines,
    pub left_lines: PaneBorderLines,
    pub right_lines: PaneBorderLines,
    pub is_arrow: bool,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RedrawPaneCell {
    pub pane: Option<PaneKey>,
    pub px: u32,
    pub py: u32,
}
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

#[derive(Copy, Clone)]
pub struct RedrawContext<'a> {
    core: &'a CoreState,
    client: ClientKey,
    scene: &'a RedrawScene,
    active_pane: Option<PaneKey>,
    marked_pane: Option<PaneKey>,
    pub status_lines: u32,
    pub pane_lines: PaneBorderLines,
    pub default_gc: Cell,
    status_top: bool,
    isolates: bool,
    default_set: bool,
}
struct RedrawBuildContext {
    viewport: SceneViewport,
    ind: i32,
    cells: Vec<RedrawSpanContent>,
}

#[derive(Clone, Copy)]
struct ScenePane {
    key: PaneKey,
    xoff: i32,
    yoff: i32,
    sx: u32,
    sy: u32,
}

impl From<&Pane> for ScenePane {
    fn from(pane: &Pane) -> Self {
        Self {
            key: pane.model_key(),
            xoff: pane.xoff,
            yoff: pane.yoff,
            sx: pane.sx,
            sy: pane.sy,
        }
    }
}

impl RedrawBorderCell {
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
    fn contains_pane(&self, pane: PaneKey) -> bool {
        let pane = Some(pane);
        self.top_pane == pane || self.bottom_pane == pane || self.left_pane == pane || self.right_pane == pane
    }

    fn style_owner(&self, active: Option<PaneKey>) -> Option<PaneKey> {
        if self
            .style_pane
            .is_some()
        {
            return self.style_pane;
        }
        if let Some(active) = active {
            if self.contains_pane(active) {
                return Some(active);
            }
        }
        for pane in [self.top_pane, self.bottom_pane, self.left_pane, self.right_pane] {
            if pane.is_some() {
                return pane;
            }
        }
        None
    }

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollbarExtent {
    start: i32,
    end: i32,
}

impl ScrollbarExtent {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BorderMask(i32);

impl BorderMask {
    fn cell_type(self) -> BorderCellType {
        match self.0 {
            15 => CELL_LRUD,
            7 => CELL_LRU,
            11 => CELL_LRD,
            3 | REDRAW_BORDER_L | REDRAW_BORDER_R => CELL_LR,
            13 => CELL_ULD,
            5 => CELL_LU,
            9 => CELL_LD,
            14 => CELL_URD,
            6 => CELL_RU,
            10 => CELL_RD,
            12 | REDRAW_BORDER_U | REDRAW_BORDER_D => CELL_UD,
            _ => CELL_NONE,
        }
    }
}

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
    fn position(self, wx: i32, wy: i32) -> Option<(u32, u32)> {
        let x = redraw_visible_axis(wx, self.window_width, self.ox, self.sx)?;
        let y = redraw_visible_axis(wy, self.window_height, self.oy, self.sy)?;
        Some((x, y))
    }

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

fn border_indicator_layout(window: &Window, registry: &ModelRegistry) -> Option<LayoutCellKind> {
    let mut count = 0;
    let mut kind = None;
    for key in &window.panes {
        let pane = registry
            .pane(*key)
            .expect("window pane disappeared during scene build");
        let Some(cell) = pane.layout_cell() else { continue };
        if window
            .layout
            .is_floating(cell)
        {
            continue;
        }
        count += 1;
        let parent = window
            .layout
            .parent(cell)?;
        if count > 2 {
            return None;
        }
        kind = Some(
            window
                .layout
                .kind(parent),
        );
    }
    if count == 2 { kind } else { None }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum BorderCellType {
    Vertical = 1,
    Horizontal = 2,
    DownRight = 3,
    DownLeft = 4,
    UpRight = 5,
    UpLeft = 6,
    DownTee = 7,
    UpTee = 8,
    RightTee = 9,
    LeftTee = 10,
    Cross = 11,
    None = 12,
}
const CELL_UD: BorderCellType = BorderCellType::Vertical;
const CELL_LR: BorderCellType = BorderCellType::Horizontal;
const CELL_RD: BorderCellType = BorderCellType::DownRight;
const CELL_LD: BorderCellType = BorderCellType::DownLeft;
const CELL_RU: BorderCellType = BorderCellType::UpRight;
const CELL_LU: BorderCellType = BorderCellType::UpLeft;
const CELL_LRD: BorderCellType = BorderCellType::DownTee;
const CELL_LRU: BorderCellType = BorderCellType::UpTee;
const CELL_URD: BorderCellType = BorderCellType::RightTee;
const CELL_ULD: BorderCellType = BorderCellType::LeftTee;
const CELL_LRUD: BorderCellType = BorderCellType::Cross;
const CELL_NONE: BorderCellType = BorderCellType::None;
pub const PANE_BORDER_COLOUR: i32 = 1;
pub const PANE_BORDER_ARROWS: i32 = 2;
pub const PANE_BORDER_BOTH: i32 = 3;
pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const PANE_STATUS_OFF: i32 = 0;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;

pub const REDRAW_SPAN_TYPES: usize = 7;
pub const REDRAW_BORDER_L: i32 = 1;
pub const REDRAW_BORDER_R: i32 = 2;
pub const REDRAW_BORDER_U: i32 = 4;
pub const REDRAW_BORDER_D: i32 = 8;
pub const REDRAW_PANE: i32 = 1;
pub const REDRAW_OUTSIDE: i32 = 2;
pub const REDRAW_EMPTY: i32 = 4;
pub const REDRAW_PANE_BORDER: i32 = 8;
pub const REDRAW_PANE_STATUS: i32 = 0x10;
pub const REDRAW_PANE_SCROLLBAR: i32 = 0x20;
pub const REDRAW_STATUS: i32 = 0x40;
pub const REDRAW_MENU: i32 = 0x80;
pub const REDRAW_OVERLAY: i32 = 0x100;
pub const REDRAW_ALL: i32 = 0x7fffffff;
pub const REDRAW_START_ISOLATE: &[u8] = b"\xe2\x81\xa6";
pub const REDRAW_END_ISOLATE: &[u8] = b"\xe2\x81\xa9";
fn redraw_flags_to_string(flags: i32) -> Vec<u8> {
    let mut labels: Vec<&[u8]> = Vec::new();
    if flags & REDRAW_STATUS != 0 {
        labels.push(b"status");
    }
    if flags & REDRAW_PANE != 0 {
        labels.push(b"pane");
    }
    if flags & REDRAW_PANE_BORDER != 0 {
        labels.push(b"border");
    }
    if flags & REDRAW_PANE_STATUS != 0 {
        labels.push(b"pane-status");
    }
    if flags & REDRAW_PANE_SCROLLBAR != 0 {
        labels.push(b"scrollbar");
    }
    if flags & REDRAW_MENU != 0 {
        labels.push(b"menu");
    }
    if flags & REDRAW_OVERLAY != 0 {
        labels.push(b"overlay");
    }
    if flags == REDRAW_ALL {
        labels.push(b"all");
    }
    let mut message = Vec::new();
    for (index, label) in labels
        .iter()
        .enumerate()
    {
        if index != 0 {
            message.push(b' ');
        }
        message.extend_from_slice(label);
    }
    message
}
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

    fn cell_mut(&mut self, x: u32, y: u32) -> &mut RedrawSpanContent {
        &mut self.cells[y as usize
            * self
                .viewport
                .sx as usize
            + x as usize]
    }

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

    fn mark_border_cell(
        &mut self,
        wx: i32,
        wy: i32,
        pane: &ScenePane,
        top_owner: bool,
        bottom_owner: bool,
        mask: i32,
        lines: PaneBorderLines,
        floating: bool,
    ) {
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

    fn mark_border_status(&mut self, pane: &ScenePane, status: i32, right: i32, top: i32, bottom: i32) {
        if status == PANE_STATUS_OFF {
            return;
        }
        let wy = if status == PANE_STATUS_TOP { top } else { bottom };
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
            {
                if let RedrawSpanContent::Border(border) = self.cell_mut(x, y) {
                    border.is_arrow = true;
                }
            }
        }
    }

    fn mark_pane_borders(
        &mut self,
        pane: &ScenePane,
        lines: PaneBorderLines,
        status: i32,
        floating: bool,
        scrollbar_width: i32,
        scrollbar_left: bool,
    ) {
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
            if status == PANE_STATUS_TOP
                && bottom
                    < self
                        .viewport
                        .window_height as i32
            {
                mark_bottom = false;
            } else if status == PANE_STATUS_BOTTOM {
                mark_top = false;
            }
        }
        for (wy, marked, top_owner, bottom_owner) in
            [(top, mark_top, false, true), (bottom, mark_bottom, true, false)]
        {
            if !marked {
                continue;
            }
            for wx in left..=right {
                let mask =
                    if wx > left { REDRAW_BORDER_L } else { 0 } | if wx < right { REDRAW_BORDER_R } else { 0 };
                self.mark_border_cell(wx, wy, pane, top_owner, bottom_owner, mask, lines, floating);
            }
        }
        for (wx, marked) in [(left, mark_left), (right, mark_right)] {
            if !marked {
                continue;
            }
            for wy in top..=bottom {
                let mask =
                    if wy > top { REDRAW_BORDER_U } else { 0 } | if wy < bottom { REDRAW_BORDER_D } else { 0 };
                self.mark_border_cell(wx, wy, pane, false, false, mask, lines, floating);
            }
        }
        self.mark_border_status(pane, status, right, top, bottom);
        self.mark_border_arrows(pane, left, right, top, bottom);
    }

    fn mark_two_pane_colours(&mut self, kind: Option<LayoutCellKind>) {
        if !matches!(self.ind, PANE_BORDER_COLOUR | PANE_BORDER_BOTH) {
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
}

impl RedrawSpanContent {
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

fn redraw_make_scene(core: &CoreState, client_key: ClientKey) -> Option<Box<RedrawScene>> {
    let suspended = core.with_registry(|registry| {
        registry
            .client(client_key)
            .is_none_or(|client| {
                client
                    .flags
                    .contains(crate::app::server_client::ClientFlags::SUSPENDED)
            })
    });
    if suspended {
        return None;
    }
    let status_lines = StatusView::new(core).line_size(client_key);
    let (
        window_key,
        window_id,
        generation,
        window_width,
        window_height,
        scrollbar_position,
        pane_keys,
        view,
        layout,
        menu_geometry,
    ) = core.with_registry(|registry| {
        let client = registry.client(client_key)?;
        let window = registry.client_current_window(client_key)?;
        let view = redraw_get_window_offset(
            client
                .tty
                .viewport()
                .area,
            client
                .tty
                .width,
            client
                .tty
                .height,
            status_lines,
        );
        Some((
            window
                .key
                .expect("redraw window missing key"),
            window
                .id
                .get(),
            window.redraw_scene_generation,
            window.sx,
            window.sy,
            window.sb_pos,
            window
                .z_order
                .clone(),
            view,
            border_indicator_layout(window, registry),
            window
                .menu
                .as_deref()
                .map(|menu| menu.area()),
        ))
    })?;
    let (ox, oy, sx, sy) = (
        view.origin
            .x,
        view.origin
            .y,
        view.size
            .width,
        view.size
            .height,
    );
    let owner = crate::config::options::OptionOwner::Window(window_key);
    let ind = option_number(core, owner, b"pane-border-indicators") as i32;
    let viewport = SceneViewport {
        window_width,
        window_height,
        ox,
        oy,
        sx,
        sy,
    };
    let mut context = RedrawBuildContext::new(viewport, ind);
    core.with_registry(|registry| {
        crate::log_debug!(
            "{}: building @{} scene ({}x{} {},{}; generation {})",
            LogBytes(
                registry
                    .client(client_key)
                    .expect("redraw client")
                    .name()
            ),
            window_id,
            sx,
            sy,
            ox,
            oy,
            generation
        )
    });
    for key in pane_keys
        .iter()
        .rev()
    {
        let facts = core.with_registry(|registry| {
            let pane = registry
                .pane(*key)
                .expect("scene pane disappeared");
            let window = registry
                .window_storage(window_key)
                .expect("scene window disappeared");
            if !pane.is_visible(window) {
                return None;
            }
            let overlay = pane.scrollbar_overlay(window, registry);
            let mut scrollbar_width = 0;
            if pane.scrollbar_visible(window, registry) {
                scrollbar_width = pane
                    .scrollbar_style
                    .scrollbar_width()
                    + pane
                        .scrollbar_style
                        .scrollbar_pad();
                if overlay && scrollbar_width > pane.sx as i32 {
                    scrollbar_width = pane
                        .scrollbar_style
                        .scrollbar_width()
                        .min(pane.sx as i32);
                }
            }
            let floating = pane.is_floating(&window.layout);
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
        let status = window_pane_get_pane_status(core, *key);
        let lines = PaneBorderLines(option_number(core, line_owner, b"pane-border-lines") as u32);
        let scrollbar_left = scrollbar_width != 0 && scrollbar_position == PANE_SCROLLBARS_LEFT;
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
    context.mark_two_pane_colours(layout);
    if let Some(area) = menu_geometry {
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
    let mut scene = Box::new(RedrawScene {
        client: client_key,
        window: Some(window_key),
        lines: Vec::with_capacity(sy as usize),
        generation,
        sx,
        sy,
        ox,
        oy,
    });
    for y in 0..sy {
        let mut line = RedrawLine::default();
        let start = y as usize * sx as usize;
        let cells = &context.cells[start..start + sx as usize];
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
        scene
            .lines
            .push(line);
    }
    core.with_registry(|registry| {
        crate::log_debug!(
            "{}: finished building @{} scene",
            LogBytes(
                registry
                    .client(client_key)
                    .expect("redraw client")
                    .name()
            ),
            window_id
        )
    });
    Some(scene)
}

pub fn redraw_invalidate_scene(window: &mut Window) {
    // Wraps like C: this generation is a modular invalidation token, not a size.
    window.redraw_scene_generation = window
        .redraw_scene_generation
        .wrapping_add(1);
}
pub fn redraw_invalidate_all_scenes(core: &CoreState) {
    core.with_registry_mut(|registry| {
        let mut key = registry.first_window_key();
        while let Some(current) = key {
            let window = registry
                .window_mut(current)
                .expect("indexed window");
            let id = window.id;
            redraw_invalidate_scene(window);
            key = registry.next_window_key(id);
        }
    });
}
/// Client scene ownership and redraw ordering over one borrowed role root.
#[derive(Clone, Copy)]
pub(crate) struct ScreenRedraw<'a> {
    core: &'a CoreState,
}

impl<'a> ScreenRedraw<'a> {
    /// Borrows the role root for one redraw call chain.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    fn take_client_redraw_scene(&self, client_key: ClientKey) -> Option<Box<RedrawScene>> {
        let core = self.core;
        let mut scene = core.with_registry_mut(|registry| {
            let client = registry.client_mut(client_key)?;
            Some(
                client
                    .redraw_scene
                    .take(),
            )
        })?;
        let status_lines = StatusView::new(core).line_size(client_key);
        let (view, window_key, generation) = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            let window = registry.client_current_window(client_key)?;
            Some((
                redraw_get_window_offset(
                    client
                        .tty
                        .viewport()
                        .area,
                    client
                        .tty
                        .width,
                    client
                        .tty
                        .height,
                    status_lines,
                ),
                window.key,
                window.redraw_scene_generation,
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
            Some(scene) if scene.window != window_key => Some(b"window changed".as_slice()),
            Some(scene) if scene.generation != generation => Some(b"generation changed".as_slice()),
            Some(scene) if scene.ox != offset_x || scene.oy != offset_y => Some(b"offset changed".as_slice()),
            Some(scene) if scene.sx != width || scene.sy != height => Some(b"size changed".as_slice()),
            Some(_) => None,
        };
        if let Some(reason) = reason {
            core.with_registry(|registry| {
                crate::log_debug!(
                    "{}: @{} scene invalid: {}",
                    LogBytes(
                        registry
                            .client(client_key)
                            .expect("redraw client")
                            .name()
                    ),
                    registry
                        .window_storage(window_key.expect("redraw window"))
                        .expect("redraw window")
                        .id
                        .get(),
                    LogBytes(reason),
                )
            });
            scene = redraw_make_scene(core, client_key);
        }
        scene
    }

    fn restore_client_redraw_scene(&self, client_key: ClientKey, scene: Box<RedrawScene>) {
        let mut scene = Some(scene);
        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(client_key) else {
                    return;
                };
                if client
                    .redraw_scene()
                    .is_none()
                {
                    client.redraw_scene = scene.take();
                }
            });
    }
}
impl<'a> RedrawContext<'a> {
    fn new(core: &'a CoreState, scene: &'a RedrawScene) -> Self {
        let client_key = scene.client;
        let (session_key, winlink_key, active_pane, isolates) = core.with_registry(|registry| {
            let client = registry
                .client(client_key)
                .expect("redraw client");
            let session_key = client
                .session_key()
                .expect("redraw client session");
            let session = registry
                .session(session_key)
                .expect("redraw session");
            let winlink_key = session.current_key();
            let winlink = registry
                .winlink(winlink_key.expect("redraw current winlink"))
                .expect("redraw winlink");
            let window = registry
                .window_storage(
                    winlink
                        .window_key()
                        .expect("redraw window key"),
                )
                .expect("redraw window");
            let isolates = client
                .flags
                .contains(crate::app::server_client::ClientFlags::UTF8)
                && client
                    .tty
                    .term()
                    .has(crate::terminal::tty::TtyCode::TTYC_BIDI);
            (session_key, winlink_key, window.active_key(), isolates)
        });
        let marked = marked_pane_state(core);
        let marked_pane = if server_is_marked(core, Some(session_key), winlink_key, marked.pane_key()) != 0 {
            marked.pane_key()
        } else {
            None
        };
        let status_top =
            option_number(core, crate::config::options::OptionOwner::Session(session_key), b"status-position")
                == 0;
        let status_lines = StatusView::new(core).line_size(client_key);
        Self {
            core,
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

    fn terminal_row(&self, row: u32) -> u32 {
        if self.status_top { self.status_lines + row } else { row }
    }

    fn draw_pane_span(&self, span: &RedrawSpan, data: RedrawPaneCell, x: u32, y: u32, width: u32) {
        let key = data
            .pane
            .expect("pane span key");
        let (defaults, dim) = TtyPaneStyle::new(self.core, key).colours();
        let (screen, palette, hyperlinks) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("pane span owner");
                pane.with_screen(|screen| {
                    (
                        TtyDrawingScreen::capture(screen, data.py, data.py),
                        pane.palette
                            .clone(),
                        screen
                            .hyperlinks
                            .clone(),
                    )
                })
            });
        let style = TtyCellStyle::new(&defaults, Some(&palette), dim, hyperlinks.as_ref());
        let px = data.px + (x - span.x);
        dispatch_client_tty_output(
            self.core,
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

    fn default_border_style(&mut self) -> (Cell, PaneBorderLines) {
        if !self.default_set {
            let owner = crate::config::options::OptionOwner::Window(
                self.scene
                    .window
                    .expect("redraw missing window"),
            );
            let mut formats =
                FormatTree::new_for_keys(self.core, crate::format::FormatContext::Jobs, None, None, 0, 0);
            formats.defaults_by_key(Some(self.client), None, None, None);
            let style = self
                .core
                .options(owner)
                .style(b"pane-border-style", Some(&mut formats));
            self.default_gc = style
                .unwrap_or_default()
                .cell;
            self.pane_lines = PaneBorderLines(option_number(self.core, owner, b"pane-border-lines") as u32);
            self.default_set = true;
        }
        (self.default_gc, self.pane_lines)
    }

    fn draw_border_span(&mut self, span: &RedrawSpan, x: u32, y: u32, width: u32) {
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
            cell = WindowBorder::new(self.core).pane_border_style(owner, self.client);
            let lines = self
                .core
                .panes()
                .pane_border_lines(owner);
            let index = if lines == PaneBorderLines::PANE_LINES_NUMBER && cell_type != BorderCellType::None {
                let window_key = self
                    .core
                    .with_registry(|registry| {
                        registry
                            .pane(owner)
                            .expect("border pane")
                            .window_key()
                            .expect("border pane missing window")
                    });
                let base = option_number(
                    self.core,
                    crate::config::options::OptionOwner::Window(window_key),
                    b"pane-base-index",
                ) as u32;
                self.core
                    .with_registry(|registry| {
                        registry
                            .window_storage(window_key)
                            .expect("border window")
                            .pane_index(owner, base)
                    })
            } else {
                None
            };
            cell.set_border_character(lines, cell_type, index);
        } else {
            let (default, mut lines) = self.default_border_style();
            cell = default;
            match span.data {
                RedrawSpanContent::Outside => {
                    let fill = self
                        .core
                        .with_registry(|registry| {
                            registry
                                .window_storage(
                                    self.scene
                                        .window
                                        .expect("scene window"),
                                )
                                .expect("scene window")
                                .outside_cell
                        });
                    cell.apply_fill(&fill);
                }
                RedrawSpanContent::Empty => {
                    let fill = self
                        .core
                        .with_registry(|registry| {
                            registry
                                .window_storage(
                                    self.scene
                                        .window
                                        .expect("scene window"),
                                )
                                .expect("scene window")
                                .inside_cell
                        });
                    cell.apply_fill(&fill);
                }
                _ => {
                    if border.is_none() {
                        lines = PaneBorderLines::PANE_LINES_SINGLE;
                    }
                    cell.set_border_character(lines, cell_type, None);
                }
            }
        }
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
        let isolates = cell_type == BorderCellType::Vertical && self.isolates;
        dispatch_client_tty_output(self.core, self.client, TtyOutputCommand::Cursor(x, y));
        if isolates {
            dispatch_client_tty_output(self.core, self.client, TtyOutputCommand::Bytes(REDRAW_END_ISOLATE));
        }
        for _ in 0..width {
            dispatch_client_tty_output(
                self.core,
                self.client,
                TtyOutputCommand::Cell(&cell, TtyCellStyle::default()),
            );
        }
        if isolates {
            dispatch_client_tty_output(self.core, self.client, TtyOutputCommand::Bytes(REDRAW_START_ISOLATE));
        }
    }

    fn draw_status_span(&self, span: &RedrawSpan, data: RedrawStatusCell, x: u32, y: u32, width: u32) {
        let (screen, screen_width, hyperlinks) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(
                        data.pane
                            .expect("status pane key"),
                    )
                    .expect("status pane");
                let width = pane
                    .status_screen
                    .grid()
                    .width;
                (
                    TtyDrawingScreen::capture(&pane.status_screen, 0, 0),
                    width,
                    pane.status_screen
                        .hyperlinks
                        .clone(),
                )
            });
        let px = data.offset + (x - span.x);
        if px >= screen_width {
            return;
        }
        dispatch_client_tty_output(
            self.core,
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
                style: Some(TtyCellStyle::default().with_hyperlinks(hyperlinks.as_ref())),
            },
        );
    }

    fn draw_scrollbar_span(&self, span: &RedrawSpan, data: RedrawScrollbarCell, x: u32, y: u32, width: u32) {
        let (screen_height, no_mode, mode) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(
                        data.pane
                            .expect("scrollbar pane key"),
                    )
                    .expect("scrollbar pane");
                (
                    pane.with_screen(|screen| {
                        let grid = screen.grid();
                        grid.height + grid.history_size
                    }),
                    window_pane_mode(pane) == WINDOW_PANE_NO_MODE,
                    pane.current_mode_id(),
                )
            });
        let (total_height, offset) = if no_mode {
            (screen_height, None)
        } else {
            let Some(mode) = mode else {
                return;
            };
            let Some((offset, size)) = window_copy_get_current_offset(self.core, mode) else {
                return;
            };
            (size + data.height, Some(offset as i32))
        };
        let Some(slider) = ScrollbarSlider::new(data.height, total_height, offset) else {
            return;
        };
        let (cell, scrollbar_width, pad) = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(
                        data.pane
                            .expect("scrollbar pane key"),
                    )
                    .expect("scrollbar pane");
                pane.sb_slider_y = slider.y;
                pane.sb_slider_h = slider.height;
                (
                    pane.scrollbar_style
                        .cell,
                    pane.scrollbar_style
                        .scrollbar_width() as u32,
                    pane.scrollbar_style
                        .scrollbar_pad() as u32,
                )
            });
        let mut slider_cell = cell;
        slider_cell.foreground = cell.background;
        slider_cell.background = cell.foreground;
        let pad_cell = TtyPaneStyle::new(
            self.core,
            data.pane
                .expect("scrollbar pane key"),
        )
        .colours()
        .0;
        let offset = x - span.x;
        dispatch_client_tty_output(self.core, self.client, TtyOutputCommand::Cursor(x, y));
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
            dispatch_client_tty_output(
                self.core,
                self.client,
                TtyOutputCommand::Cell(chosen, TtyCellStyle::default()),
            );
        }
    }

    fn draw_menu_span(&self, span: &RedrawSpan, data: RedrawMenuCell, x: u32, y: u32, width: u32) {
        let (screen, hyperlinks) = self
            .core
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(
                        self.scene
                            .window
                            .expect("scene window"),
                    )
                    .expect("scene window");
                let menu = window
                    .menu
                    .as_deref_mut()
                    .expect("menu span without window menu");
                let screen = menu.screen();
                (
                    TtyDrawingScreen::capture(screen, data.py, data.py),
                    screen
                        .hyperlinks
                        .clone(),
                )
            });
        dispatch_client_tty_output(
            self.core,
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
                style: Some(TtyCellStyle::default().with_hyperlinks(hyperlinks.as_ref())),
            },
        );
    }

    fn draw_span(&mut self, span: &RedrawSpan, y: u32) {
        if let RedrawSpanContent::Status(status) = span.data {
            let key = status
                .pane
                .expect("status pane key");
            let dirty = self
                .core
                .with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("status pane");
                    pane.flags
                        .contains(crate::mux::window::PaneFlags::NEWSTATUS)
                });
            if !dirty {
                return;
            }
        }
        let clip = TtyClip::new(self.core, self.client);
        clip.prepare(
            Point {
                x: span.x,
                y,
            },
            span.width,
        );
        let mut index = 0;
        while let Some(range) = clip.range(index) {
            index += 1;
            if range.nx == 0 {
                continue;
            }
            match span.data {
                RedrawSpanContent::Pane(data) => self.draw_pane_span(span, data, range.px, y, range.nx),
                RedrawSpanContent::Border(_) | RedrawSpanContent::Outside | RedrawSpanContent::Empty => {
                    self.draw_border_span(span, range.px, y, range.nx)
                }
                RedrawSpanContent::Status(data) => self.draw_status_span(span, data, range.px, y, range.nx),
                RedrawSpanContent::Scrollbar(data) => {
                    self.draw_scrollbar_span(span, data, range.px, y, range.nx)
                }
                RedrawSpanContent::Menu(data) => self.draw_menu_span(span, data, range.px, y, range.nx),
            }
        }
    }

    fn draw_pane_lines(&mut self, key: PaneKey, flags: i32) {
        let (top, bottom) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("redraw pane disappeared");
                let top = (pane.yoff
                    - self
                        .scene
                        .oy as i32)
                    .max(0);
                let bottom = (pane.yoff + pane.sy as i32
                    - self
                        .scene
                        .oy as i32)
                    .max(0)
                    .min(
                        self.scene
                            .sy as i32,
                    );
                (top, bottom)
            });
        for y in top..bottom {
            let line = &self
                .scene
                .lines[y as usize];
            let cy = self.terminal_row(y as u32);
            if flags & REDRAW_PANE != 0 {
                for span in &line.spans[RedrawSpanKind::Pane as usize] {
                    if let RedrawSpanContent::Pane(data) = span.data
                        && data.pane == Some(key)
                    {
                        self.draw_span(span, cy);
                    }
                }
            }
            if flags & REDRAW_PANE_SCROLLBAR != 0 {
                for span in &line.spans[RedrawSpanKind::Scrollbar as usize] {
                    if let RedrawSpanContent::Scrollbar(data) = span.data
                        && data.pane == Some(key)
                    {
                        self.draw_span(span, cy);
                    }
                }
            }
        }
    }

    fn draw_lines(&mut self, flags: i32) {
        // Bucket order is observable: pane, outside, empty, status, border, scrollbar, menu.
        let bucket_flags = [
            REDRAW_PANE,
            REDRAW_OUTSIDE,
            REDRAW_EMPTY,
            REDRAW_PANE_STATUS,
            REDRAW_PANE_BORDER,
            REDRAW_PANE_SCROLLBAR,
            REDRAW_MENU,
        ];
        for y in 0..self
            .scene
            .sy
        {
            let line = &self
                .scene
                .lines[y as usize];
            let cy = self.terminal_row(y);
            for (index, required) in bucket_flags
                .into_iter()
                .enumerate()
            {
                if flags != REDRAW_ALL && flags & required == 0 {
                    continue;
                }
                for span in &line.spans[index] {
                    self.draw_span(span, cy);
                }
            }
        }
    }

    fn draw_menu_lines(&mut self) {
        for y in 0..self
            .scene
            .sy
        {
            let cy = self.terminal_row(y);
            for span in &self
                .scene
                .lines[y as usize]
                .spans[RedrawSpanKind::Menu as usize]
            {
                self.draw_span(span, cy);
            }
        }
    }

    fn pane_status_line(&self, pane: &Pane, status: i32) -> Option<u32> {
        if status == PANE_STATUS_OFF {
            return None;
        }
        let wy = if status == PANE_STATUS_TOP {
            pane.yoff - 1
        } else {
            pane.yoff + pane.sy as i32
        };
        if wy < 0
            || wy
                < self
                    .scene
                    .oy as i32
        {
            return None;
        }
        let y = wy as u32
            - self
                .scene
                .oy;
        if y >= self
            .scene
            .sy
        {
            None
        } else {
            Some(y)
        }
    }

    fn pane_status_spans(&self, key: PaneKey) -> (Vec<RedrawSpan>, u32) {
        let status = self
            .core
            .panes()
            .pane_status(key);
        let row = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("status pane disappeared");
                self.pane_status_line(pane, status.into())
            });
        let Some(y) = row else {
            return (Vec::new(), 0);
        };
        let mut width = 0;
        let mut spans = Vec::new();
        for span in &self
            .scene
            .lines[y as usize]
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

    fn draw_pane_prompt(&self, key: PaneKey) {
        let core = self.core;
        let scene = self.scene;
        let (pane_x, pane_y, pane_width, pane_height, has_prompt) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("prompt pane");
                (
                    pane.xoff,
                    pane.yoff,
                    pane.sx,
                    pane.sy,
                    pane.prompt
                        .is_some(),
                )
            });
        if !has_prompt || pane_width == 0 || pane_height == 0 {
            return;
        }
        let (ox, oy, sx, sy) = (scene.ox as i32, scene.oy as i32, scene.sx as i32, scene.sy as i32);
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
        let mut screen = Screen::default();
        screen.init(core, pane_width, 1, 0);
        let mut writer = ScreenWriter::start(core, &mut screen);
        let prompt = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("prompt pane");
            pane.prompt
                .as_deref()
                .expect("prompt pane has a prompt")
                .drawing(core.utf8())
        });
        let mut context = PromptDrawContext {
            cursor_x: 0,
            area_x: 0,
            area_width: pane_width,
            prompt_line: 0,
        };
        prompt.draw(core, &mut writer, &mut context);
        core.with_registry_mut(|registry| {
            if let Some(pane) = registry.pane_mut(key) {
                pane.prompt_cx = context.cursor_x;
            }
        });
        writer.finish();
        dispatch_client_tty_output(
            core,
            self.client,
            TtyOutputCommand::DrawLine {
                screen: &screen,
                source: Point {
                    x: 0,
                    y: offset as u32,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollbarSlider {
    y: u32,
    height: u32,
}

impl ScrollbarSlider {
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

impl ScreenRedraw<'_> {
    fn draw_client(&self, client_key: ClientKey, pane_target: Option<PaneKey>, mut flags: i32) {
        let Some((has_message, has_prompt)) = self
            .core
            .with_registry(|registry| {
                let client = registry.client(client_key)?;
                let client_flags = client.flags;
                if client_flags.intersects(crate::app::server_client::ClientFlags::SUSPENDED) {
                    return None;
                }
                Some((
                    client
                        .message_string
                        .is_some(),
                    client
                        .prompt
                        .is_some(),
                ))
            })
        else {
            return;
        };
        if flags & REDRAW_STATUS != 0 {
            let redraw = if has_message {
                StatusView::new(self.core).redraw_message(client_key)
            } else if has_prompt {
                StatusView::new(self.core).redraw_prompt(client_key)
            } else {
                StatusView::new(self.core).redraw(client_key)
            };
            if redraw == 0 && flags != REDRAW_ALL {
                flags &= !REDRAW_STATUS;
                if flags == 0 {
                    return;
                }
            }
        }
        let Some(window_key) = self
            .core
            .with_registry(|registry| {
                registry
                    .client_current_window(client_key)
                    .and_then(|window| window.key)
            })
        else {
            return;
        };
        if log_get_level() != 0 {
            let (window_id, client_name) = self
                .core
                .with_registry(|registry| {
                    let window = registry
                        .window_storage(window_key)
                        .expect("redraw window");
                    let client = registry
                        .client(client_key)
                        .expect("redraw client");
                    (
                        window
                            .id
                            .get(),
                        client
                            .name()
                            .to_vec(),
                    )
                });
            let redraw_flags = redraw_flags_to_string(flags);
            crate::log_debug!(
                "{}: starting @{} redraw ({})",
                LogBytes(&client_name),
                window_id,
                LogBytes(&redraw_flags)
            );
        }
        let Some(scene_owner) = self.take_client_redraw_scene(client_key) else {
            return;
        };
        let mut context = RedrawContext::new(self.core, scene_owner.as_ref());
        let menu_styles_snapshot = self
            .core
            .with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .expect("redraw window")
                    .menu
                    .as_deref()
                    .map(|menu| menu.style_snapshot())
            });
        if let Some((target, overrides)) = menu_styles_snapshot {
            // Style expansion precedes the mutable menu borrow; the detached screen draw has no callbacks.
            let styles = menu_styles(self.core, &target, &overrides);
            self.core
                .with_registry_mut(|registry| {
                    if let Some(menu) = registry
                        .window_mut(window_key)
                        .expect("redraw window")
                        .menu
                        .as_deref_mut()
                    {
                        menu_update(self.core, menu, styles);
                    }
                });
        }
        let pane_keys = self
            .core
            .with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .expect("redraw window")
                    .panes
                    .clone()
            });
        if flags & (REDRAW_PANE_BORDER | REDRAW_PANE_STATUS) != 0 {
            self.core
                .with_registry_mut(|registry| {
                    for key in &pane_keys {
                        let pane = registry
                            .pane_mut(*key)
                            .expect("redraw pane disappeared");
                        pane.border_gc_set = 0;
                        pane.active_border_gc_set = 0;
                    }
                });
        }
        if flags & REDRAW_PANE_STATUS != 0 {
            let mut changed = false;
            for key in &pane_keys {
                self.core
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(*key)
                            .expect("redraw pane disappeared");
                        pane.flags
                            .set(crate::mux::window::PaneFlags::NEWSTATUS, flags == REDRAW_ALL);
                    });
                let (spans, width) = context.pane_status_spans(*key);
                if width != 0 && WindowBorder::new(self.core).make_pane_status(*key, client_key, width, &spans) {
                    self.core
                        .with_registry_mut(|registry| {
                            let pane = registry
                                .pane_mut(*key)
                                .expect("redraw pane disappeared");
                            pane.flags
                                .insert(crate::mux::window::PaneFlags::NEWSTATUS);
                        });
                    changed = true;
                }
            }
            if !changed && flags != REDRAW_ALL {
                flags &= !REDRAW_PANE_STATUS;
                if flags == 0 {
                    self.restore_client_redraw_scene(client_key, scene_owner);
                    return;
                }
            }
        }
        if flags & REDRAW_PANE != 0 {
            let panes = match pane_target.as_ref() {
                Some(key) => std::slice::from_ref(key),
                None => pane_keys.as_slice(),
            };
            for key in panes {
                let Some(pane_pointer) = self
                    .core
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane(*key)
                            .expect("redraw pane");
                        if pane_target.is_none()
                            && !pane.is_visible(
                                registry
                                    .window_storage(window_key)
                                    .expect("redraw window"),
                            )
                        {
                            return None;
                        }
                        registry
                            .pane_mut(*key)
                            .map(ptr::from_mut)
                    })
                else {
                    continue;
                };
                // SAFETY: the registered pane is retained until this turn ends; no registry borrow
                // survives the legacy synchronized-output flush, which may dispatch TTY output.
                unsafe { screen_write_stop_sync(pane_pointer) };
                self.core
                    .with_registry_mut(|registry| {
                        screen_write_clear_dirty(registry.pane_mut(*key));
                    });
            }
        }
        dispatch_client_tty_output(self.core, client_key, TtyOutputCommand::SyncStart);
        let mode = self
            .core
            .with_registry(|registry| {
                registry
                    .client(client_key)
                    .expect("redraw client")
                    .tty
                    .mode
                    .difference(ScreenMode::CURSOR_MODES)
            });
        dispatch_client_tty_output(self.core, client_key, TtyOutputCommand::Mode(mode, None));
        if let Some(key) = pane_target {
            context.draw_pane_lines(key, flags);
        } else {
            context.draw_lines(flags);
        }
        if flags & REDRAW_PANE != 0 {
            if let Some(key) = pane_target {
                context.draw_pane_prompt(key);
            } else {
                for key in &pane_keys {
                    let visible = self
                        .core
                        .with_registry(|registry| {
                            registry
                                .pane(*key)
                                .expect("redraw pane")
                                .is_visible(
                                    registry
                                        .window_storage(window_key)
                                        .expect("redraw window"),
                                )
                        });
                    if visible {
                        context.draw_pane_prompt(*key);
                    }
                }
            }
        }
        let has_menu = self
            .core
            .with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .expect("redraw window")
                    .menu
                    .is_some()
            });
        if has_menu && flags & REDRAW_MENU != 0 {
            context.draw_menu_lines();
        }
        if flags & REDRAW_STATUS != 0 {
            self.draw_status_lines(client_key, &context);
        }
        let has_overlay = self
            .core
            .with_registry(|registry| {
                registry
                    .client(client_key)
                    .is_some_and(|client| client.has_overlay())
            });
        if has_overlay && flags & REDRAW_OVERLAY != 0 {
            server_client_draw_overlay(self.core, client_key);
        }
        dispatch_client_tty_output(self.core, client_key, TtyOutputCommand::Reset);
        if log_get_level() != 0 {
            let (window_id, client_name) = self
                .core
                .with_registry(|registry| {
                    let window = registry
                        .window_storage(window_key)
                        .expect("redraw window");
                    let client = registry
                        .client(client_key)
                        .expect("redraw client");
                    (
                        window
                            .id
                            .get(),
                        client
                            .name()
                            .to_vec(),
                    )
                });
            crate::log_debug!("{}: finished @{} redraw", LogBytes(&client_name), window_id);
        }
        self.restore_client_redraw_scene(client_key, scene_owner);
    }

    fn draw_status_lines(&self, client_key: ClientKey, context: &RedrawContext<'_>) {
        // Capture cells and their link registry together before clipping or TTY output can re-enter.
        let Some((lines, screen, hyperlinks, tty_height, tty_width)) = self
            .core
            .with_registry(|registry| {
                let client = registry.client(client_key)?;
                let mut lines = context.status_lines;
                if client
                    .message_string
                    .is_some()
                    || client
                        .prompt
                        .is_some()
                {
                    lines = lines.max(1);
                }
                if lines == 0 {
                    return None;
                }
                let screen = client
                    .status
                    .active_screen();
                let tty = &client.tty;
                Some((
                    lines,
                    TtyDrawingScreen::capture(screen, 0, lines - 1),
                    screen
                        .hyperlinks
                        .clone(),
                    tty.height,
                    tty.width,
                ))
            })
        else {
            return;
        };
        // Terminal size replies may place the status area below a zero-height tty.
        let status_y = if context.status_top {
            0
        } else {
            tty_height.wrapping_sub(lines)
        };
        let style = TtyCellStyle::default().with_hyperlinks(hyperlinks.as_ref());
        for row in 0..lines {
            // The bottom status row can wrap into the top when the reported tty is too short.
            let terminal_y = status_y.wrapping_add(row);
            let clip = TtyClip::new(self.core, client_key);
            clip.prepare(
                Point {
                    x: 0,
                    y: terminal_y,
                },
                tty_width,
            );
            let mut index = 0;
            while let Some(range) = clip.range(index) {
                index += 1;
                if range.nx != 0 {
                    dispatch_client_tty_output(
                        self.core,
                        client_key,
                        TtyOutputCommand::DrawLine {
                            screen: &screen,
                            source: Point {
                                x: range.px,
                                y: row,
                            },
                            count: range.nx,
                            destination: Point {
                                x: range.px,
                                y: terminal_y,
                            },
                            style: Some(style),
                        },
                    );
                }
            }
        }
    }
}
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

pub fn redraw_screen(core: &CoreState, client_key: ClientKey) {
    let Some((client_flags, has_menu)) = core.with_registry(|registry| {
        let client = registry.client(client_key)?;
        let window = registry.client_current_window(client_key)?;
        Some((
            client.flags,
            window
                .menu
                .is_some(),
        ))
    }) else {
        return;
    };
    let redraw = ScreenRedraw::new(core);
    let mut flags = 0;
    if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_BORDERS) {
        flags |= REDRAW_PANE_BORDER | REDRAW_PANE_STATUS;
    }
    if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_STATUS) {
        flags |= REDRAW_STATUS | REDRAW_PANE_STATUS;
    }
    if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY) {
        flags |= REDRAW_OVERLAY;
    }
    if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_MENU) {
        flags |= REDRAW_MENU;
    }
    if has_menu {
        flags |= REDRAW_MENU;
    }
    if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW) {
        flags = if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY) {
            REDRAW_ALL
        } else {
            REDRAW_ALL & !REDRAW_OVERLAY
        };
    }
    if flags != 0 {
        redraw.draw_client(client_key, None, flags);
    }
}
pub fn redraw_pane(core: &CoreState, client: ClientKey, pane: PaneKey) {
    ScreenRedraw::new(core).draw_client(client, Some(pane), REDRAW_PANE | REDRAW_PANE_SCROLLBAR);
    let has_menu = core.with_registry(|registry| {
        registry
            .client_current_window(client)
            .is_some_and(|window| {
                window
                    .menu
                    .is_some()
            })
    });
    if has_menu {
        ScreenRedraw::new(core).draw_client(client, None, REDRAW_MENU);
    }
}
pub fn redraw_pane_scrollbar(core: &CoreState, client: ClientKey, pane: PaneKey) {
    ScreenRedraw::new(core).draw_client(client, Some(pane), REDRAW_PANE_SCROLLBAR);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod scrollbar {
        use super::*;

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

        /// Given a suspended client without a session, when building a scene, then no model traversal occurs.
        #[test]
        fn suspended_clients_do_not_build_a_scene() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Box::new(crate::app::server_client::Client::empty());
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::SUSPENDED);
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(client)
                    .ok()
                    .unwrap()
            });
            // When
            let scene = redraw_make_scene(&core, key);
            // Then
            assert!(scene.is_none());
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
            let spans = [status_span(1, 2, CELL_LU), status_span(5, 1, CELL_RD)];
            let mut remaining = spans.as_slice();
            let expected = [CELL_LR, CELL_LU, CELL_LU, CELL_LR, CELL_LR, CELL_RD, CELL_LR];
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
            CELL_NONE, CELL_LR, CELL_LR, CELL_LR, CELL_UD, CELL_LU, CELL_RU, CELL_LRU, CELL_UD, CELL_LD,
            CELL_RD, CELL_LRD, CELL_UD, CELL_ULD, CELL_URD, CELL_LRUD,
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

        let spans = [status_span(0, 2, CELL_LU), status_span(4, 3, CELL_RD)];
        assert_eq!(
            spans
                .iter()
                .map(|span| span.x)
                .collect::<Vec<_>>(),
            [0, 4]
        );

        let mut remaining = spans.as_slice();
        assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 0), CELL_LU);
        assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 2), CELL_LR);
        assert_eq!(remaining.len(), 1);
        assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 4), CELL_RD);
        let mut empty = &[][..];
        assert_eq!(redraw_get_status_border_cell_type(&mut empty, 0), CELL_LR);
    }

    #[test]
    fn adjacent_spans_merge_by_payload_and_arrows_remain_single_cells() {
        let left = status_span(0, 1, CELL_LR);
        let right = status_span(1, 1, CELL_LR);
        assert!(
            left.data
                .joins(right.data)
        );
        assert!(
            !left
                .data
                .joins(status_span(2, 1, CELL_LR).data)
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

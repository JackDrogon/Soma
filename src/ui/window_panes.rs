use crate::app::core::CoreState;
use crate::runtime::deadline::{DeadlineKind, DueDeadline};
use crate::terminal::colour::Colour;
pub use crate::terminal::screen_write::ScreenWriter;
use bstr::BString;

use crate::command::arguments::args_make_commands_prepare;
use crate::command::cmd_queue::{cmdq_get_command, cmdq_get_error};
use crate::config::options::{number as option_number, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::{ClientKey, LayoutNodeKey, ModelRegistry, SessionKey, WindowKey};
pub use crate::mux::window::LayoutCellKind;

use crate::mux::PaneId;
use crate::mux::window::{
    ModeCtx, ModeId, ModeInitArgs, ModeKeyArgs, ModeStateScreen, PaneStatus, WindowModeDescriptor,
};
pub use crate::mux::window::{Pane, Window};
use crate::terminal::grid::{Cell, CellAttributes, GRID_DEFAULT_CELL};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
use crate::terminal::screen_write::BorderCellType;
use crate::ui::mode_tree::ModePane;
use crate::ui::window_clock::WINDOW_CLOCK_TABLE;

pub use crate::command::arguments::PreparedCommandState;

pub use crate::config::key_string::Key;
use std::time::Duration;
use tokio::time::Instant;
#[derive(Default)]
pub struct DisplayPanesModeState {
    pane: ModePane,
    session: Option<SessionKey>,
    source_session: Option<SessionKey>,
    source_window: Option<WindowKey>,
    screen: Option<Box<Screen>>,
    preview: Option<Box<Screen>>,
    state: Option<Box<PreparedCommandState>>,
    delay: u32,
    ignore_keys: bool,
    zoomed: Option<bool>,
    areas: Vec<DisplayPanesArea>,
}

impl DisplayPanesModeState {
    fn screen(&self) -> &Screen {
        self.screen
            .as_deref()
            .expect("mode screen is with its writer")
    }

    fn screen_mut(&mut self) -> &mut Screen {
        self.screen
            .as_deref_mut()
            .expect("mode screen is with its writer")
    }

    fn capture_preview(core: &CoreState, pane: ModePane) -> Box<Screen> {
        core.with_registry(|registry| {
            let pane = registry
                .pane(
                    pane.key()
                        .expect("display-panes pane"),
                )
                .expect("display-panes pane");
            let source = pane.base();
            let grid = source.grid();
            let width = grid.width();
            let height = grid.height();
            let history_size = grid.history_size();
            let mut preview = Box::new(Screen::default());
            preview.init(core, width, height, 0);
            let mut writer = ScreenWriter::start(core, &mut *preview);
            writer.fast_copy(source, 0, history_size, width, height);
            writer.finish();
            drop(writer);
            preview.set_mode(source.mode());
            preview.set_cursor(source.cursor());
            preview
        })
    }

    fn clear_areas(&mut self) {
        self.areas
            .clear();
    }

    fn pane_at(&self, x: u32, y: u32) -> Option<PaneId> {
        for area in self
            .areas
            .iter()
            .rev()
        {
            if x >= area.x && x < area.x + area.sx && y >= area.y && y < area.y + area.sy {
                return Some(PaneId::new(area.id));
            }
        }
        None
    }
}

impl DisplayPanesFormatContext<'_> {
    fn pane_for_key(&self, mut key: Key) -> Option<PaneId> {
        let index = if key >= Key::from_char('0') && key <= Key::from_char('9') {
            (u64::from(key) - u64::from(b'0')) as u32
        } else if key
            .modifiers()
            .is_empty()
        {
            key = key.base();
            if key < Key::from_char('a') || key > Key::from_char('z') {
                return None;
            }
            (10 + u64::from(key) - u64::from(b'a')) as u32
        } else {
            return None;
        };
        let source = self.source()?;
        let base = self
            .core
            .options(crate::config::options::OptionOwner::Window(source.window))
            .number(b"pane-base-index") as u32;
        self.core
            .with_registry(|registry| {
                let window = registry.window(source.window)?;
                let key = window.pane_at_index(index, base)?;
                Some(
                    registry
                        .pane(key)?
                        .id(),
                )
            })
    }
}

#[derive(Clone, Copy)]
struct DisplayPanesFormatContext<'a> {
    core: &'a CoreState,
    pane: ModePane,
    session: Option<SessionKey>,
    source_session: Option<SessionKey>,
    source_window: Option<WindowKey>,
}

impl<'a> DisplayPanesFormatContext<'a> {
    fn from_state(core: &'a CoreState, state: &DisplayPanesModeState) -> Self {
        Self {
            core,
            pane: state.pane,
            session: state.session,
            source_session: state.source_session,
            source_window: state.source_window,
        }
    }

    fn source(&self) -> Option<DisplayPanesSource> {
        self.core
            .with_registry(|registry| {
                let window = self.source_window?;
                registry.window(window)?;
                let mut session = self
                    .source_session
                    .filter(|&key| {
                        registry
                            .session_records()
                            .is_alive(key)
                    });
                let linked = session.and_then(|key| {
                    registry
                        .winlinks()
                        .winlink_by_window(
                            registry
                                .session(key)?
                                .windows(),
                            window,
                        )
                });
                if linked.is_none() {
                    session = self
                        .session
                        .filter(|&key| {
                            registry
                                .session_records()
                                .is_alive(key)
                        });
                }
                Some(DisplayPanesSource {
                    session,
                    window,
                })
            })
    }

    fn border_cell(&self) -> Cell {
        let pane_key = self
            .pane
            .key()
            .expect("display-panes pane");
        let owner = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("display-panes pane");
                crate::config::options::OptionOwner::Window(
                    pane.window_key()
                        .expect("display-panes window"),
                )
            });
        let target = self
            .core
            .with_registry(|registry| {
                let session = self
                    .session
                    .and_then(|key| registry.session(key));
                let mut target = crate::command::cmd_find::FindState::default();
                target.set_session(session);
                target.set_winlink(
                    session
                        .and_then(|session| session.current_key())
                        .and_then(|key| registry.winlink(key)),
                );
                target
            });
        let mut format_tree = FormatTree::new_with_defaults(
            self.core,
            None,
            None,
            target.session_key(),
            target.winlink_key(),
            Some(pane_key),
        );
        let mut cell = GRID_DEFAULT_CELL;
        cell.apply_style(
            self.core
                .options(owner),
            b"display-panes-border-style",
            Some(&mut format_tree),
        );
        cell
    }
}

#[derive(Clone, Copy)]
struct DisplayPanesSource {
    session: Option<SessionKey>,
    window: WindowKey,
}

impl DisplayPanesSource {
    fn target(self, core: &CoreState) -> crate::command::cmd_find::FindState {
        core.with_registry(|registry| {
            let session = self
                .session
                .and_then(|key| registry.session(key));
            let window = registry.window(self.window);
            let link = session.and_then(|session| {
                registry
                    .winlinks()
                    .winlink_by_window(session.windows(), self.window)
            });
            let mut target = crate::command::cmd_find::FindState::default();
            target.set_session(session);
            target.set_window(window);
            target.set_winlink(link.and_then(|key| registry.winlink(key)));
            target
        })
    }
}

impl ModeStateScreen for DisplayPanesModeState {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        read(self.screen())
    }

    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        access(&mut self.screen)
    }
}

#[derive(Copy, Clone)]
pub struct DisplayPanesArea {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub sx: u32,
    pub sy: u32,
}
bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct WindowPanesFlags: u8 {
        const HIDE_PANE_STATUS = 0x1;
        const NO_STACK = 0x2;
        const FILL_WINDOW = 0x4;
        const HIDE_SCROLLBARS = 0x8;
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct PaneBorderSides: u8 {
        const LEFT = 0x1;
        const RIGHT = 0x2;
        const UP = 0x4;
        const DOWN = 0x8;
    }
}
pub static WINDOW_PANES_MODE: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"panes-mode",
        None,
        WindowPanesFlags::all(),
        window_panes_init,
        window_panes_mode_teardown,
    );
    descriptor.resize = Some(window_panes_mode_resize);
    descriptor.key = Some(window_panes_mode_key);
    descriptor
};
fn is_preview_pane_floating(window: &Window, pane: &Pane) -> bool {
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
fn window_panes_get_geometry(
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
fn window_panes_map_x(x: u32, osx: u32, dsx: u32) -> i32 {
    if osx <= dsx {
        return x as i32;
    }
    // osx > dsx, so osx != 0. The scaled column is at most x.
    (x * dsx / osx) as i32
}
fn window_panes_map_y(y: u32, osy: u32, dsy: u32) -> i32 {
    if osy <= dsy {
        return y as i32;
    }
    (y * dsy / osy) as i32
}
fn window_panes_next_tiled_cell(
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
) -> Option<LayoutNodeKey> {
    let mut next = tree.next(cell);
    while let Some(cell) = next {
        if !tree.is_floating(cell) {
            return Some(cell);
        }
        next = tree.next(cell);
    }
    None
}
fn border_cell_index(x: u32, y: u32, dsx: u32) -> usize {
    (y * dsx + x) as usize
}

fn mark_border(map: &mut [PaneBorderSides], dsx: u32, dsy: u32, x: u32, y: u32, mask: PaneBorderSides) {
    if x < dsx && y < dsy {
        map[border_cell_index(x, y, dsx)].insert(mask);
    }
}
fn window_panes_mark_vline(map: &mut [PaneBorderSides], dsx: u32, dsy: u32, x: i32, mut y: i32, mut y2: i32) {
    if x < 0 || x as u32 >= dsx || y2 <= y {
        return;
    }
    if y < 0 {
        y = 0;
    }
    if y2 as u32 > dsy {
        y2 = dsy as i32;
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
        mark_border(map, dsx, dsy, x as u32, yy as u32, mask);
        yy += 1;
    }
}
fn window_panes_mark_hline(map: &mut [PaneBorderSides], dsx: u32, dsy: u32, mut x: i32, mut x2: i32, y: i32) {
    if y < 0 || y as u32 >= dsy || x2 <= x {
        return;
    }
    if x < 0 {
        x = 0;
    }
    if x2 as u32 > dsx {
        x2 = dsx as i32;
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
        mark_border(map, dsx, dsy, xx as u32, y as u32, mask);
        xx += 1;
    }
}
fn window_panes_mark_borders_cell(
    map: &mut [PaneBorderSides],
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    if tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
        return;
    }
    for &child in tree.children(cell) {
        window_panes_mark_borders_cell(map, tree, child, osx, osy, dsx, dsy);
        if !tree.is_floating(child) && window_panes_next_tiled_cell(tree, child).is_some() {
            let geometry = tree.geometry(cell);
            let child_geometry = tree.geometry(child);
            if tree.kind(cell) == LayoutCellKind::LAYOUT_LEFTRIGHT {
                let x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, osx, dsx);
                let y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                let y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                window_panes_mark_vline(map, dsx, dsy, x, y, y2);
            } else {
                let x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                let x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                let y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, osy, dsy);
                window_panes_mark_hline(map, dsx, dsy, x, x2, y);
            }
        }
    }
}
fn window_panes_mark_pane_status_borders(
    map: &mut [PaneBorderSides],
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
        window_panes_mark_hline(map, destination.width, destination.height, x, x2, y);
    }
}
fn window_panes_get_floating_borders(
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
fn window_panes_clip_floating_pane(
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
fn window_panes_mark_border_joins_cell(
    map: &mut [PaneBorderSides],
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    if tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
        return;
    }
    for &child in tree.children(cell) {
        window_panes_mark_border_joins_cell(map, tree, child, osx, osy, dsx, dsy);
        if !tree.is_floating(child) && window_panes_next_tiled_cell(tree, child).is_some() {
            let geometry = tree.geometry(cell);
            let child_geometry = tree.geometry(child);
            if tree.kind(cell) == LayoutCellKind::LAYOUT_LEFTRIGHT {
                let x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, osx, dsx);
                let y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                let y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                if !(x < 0 || x as u32 >= dsx) {
                    if y > 0
                        && window_panes_border_has_horizontal(
                            map[border_cell_index(x as u32, (y - 1) as u32, dsx)],
                        )
                    {
                        mark_border(map, dsx, dsy, x as u32, (y - 1) as u32, PaneBorderSides::DOWN);
                        mark_border(map, dsx, dsy, x as u32, y as u32, PaneBorderSides::UP);
                    }
                    if (y2 as u32) < dsy
                        && window_panes_border_has_horizontal(map[border_cell_index(x as u32, y2 as u32, dsx)])
                    {
                        mark_border(map, dsx, dsy, x as u32, y2 as u32, PaneBorderSides::UP);
                        mark_border(map, dsx, dsy, x as u32, (y2 - 1) as u32, PaneBorderSides::DOWN);
                    }
                }
            } else {
                let x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                let x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                let y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, osy, dsy);
                if !(y < 0 || y as u32 >= dsy) {
                    if x > 0
                        && window_panes_border_has_vertical(
                            map[border_cell_index((x - 1) as u32, y as u32, dsx)],
                        )
                    {
                        mark_border(map, dsx, dsy, (x - 1) as u32, y as u32, PaneBorderSides::RIGHT);
                        mark_border(map, dsx, dsy, x as u32, y as u32, PaneBorderSides::LEFT);
                    }
                    if (x2 as u32) < dsx
                        && window_panes_border_has_vertical(map[border_cell_index(x2 as u32, y as u32, dsx)])
                    {
                        mark_border(map, dsx, dsy, x2 as u32, y as u32, PaneBorderSides::LEFT);
                        mark_border(map, dsx, dsy, (x2 - 1) as u32, y as u32, PaneBorderSides::RIGHT);
                    }
                }
            }
        }
    }
}
fn window_panes_draw_borders(
    core: &CoreState,
    writer: &mut ScreenWriter<'_>,
    window_key: WindowKey,
    root: LayoutNodeKey,
    cell: &Cell,
    source: Size,
    destination: Size,
) {
    if destination.width == 0 || destination.height == 0 {
        return;
    }
    let mut map = vec![PaneBorderSides::empty(); destination.width as usize * destination.height as usize];
    let status = core.window_pane_status(window_key);
    core.with_registry(|registry| {
        let window = registry
            .window_storage(window_key)
            .expect("display-panes source window");
        window_panes_mark_borders_cell(
            &mut map,
            window.layout(),
            root,
            source.width,
            source.height,
            destination.width,
            destination.height,
        );
        window_panes_mark_pane_status_borders(&mut map, registry, window_key, root, source, destination, status);
        window_panes_mark_border_joins_cell(
            &mut map,
            window.layout(),
            root,
            source.width,
            source.height,
            destination.width,
            destination.height,
        );
    });
    window_panes_draw_border_map(writer, cell, &map, destination);
}
fn window_panes_draw_floating_border(
    writer: &mut ScreenWriter<'_>,
    borders: Option<(Point<i32>, Point<i32>)>,
    cell: &Cell,
    destination: Size,
) {
    if destination.width == 0 || destination.height == 0 {
        return;
    }
    let Some((start, end)) = borders else { return };
    let (dsx, dsy) = (destination.width, destination.height);
    let mut map = vec![PaneBorderSides::empty(); dsx as usize * dsy as usize];
    window_panes_mark_hline(&mut map, dsx, dsy, start.x, end.x + 1, start.y);
    window_panes_mark_hline(&mut map, dsx, dsy, start.x, end.x + 1, end.y);
    window_panes_mark_vline(&mut map, dsx, dsy, start.x, start.y, end.y + 1);
    window_panes_mark_vline(&mut map, dsx, dsy, end.x, start.y, end.y + 1);
    window_panes_draw_border_map(writer, cell, &map, destination);
}

fn window_panes_draw_border_map(
    writer: &mut ScreenWriter<'_>,
    cell: &Cell,
    map: &[PaneBorderSides],
    size: Size,
) {
    for y in 0..size.height {
        for x in 0..size.width {
            let mask = map[border_cell_index(x, y, size.width)];
            if !mask.is_empty() {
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
fn window_panes_clear_floating_area(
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
/// Where a display-panes number is drawn inside a pane.
struct PaneDigit {
    /// Big 5x5 clock digits, rather than a single text line.
    big: bool,
    width: u32,
    /// Offset from the pane origin. The caller adds `x`/`y`.
    px: u32,
    py: u32,
}

/// C returns without drawing when the pane is narrower than the number.
/// The big-digit box is `len * 6 - 1` wide and 5 rows tall (7 with a format
/// line). A pane that cannot hold it falls back to centred text.
fn pane_digit_origin(sx: u32, sy: u32, len: u32, llen: u32, has_format: bool) -> Option<PaneDigit> {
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

struct PreparedPaneNumber {
    digit: PaneDigit,
    label: String,
    letter: Option<u8>,
    foreground: Cell,
    background: Cell,
    has_format: bool,
    expanded_format: Option<bstr::BString>,
}

impl DisplayPanesFormatContext<'_> {
    fn prepare_number(
        &self,
        pane_id: PaneId,
        pane_number: u32,
        width: u32,
        height: u32,
    ) -> Option<PreparedPaneNumber> {
        let label = format!("{pane_number}");
        let label_length = label.len();
        // Panes 10 through 34 also show a letter; C's `%c` wrote that one byte.
        let letter = if pane_number > 9 && pane_number < 35 {
            Some(b'a' + (pane_number - 10) as u8)
        } else {
            None
        };
        let letter_length = if letter.is_some() { 1 } else { 0 };
        if (width as usize) < label_length {
            return None;
        }

        let (foreground, option_owner) = {
            let source = self.source()?;
            let target = source.target(self.core);
            let (pane_key, owner, active, winlink) = self
                .core
                .with_registry(|registry| {
                    let pane_key = registry.pane_key_by_id(pane_id)?;
                    let pane = registry.pane(pane_key)?;
                    let window = registry.window(pane.window_key()?)?;
                    let mode_pane = registry.pane(
                        self.pane
                            .key()?,
                    )?;
                    let mode_window = registry.window(mode_pane.window_key()?)?;
                    let winlink = target
                        .winlink_key()
                        .or_else(|| {
                            registry
                                .session(target.session_key()?)?
                                .current_key()
                        });
                    Some((pane_key, mode_window.option_owner(), window.active_key() == Some(pane_key), winlink))
                })?;
            let style_name: &[u8] = if active {
                b"display-panes-active-colour"
            } else {
                b"display-panes-colour"
            };
            let mut format_tree = FormatTree::new_with_defaults(
                self.core,
                None,
                None,
                target.session_key(),
                winlink,
                Some(pane_key),
            );
            let foreground = self
                .core
                .options(owner)
                .style(style_name, Some(&mut format_tree));
            let foreground = foreground.map_or(GRID_DEFAULT_CELL, |style| style.cell);
            (foreground, owner)
        };
        let mut background = GRID_DEFAULT_CELL;
        background.background = foreground.foreground;
        let format = option_string(self.core, option_owner, b"display-panes-format");
        let has_format = !format.is_empty();
        let digit = pane_digit_origin(width, height, label_length as u32, letter_length, has_format)?;
        let source = self.source()?;
        let target = source.target(self.core);
        let (winlink, pane_key) = self
            .core
            .with_registry(|registry| {
                let winlink = target
                    .winlink_key()
                    .or_else(|| {
                        registry
                            .session(target.session_key()?)?
                            .current_key()
                    });
                (winlink, registry.pane_key_by_id(pane_id))
            });
        let expanded_format = if has_format
            && target
                .session_key()
                .is_some()
            && pane_key.is_some()
        {
            let mut formats =
                FormatTree::new_with_defaults(self.core, None, None, target.session_key(), winlink, pane_key);
            Some(formats.expand(&format))
        } else {
            None
        };
        Some(PreparedPaneNumber {
            digit,
            label,
            letter,
            foreground,
            background,
            has_format,
            expanded_format,
        })
    }
}

impl PreparedPaneNumber {
    fn draw_format(&self, writer: &mut ScreenWriter<'_>, x: u32, y: u32, width: u32) {
        let Some(expanded) = &self.expanded_format else {
            return;
        };
        if expanded.is_empty() || width == 0 {
            return;
        }
        writer.cursor_move(Some(x), Some(y), false);
        format_draw(writer, &self.foreground, width, expanded, None, false);
    }

    fn draw(&self, writer: &mut ScreenWriter<'_>, x: u32, y: u32, width: u32, height: u32) {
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
                self.draw_format(writer, x, y, width);
            }
            return;
        }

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
        if height <= 6 {
            return;
        }
        self.draw_format(writer, x, y, width);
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
}

struct PreparedPane {
    area: DisplayPanesArea,
    number: Option<PreparedPaneNumber>,
}

fn window_panes_prepare_pane(
    format_context: DisplayPanesFormatContext<'_>,
    pane_id: u32,
    root: LayoutNodeKey,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> Option<PreparedPane> {
    let core = format_context.core;
    let (pane_key, window_key) = core.with_registry(|registry| {
        let key = registry.pane_key_by_id(PaneId::new(pane_id))?;
        let pane = registry.pane(key)?;
        let window_key = pane.window_key()?;
        let window = registry.window_storage(window_key)?;
        if pane
            .saved_layout_cell()
            .is_none()
            && !pane.is_visible(window)
        {
            return None;
        }
        pane.saved_layout_cell()
            .or_else(|| pane.layout_cell())?;
        Some((key, window_key))
    })?;
    let source = Size {
        width: osx,
        height: osy,
    };
    let destination = Size {
        width: dsx,
        height: dsy,
    };
    if osx == 0 || osy == 0 || dsx == 0 || dsy == 0 {
        return None;
    }
    let status = core.window_pane_status(window_key);
    let geometry = core.with_registry(|registry| {
        let pane = registry.pane(pane_key)?;
        let window = registry.window_storage(window_key)?;
        let mut area = window_panes_get_geometry(pane, window, root, source, destination, status)?;
        let borders = window_panes_get_floating_borders(pane, window, source, destination);
        if !window_panes_clip_floating_pane(borders, destination, &mut area) {
            return None;
        }
        Some(area)
    })?;
    let base = format_context
        .core
        .options(crate::config::options::OptionOwner::Window(window_key))
        .number(b"pane-base-index") as u32;
    let pane_number = format_context
        .core
        .with_registry(|registry| {
            registry
                .window(window_key)
                .and_then(|window| window.pane_index(pane_key, base))
        })?;
    let area = DisplayPanesArea {
        id: pane_id,
        x: geometry
            .origin
            .x,
        y: geometry
            .origin
            .y,
        sx: geometry
            .size
            .width,
        sy: geometry
            .size
            .height,
    };
    let number = format_context.prepare_number(PaneId::new(pane_id), pane_number, area.sx, area.sy);
    Some(PreparedPane {
        area,
        number,
    })
}

impl PreparedPane {
    fn draw(
        &self,
        core: &CoreState,
        areas: &mut Vec<DisplayPanesArea>,
        preview: Option<&Screen>,
        mode_pane: ModePane,
        writer: &mut ScreenWriter<'_>,
        (source_size, destination_size): (Size, Size),
    ) {
        let Some(pane_key) = core.with_registry(|registry| {
            registry.pane_key_by_id(PaneId::new(
                self.area
                    .id,
            ))
        }) else {
            return;
        };
        areas.push(self.area);
        writer.cursor_move(
            Some(
                self.area
                    .x,
            ),
            Some(
                self.area
                    .y,
            ),
            false,
        );
        let preview = preview.filter(|screen| {
            let grid = screen.grid();
            Some(pane_key) == mode_pane.key()
                && self
                    .area
                    .sx
                    <= grid.width()
                && self
                    .area
                    .sy
                    <= grid.height()
        });
        let mut copy = |source: &Screen| {
            if source_size.width <= destination_size.width && source_size.height <= destination_size.height {
                writer.fast_copy(
                    source,
                    0,
                    source
                        .grid()
                        .history_size(),
                    self.area
                        .sx,
                    self.area
                        .sy,
                );
            } else {
                writer.preview_rows(
                    source,
                    self.area
                        .sx,
                    Some(
                        self.area
                            .sy,
                    ),
                );
            }
        };
        if let Some(preview) = preview {
            copy(preview);
        } else {
            // The display-panes writer targets only its offscreen grid, with no pane/TTY callbacks.
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("prepared pane");
                copy(pane.base());
            });
        }
        if let Some(number) = &self.number {
            number.draw(
                writer,
                self.area
                    .x,
                self.area
                    .y,
                self.area
                    .sx,
                self.area
                    .sy,
            );
        }
    }
}

impl DisplayPanesModeState {
    fn draw_screen(context: &mut ModeCtx<'_>) {
        let core = context.core();
        let state = context.state::<DisplayPanesModeState>();
        let (format_context, width, height) = {
            let data = state.borrow();
            let grid = data
                .screen()
                .grid();
            (DisplayPanesFormatContext::from_state(core, &data), grid.width(), grid.height())
        };
        let Some(source) = format_context.source() else {
            return;
        };
        let geometry = core.with_registry(|registry| {
            let window = registry.window_storage(source.window)?;
            let root = window
                .saved_layout_root()
                .or_else(|| window.layout_root())?;
            let geometry = window
                .layout()
                .geometry(root);
            let mut tiled = Vec::with_capacity(
                window
                    .pane_keys()
                    .count(),
            );
            for key in window.pane_keys() {
                let pane = registry
                    .pane(key)
                    .expect("source pane");
                if !is_preview_pane_floating(window, pane) {
                    tiled.push(
                        pane.id()
                            .get(),
                    );
                }
            }
            let mut floating = Vec::with_capacity(
                window
                    .z_order_keys()
                    .count(),
            );
            for key in window
                .z_order_keys()
                .rev()
            {
                let pane = registry
                    .pane(key)
                    .expect("source z-order pane");
                if is_preview_pane_floating(window, pane) {
                    floating.push(
                        pane.id()
                            .get(),
                    );
                }
            }
            Some((root, geometry.sx, geometry.sy, tiled, floating))
        });
        let Some((root, osx, osy, tiled_ids, floating_ids)) = geometry else {
            return;
        };

        let mut tiled = Vec::with_capacity(tiled_ids.len());
        for pane_id in tiled_ids {
            if let Some(pane) = window_panes_prepare_pane(format_context, pane_id, root, osx, osy, width, height)
            {
                tiled.push(pane);
            }
        }
        let mut floating = Vec::with_capacity(floating_ids.len());
        for pane_id in floating_ids {
            if let Some(pane) = window_panes_prepare_pane(format_context, pane_id, root, osx, osy, width, height)
            {
                floating.push(pane);
            }
        }
        let border_cell = format_context.border_cell();

        let state = context.state::<DisplayPanesModeState>();
        let mut data = state.borrow_mut();
        let format_context = DisplayPanesFormatContext::from_state(core, &data);
        let Some(source) = format_context.source() else {
            return;
        };
        let root = core.with_registry(|registry| {
            let window = registry.window_storage(source.window)?;
            window
                .saved_layout_root()
                .or_else(|| window.layout_root())
        });
        let Some(root) = root else {
            return;
        };
        let mode_pane = data.pane;
        let DisplayPanesModeState {
            screen,
            preview,
            areas,
            ..
        } = &mut *data;
        areas.clear();
        let screen = screen
            .as_deref_mut()
            .expect("mode screen is with its writer");
        let mut writer = ScreenWriter::start(core, screen);
        writer.clear_screen(Colour::Default);
        let source_size = Size {
            width: osx,
            height: osy,
        };
        let destination_size = Size {
            width,
            height,
        };
        for pane in &tiled {
            pane.draw(core, areas, preview.as_deref(), mode_pane, &mut writer, (source_size, destination_size));
        }
        window_panes_draw_borders(
            core,
            &mut writer,
            source.window,
            root,
            &border_cell,
            source_size,
            destination_size,
        );
        for pane in &floating {
            let borders = core.with_registry(|registry| {
                let key = registry.pane_key_by_id(PaneId::new(
                    pane.area
                        .id,
                ))?;
                let source_pane = registry.pane(key)?;
                let window = registry.window_storage(source_pane.window_key()?)?;
                Some(window_panes_get_floating_borders(source_pane, window, source_size, destination_size))
            });
            let Some(borders) = borders else { continue };
            window_panes_clear_floating_area(&mut writer, borders, destination_size);
            pane.draw(core, areas, preview.as_deref(), mode_pane, &mut writer, (source_size, destination_size));
            window_panes_draw_floating_border(&mut writer, borders, &border_cell, destination_size);
        }
        writer.finish();
        drop(writer);
        drop(data);
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(context.pane_key())
                .expect("display pane")
                .insert_flags(crate::mux::window::PaneFlags::REDRAW);
        });
    }
}
pub(crate) fn window_panes_handle_deadline(core: &CoreState, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() || due.kind != DeadlineKind::DisplayPanes {
        return;
    }
    core.modes()
        .with_mode(id, |context| {
            context
                .core()
                .modes()
                .reset_pane(context.pane_key());
        });
}
fn window_panes_init(context: &mut ModeCtx<'_>, arguments: ModeInitArgs<'_>) -> bool {
    let core = context.core();
    let window_key = context.window_key();
    let (mode_pane, width, height, was_zoomed) = core.with_registry(|registry| {
        let pane = registry
            .pane(context.pane_key())
            .expect("display-panes pane");
        let grid = pane
            .base()
            .grid();
        let window = registry
            .window(window_key)
            .expect("display-panes window");
        let zoomed = window
            .flags()
            .contains(crate::mux::window::WindowFlags::ZOOMED);
        (ModePane::new(pane), grid.width(), grid.height(), zoomed)
    });
    let Some(item) = arguments.item else {
        return false;
    };
    let (_, deadline_owner) = context.deadline_owner();
    let Some((command_list, command_index)) = context
        .core()
        .command_queues()
        .item(item)
        .command()
    else {
        return false;
    };
    let source = context
        .core()
        .command_queues()
        .item(item)
        .source();
    let target = context
        .core()
        .command_queues()
        .item(item)
        .target();
    let arguments = arguments
        .arguments
        .expect("display-panes mode requires command arguments");
    let delay = if arguments.flag_count(b'd') == 0 {
        option_number(context.core(), context.window_owner(), b"display-panes-time") as u32
    } else {
        match arguments.number(b'd', 0, i64::from(u32::MAX)) {
            Ok(value) => value as u32,
            Err(cause) => {
                context
                    .core()
                    .command_queues()
                    .item(item)
                    .error_fmt(|message| {
                        message.bytes(b"delay ");
                        message.bytes(cause);
                    });
                return false;
            }
        }
    };
    let deadline_order = context
        .core()
        .new_deadline_order();
    let mut data = DisplayPanesModeState {
        screen: Some(Box::default()),
        pane: mode_pane,
        session: target.session_key(),
        ..Default::default()
    };
    data.screen_mut()
        .init(context.core(), width, height, 0);
    data.screen_mut()
        .remove_mode(ScreenMode::CURSOR);
    let commands = args_make_commands_prepare(
        context.core(),
        &command_list.commands()[command_index],
        item,
        0,
        Some(b"select-pane -t \"%%%\""),
        false,
        false,
    );
    data.state = Some(commands);
    let origin = if arguments.flag_count(b's') != 0 {
        &source
    } else {
        &target
    };
    // SAFETY: the command's target flags resolved a live session and window
    // before the mode was opened.
    data.source_session = origin.session_key();
    data.source_window = origin.window_key();
    data.delay = delay;
    data.ignore_keys = arguments.flag_count(b'N') != 0;
    if arguments.flag_count(b'Z') != 0 {
        data.zoomed = None;
    } else {
        data.zoomed = Some(was_zoomed);
    }
    let zoomed = data.zoomed;
    context.install_state(data, false);
    if zoomed == Some(false) {
        let state = context.state::<DisplayPanesModeState>();
        let pane = state
            .borrow()
            .pane;
        let preview = DisplayPanesModeState::capture_preview(core, pane);
        state
            .borrow_mut()
            .preview = Some(preview);
        if core
            .windows()
            .zoom(context.pane_key())
        {
            crate::app::server_actions::ServerActions::new(context.core()).redraw_window(context.window_key());
        }
    }
    if delay != 0 {
        context
            .core()
            .arm(
                deadline_owner,
                DeadlineKind::DisplayPanes,
                deadline_order,
                Instant::now() + Duration::from_millis(u64::from(delay)),
            );
    }
    DisplayPanesModeState::draw_screen(context);
    true
}
fn window_panes_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    {
        let state = context.state::<DisplayPanesModeState>();
        state
            .borrow_mut()
            .screen_mut()
            .resize(sx, sy, false);
    }
    DisplayPanesModeState::draw_screen(context);
}

fn window_panes_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let (_, owner) = context.deadline_owner();
    context
        .core()
        .remove_deadline_owner(owner);
    let zoomed = context
        .state::<DisplayPanesModeState>()
        .borrow()
        .zoomed;
    if zoomed == Some(false) {
        crate::app::server_actions::ServerActions::new(context.core()).unzoom_window(context.window_key());
    }
    crate::app::server_actions::ServerActions::new(context.core()).redraw_window(context.window_key());
    crate::app::server_actions::ServerActions::new(context.core()).redraw_window_borders(context.window_key());
    crate::app::server_actions::ServerActions::new(context.core()).status_window(context.window_key());

    let state = context.state::<DisplayPanesModeState>();
    let commands = state
        .borrow_mut()
        .state
        .take();
    // Dropping prepared commands may release a client pin and re-enter the registry.
    drop(commands);
    let mut data = state.borrow_mut();
    data.clear_areas();
    if let Some(mut preview) = data
        .preview
        .take()
    {
        preview.free();
    }
    data.screen_mut()
        .free();
}
fn window_panes_run_command(context: &mut ModeCtx<'_>, client: Option<ClientKey>, target: PaneId) {
    let id = target.get();
    let expanded = BString::from(format!("%{id}"));
    let state = context.state::<DisplayPanesModeState>();
    let mut commands = state
        .borrow_mut()
        .state
        .take()
        .expect("display-panes prepared commands");
    let result = commands.commands(context.core(), &[expanded]);
    state
        .borrow_mut()
        .state = Some(commands);
    let core = context.core();
    match result {
        Err(error) => {
            core.command_queues()
                .append(
                    client,
                    cmdq_get_error(
                        error
                            .message()
                            .to_bytes(),
                    ),
                );
        }
        Ok(cmdlist) => {
            core.command_queues()
                .append(client, cmdq_get_command(cmdlist, None));
        }
    }
}
fn window_panes_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let key = arguments.key;
    if key == Key::from_char('\u{1b}') || key == Key::from_char('q') {
        context
            .core()
            .modes()
            .reset_pane(context.pane_key());
        return;
    }

    let state = context.state::<DisplayPanesModeState>();
    let ignore_keys = state
        .borrow()
        .ignore_keys;
    let target = if ignore_keys {
        None
    } else if key.is_mouse() {
        let position = if key == Key::MOUSEDOWN1_PANE {
            arguments
                .mouse
                .and_then(|mouse| {
                    context
                        .core()
                        .with_registry(|registry| {
                            registry
                                .pane(context.pane_key())?
                                .mouse_position(mouse, false)
                        })
                })
        } else {
            None
        };
        if let Some((x, y)) = position {
            state
                .borrow()
                .pane_at(x, y)
        } else {
            None
        }
    } else {
        let format_context = DisplayPanesFormatContext::from_state(context.core(), &state.borrow());
        format_context.pane_for_key(key)
    };
    let Some(target) = target else {
        if !ignore_keys && !key.is_mouse() {
            context
                .core()
                .modes()
                .reset_pane(context.pane_key());
        }
        return;
    };

    let core = context.core();
    let window_key = context.window_key();
    let zoomed = core.with_registry(|registry| {
        registry
            .window(window_key)
            .expect("display-panes window")
            .flags()
            .contains(crate::mux::window::WindowFlags::ZOOMED)
    });
    if zoomed {
        crate::app::server_actions::ServerActions::new(core).unzoom_window(window_key);
    }
    window_panes_run_command(context, arguments.client, target);
    context
        .core()
        .modes()
        .reset_pane(context.pane_key());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::utf8::Utf8Char;

    mod preview {
        use super::*;

        /// Given a pane with history and a hidden cursor, when captured, then visible cells, modes and cursor survive.
        #[test]
        fn capture_keeps_visible_cells_modes_and_cursor_without_history() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let mut pane = Pane::empty();
            let source = pane.base_mut();
            source.init(core, 4, 2, 5);
            source
                .grid_mut()
                .set_cell(
                    0,
                    0,
                    &Cell {
                        character: Utf8Char::from_byte(b'h'),
                        ..GRID_DEFAULT_CELL
                    },
                );
            source
                .grid_mut()
                .scroll_history(core, Colour::Default);
            for (row, byte) in (*b"ab")
                .into_iter()
                .enumerate()
            {
                source
                    .grid_mut()
                    .view_set_cell(
                        0,
                        row as u32,
                        &Cell {
                            character: Utf8Char::from_byte(byte),
                            ..GRID_DEFAULT_CELL
                        },
                    );
            }
            let mut writer = ScreenWriter::start(core, &mut *source);
            writer.mode_clear(ScreenMode::CURSOR);
            writer.mode_set(ScreenMode::MOUSE_ALL | ScreenMode::BRACKET_PASTE);
            writer.cursor_move(Some(3), Some(1), false);
            writer.finish();
            drop(writer);
            let expected_mode = source.mode();
            assert_eq!(
                source
                    .grid()
                    .history_size(),
                1
            );
            let key = core.with_registry_mut(|registry| {
                let id = registry.allocate_pane_id();
                let key = registry.insert_pane(Box::new(pane));
                registry
                    .pane_mut(key)
                    .unwrap()
                    .bind(id, key);
                key
            });
            let pane = core.with_registry(|registry| {
                ModePane::new(
                    registry
                        .pane(key)
                        .unwrap(),
                )
            });

            // When
            let preview = DisplayPanesModeState::capture_preview(core, pane);

            // Then
            let grid = preview.grid();
            assert_eq!((grid.width(), grid.height()), (4, 2));
            assert_eq!(grid.history_size(), 0);
            assert_eq!(preview.mode(), expected_mode);
            assert_eq!(
                preview.cursor(),
                Point {
                    x: 3,
                    y: 1
                }
            );
            for (row, byte) in (*b"ab")
                .into_iter()
                .enumerate()
            {
                let cell = grid.view_cell(0, row as u32);
                assert_eq!(
                    cell.character
                        .as_bytes(),
                    &[byte]
                );
            }
        }
    }

    mod border_mapping {
        use super::*;

        /// Given every preview border mask, when drawn, then ACS bytes and the supplied style are preserved.
        #[test]
        fn every_border_mask_draws_the_upstream_glyph() {
            // Given
            let masks: Vec<_> = (0..16)
                .map(PaneBorderSides::from_bits_truncate)
                .collect();
            let template = Cell {
                attributes: CellAttributes::BRIGHT,
                foreground: Colour::Palette(2),
                ..GRID_DEFAULT_CELL
            };
            // When
            let rows = crate::terminal::screen_write::test_support::render(16, 1, |writer| {
                window_panes_draw_border_map(
                    writer,
                    &template,
                    &masks,
                    Size {
                        width: 16,
                        height: 1,
                    },
                );
            });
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
            let mut cells = [PaneBorderSides::empty(); 9];
            cells[4] = PaneBorderSides::LEFT;

            // When
            window_panes_mark_hline(&mut cells, 3, 3, -1, 4, 1);
            window_panes_mark_vline(&mut cells, 3, 3, 1, -1, 4);

            // Then
            assert_eq!(cells.map(|sides| sides.bits()), [0, 8, 0, 2, 15, 1, 0, 4, 0], "border map: {cells:?}");
        }

        /// Given a visible map, when empty or reversed lines are marked, then no cell changes.
        #[test]
        fn empty_and_reversed_lines_leave_the_map_unchanged() {
            // Given
            let mut cells = [PaneBorderSides::LEFT | PaneBorderSides::RIGHT | PaneBorderSides::UP; 4];

            // When
            window_panes_mark_hline(&mut cells, 2, 2, 1, 1, 0);
            window_panes_mark_hline(&mut cells, 2, 2, 1, 0, 0);
            window_panes_mark_vline(&mut cells, 2, 2, 0, 1, 1);
            window_panes_mark_vline(&mut cells, 2, 2, 0, 1, 0);

            // Then
            assert_eq!(cells.map(|sides| sides.bits()), [7; 4], "border map: {cells:?}");
        }
    }

    #[test]
    fn border_lines_clip_to_the_visible_map() {
        let mut cells = [PaneBorderSides::empty(); 6];
        window_panes_mark_hline(&mut cells, 3, 2, -2, 5, 0);
        window_panes_mark_vline(&mut cells, 3, 2, 1, -1, 4);
        assert_eq!(cells.map(|sides| sides.bits()), [2, 11, 1, 0, 4, 0]);
    }

    #[test]
    fn single_cell_lines_keep_both_directions() {
        let mut cells = [PaneBorderSides::empty()];
        window_panes_mark_hline(&mut cells, 1, 1, 0, 1, 0);
        window_panes_mark_vline(&mut cells, 1, 1, 0, 0, 1);
        assert_eq!(cells.map(|sides| sides.bits()), [15]);
    }

    #[test]
    fn lines_outside_the_map_do_not_write() {
        let mut cells = [PaneBorderSides::empty(); 4];
        window_panes_mark_hline(&mut cells, 2, 2, 0, 2, -1);
        window_panes_mark_vline(&mut cells, 2, 2, 2, 0, 2);
        assert_eq!(cells.map(|sides| sides.bits()), [0; 4]);
    }

    #[test]
    fn a_pane_narrower_than_the_number_draws_nothing() {
        assert!(pane_digit_origin(1, 10, 2, 0, false).is_none());
    }

    #[test]
    fn a_short_pane_centres_plain_text() {
        let digit = pane_digit_origin(10, 3, 2, 0, false).expect("text fits");
        assert!(!digit.big);
        assert_eq!(digit.width, 2);
        assert_eq!(digit.px, 4);
        assert_eq!(digit.py, 1);
    }

    #[test]
    fn a_large_pane_centres_the_five_row_digit_box() {
        // width = 2 * 6 - 1 = 11. sx 21 -> px 5. sy 9 -> py 2.
        let digit = pane_digit_origin(21, 9, 2, 0, false).expect("digits fit");
        assert!(digit.big);
        assert_eq!(digit.width, 11);
        assert_eq!(digit.px, 5);
        assert_eq!(digit.py, 2);
    }
}

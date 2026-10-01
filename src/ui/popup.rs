#![allow(unsafe_code)]

use crate::app::core::CoreState;
pub use crate::app::server_client::KeyEvent;
use crate::app::server_client::{
    dispatch_client_tty_output, server_client_clear_overlay, server_client_overlay_range,
    server_client_set_overlay, server_client_unref,
};
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::number as option_number;
use crate::format::FormatTree;
use crate::mux::model::{ClientKey, SessionKey};

pub use crate::mux::window::VisibleRanges;

use crate::geometry::{Point, Size};
use crate::platform::bytes::c_string_bytes;
use crate::terminal::colour::{Colour, ColourPalette};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{InputOwner, input_parse_screen, input_take_replies};
use crate::terminal::input_keys::{input_key_bytes, input_key_get_mouse};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{PopupWriterTarget, screen_write_box};
use crate::terminal::style::{Style, style_apply};
use crate::terminal::tty::{TtyCellStyle, TtyCommandContext, TtyCommandTarget, TtyOutputCommand};
use crate::terminal::tty::{TtyClient, tty_palette_snapshot};
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::menu::BoxLines;
use bitflags::bitflags;
use bstr::BString;
use std::cell::RefCell;
use std::ptr;
use std::rc::Rc;
use std::sync::Weak;

pub use crate::environment::Environment;

use crate::process::job::{JobCallbacks, JobCommand, JobFlags, JobRequest, job_run};
use crate::runtime::identity::JobId;

use crate::config::key_string::{Key, KeyModifiers};
pub struct PopupState {
    cleanup: Weak<CoreState>,
    client: ClientKey,
    pub item: Option<QueueItemId>,
    flags: PopupFlags,
    title: Option<BString>,
    style: Option<BString>,
    border_style: Option<BString>,
    pub border_cell: Cell,
    pub border_lines: BoxLines,
    pub s: Screen,
    pub defaults: Cell,
    palette: Rc<RefCell<ColourPalette>>,
    pub r: VisibleRanges,
    pub job: Option<JobId>,
    pub ictx: Option<Box<InputParser>>,
    pub status: i32,
    pub px: u32,
    pub py: u32,
    pub sx: u32,
    pub sy: u32,
    pub ppx: u32,
    pub ppy: u32,
    pub psx: u32,
    pub psy: u32,
    pub dragging: PopupDrag,
    pub dx: i64,
    pub dy: i64,
    pub lx: u32,
    pub ly: u32,
    pub lb: u32,
    checks_content: bool,
}

fn popup_pointer(core: &CoreState, client: ClientKey, job: JobId) -> Option<*mut PopupState> {
    core.with_registry_mut(|registry| {
        let client = registry.client_mut(client)?;
        let popup = client
            .overlay
            .as_deref_mut()?;
        (popup.job == Some(job)).then(|| ptr::from_mut(popup))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupDrag {
    Off,
    Move,
    Size,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopupBorder {
    None,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PopupGeometry {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl PopupGeometry {
    fn fit(self, client_width: u32, client_height: u32) -> Self {
        let width = self
            .width
            .min(client_width);
        let height = self
            .height
            .min(client_height);
        Self {
            x: self
                .x
                .min(client_width - width),
            y: self
                .y
                .min(client_height - height),
            width,
            height,
        }
    }

    fn hit_test(self, mouse: &MouseEvent, borderless: bool) -> Option<PopupBorder> {
        if mouse.x < self.x
            || mouse.x - self.x >= self.width
            || mouse.y < self.y
            || mouse.y - self.y >= self.height
        {
            return None;
        }
        if borderless {
            return Some(PopupBorder::None);
        }
        let border = if mouse.x == self.x {
            PopupBorder::Left
        } else if mouse.x - self.x == self.width - 1 {
            PopupBorder::Right
        } else if mouse.y == self.y {
            PopupBorder::Top
        } else if mouse.y - self.y == self.height - 1 {
            PopupBorder::Bottom
        } else {
            PopupBorder::None
        };
        Some(border)
    }

    fn interior(self, borderless: bool) -> Option<(u32, u32)> {
        if borderless {
            Some((self.width, self.height))
        } else {
            popup_interior_size(self.width, self.height)
        }
    }

    fn mouse_coordinates(self, mouse: &MouseEvent, borderless: bool) -> (u32, u32) {
        let x = mouse.x - self.x;
        let y = mouse.y - self.y;
        if borderless {
            return (x, y);
        }
        // Border events use tmux's off-screen coordinate on that axis.
        (if x == 0 { u32::MAX } else { x - 1 }, if y == 0 { u32::MAX } else { y - 1 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopupDecision {
    Keep,
    Close,
    Redraw,
    Resize(u32, u32),
    ForwardKey,
    ForwardMouse(u32, u32),
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct PopupFlags: i32 {
        const CLOSE_EXIT = POPUP_CLOSEEXIT;
        const CLOSE_EXIT_ZERO = POPUP_CLOSEEXITZERO;
        const CLOSE_ANY_KEY = POPUP_CLOSEANYKEY;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PopupClosePolicy {
    flags: PopupFlags,
    running: bool,
}

impl PopupClosePolicy {
    fn closes(self, key: Key) -> bool {
        let waits_for_exit = self
            .flags
            .intersects(PopupFlags::CLOSE_EXIT | PopupFlags::CLOSE_EXIT_ZERO);
        if (!waits_for_exit || !self.running)
            && (key == Key::from_char('\u{1b}') || key == Key::from_char('c') | KeyModifiers::CTRL)
        {
            return true;
        }
        !self.running
            && self
                .flags
                .contains(PopupFlags::CLOSE_ANY_KEY)
            && !key.is_mouse()
            && !key.is_paste()
    }
}

impl PopupState {
    fn geometry(&self) -> PopupGeometry {
        PopupGeometry {
            x: self.px,
            y: self.py,
            width: self.sx,
            height: self.sy,
        }
    }

    fn borderless(&self) -> bool {
        self.border_lines == BoxLines::BOX_LINES_NONE
    }

    fn fit(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        let preferred = PopupGeometry {
            x: self.ppx,
            y: self.ppy,
            width: self.psx,
            height: self.psy,
        };
        let geometry = preferred.fit(width, height);
        self.px = geometry.x;
        self.py = geometry.y;
        self.sx = geometry.width;
        self.sy = geometry.height;
        geometry.interior(self.borderless())
    }

    fn drag(&mut self, mouse: &MouseEvent, client_width: u32, client_height: u32) -> PopupDecision {
        if mouse.button & MOUSE_MASK_DRAG as u32 == 0 {
            self.dragging = PopupDrag::Off;
            return PopupDecision::Keep;
        }
        match self.dragging {
            PopupDrag::Off => PopupDecision::Keep,
            PopupDrag::Move => {
                let (x, dx) = popup_drag_axis(mouse.x, self.dx, self.sx, client_width);
                let (y, dy) = popup_drag_axis(mouse.y, self.dy, self.sy, client_height);
                self.px = x;
                self.py = y;
                self.dx = dx;
                self.dy = dy;
                self.ppx = x;
                self.ppy = y;
                PopupDecision::Redraw
            }
            PopupDrag::Size => {
                let minimum = if self.borderless() { 1 } else { 3 };
                if mouse.x < self.px + minimum || mouse.y < self.py + minimum {
                    return PopupDecision::Keep;
                }
                self.sx = mouse.x - self.px;
                self.sy = mouse.y - self.py;
                self.psx = self.sx;
                self.psy = self.sy;
                let (width, height) = self
                    .geometry()
                    .interior(self.borderless())
                    .expect("drag minimum allows an interior");
                PopupDecision::Resize(width, height)
            }
        }
    }

    fn key_decision(&mut self, event: &KeyEvent, width: u32, height: u32) -> PopupDecision {
        if event
            .key
            .is_mouse()
        {
            let mouse = &event.m;
            let mut decision = PopupDecision::Keep;
            let consumed = if self.dragging != PopupDrag::Off {
                decision = self.drag(mouse, width, height);
                true
            } else {
                let Some(border) = self
                    .geometry()
                    .hit_test(mouse, self.borderless())
                else {
                    return PopupDecision::Keep;
                };
                let button = mouse.button & MOUSE_MASK_BUTTONS as u32;
                let modifiers = mouse.button & MOUSE_MASK_MODIFIERS as u32;
                if modifiers == 0
                    && button == MOUSE_BUTTON_3 as u32
                    && matches!(border, PopupBorder::Left | PopupBorder::Top)
                {
                    true
                } else if modifiers == MOUSE_MASK_META as u32
                    || (border != PopupBorder::None && mouse.last_button & MOUSE_MASK_DRAG as u32 == 0)
                {
                    if mouse.button & MOUSE_MASK_DRAG as u32 != 0 {
                        match mouse.last_button & MOUSE_MASK_BUTTONS as u32 {
                            button if button == MOUSE_BUTTON_1 as u32 => self.dragging = PopupDrag::Move,
                            button if button == MOUSE_BUTTON_3 as u32 => self.dragging = PopupDrag::Size,
                            _ => {}
                        }
                        self.dx = i64::from(mouse.last_x) - i64::from(self.px);
                        self.dy = i64::from(mouse.last_y) - i64::from(self.py);
                    }
                    true
                } else {
                    false
                }
            };
            if consumed {
                self.lx = mouse.x;
                self.ly = mouse.y;
                self.lb = mouse.button;
                return decision;
            }
        }
        if (PopupClosePolicy {
            flags: self.flags,
            running: self
                .job
                .is_some(),
        })
        .closes(event.key)
        {
            return PopupDecision::Close;
        }
        if self
            .job
            .is_none()
        {
            return PopupDecision::Keep;
        }
        if event
            .key
            .is_mouse()
        {
            let (x, y) = self
                .geometry()
                .mouse_coordinates(&event.m, self.borderless());
            PopupDecision::ForwardMouse(x, y)
        } else {
            PopupDecision::ForwardKey
        }
    }

    pub(crate) fn resize(core: &CoreState, client: ClientKey) {
        let request = core.with_registry_mut(|registry| {
            let client = registry.client_mut(client)?;
            let popup = client
                .overlay
                .as_deref_mut()?;
            let dimensions = popup.fit(
                client
                    .tty
                    .width,
                client
                    .tty
                    .height,
            );
            if let Some((width, height)) = dimensions {
                popup
                    .s
                    .resize(width, height, false);
            }
            Some((popup.job?, dimensions?))
        });
        if let Some((job, (width, height))) = request {
            popup_job_request(core, Some(job), |job| JobRequest::Resize(job, width, height));
        }
    }

    pub(crate) fn handle_key(core: &CoreState, client: ClientKey, event: &KeyEvent) -> i32 {
        let (close, request) = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client)
                .expect("popup client");
            let popup = client
                .overlay
                .as_deref_mut()
                .expect("popup overlay");
            let decision = popup.key_decision(
                event,
                client
                    .tty
                    .width,
                client
                    .tty
                    .height,
            );
            let request = match decision {
                PopupDecision::Keep => return (0, None),
                PopupDecision::Close => return (1, None),
                PopupDecision::Redraw => {
                    client.request_redraw();
                    return (0, None);
                }
                PopupDecision::Resize(width, height) => {
                    popup
                        .s
                        .resize(width, height, false);
                    let request = popup
                        .job
                        .map(|job| JobRequest::Resize(job, width, height));
                    client.request_redraw();
                    request
                }
                PopupDecision::ForwardKey => popup
                    .job
                    .map(|job| JobRequest::Write(job, input_key_bytes(core, &popup.s, event.key))),
                PopupDecision::ForwardMouse(x, y) => {
                    match (popup.job, input_key_get_mouse(&popup.s, &event.m, x, y)) {
                        (Some(job), Some(bytes)) => Some(JobRequest::Write(job, bytes)),
                        _ => None,
                    }
                }
            };
            (0, request)
        });
        if let Some(request) = request {
            core.try_enqueue_job_request(request)
                .unwrap_or_else(|_| crate::fatalx!("job request queue allocation failed"));
        }
        close
    }
}
pub use crate::platform::libc_bindings::SIGHUP;
pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_SHIFT: i32 = 4;
pub const MOUSE_MASK_META: i32 = 8;
pub const MOUSE_MASK_CTRL: i32 = 16;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_MASK_MODIFIERS: i32 = MOUSE_MASK_SHIFT | MOUSE_MASK_META | MOUSE_MASK_CTRL;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const MOUSE_BUTTON_3: i32 = 2;

pub const POPUP_CLOSEEXIT: i32 = 1;
pub const POPUP_CLOSEEXITZERO: i32 = 2;
pub const POPUP_CLOSEANYKEY: i32 = 4;
fn popup_interior_size(width: u32, height: u32) -> Option<(u32, u32)> {
    if width < 3 || height < 3 {
        return None;
    }
    Some((width - 2, height - 2))
}

/// Queues an operation on the popup's job. Key, resize and close paths run
/// outside a driver turn, so they reach the job registry through the role's
/// ordered request queue, which is drained before the next job dispatch.
fn popup_job_request(core: &CoreState, job: Option<JobId>, request: impl FnOnce(JobId) -> JobRequest) {
    let Some(job) = job else {
        return;
    };
    core.try_enqueue_job_request(request(job))
        .unwrap_or_else(|_| crate::fatalx!("job request queue allocation failed"));
}

impl Drop for PopupState {
    fn drop(&mut self) {
        if let Some(core) = self
            .cleanup
            .upgrade()
        {
            popup_job_request(&core, self.job, JobRequest::Close);
            server_client_unref(&core, self.client);
        }
        drop(
            self.ictx
                .take(),
        );
        self.s
            .free();
    }
}
fn popup_reapply_styles(core: &CoreState, client_key: ClientKey, job: JobId) -> bool {
    let current_owner = || {
        core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            if client
                .overlay
                .as_deref()?
                .job
                != Some(job)
            {
                return None;
            }
            Some(
                registry
                    .client_current_window(client_key)?
                    .option_owner(),
            )
        })
    };
    let snapshot = core.with_registry(|registry| {
        let client = registry.client(client_key)?;
        let popup = client
            .overlay
            .as_deref()?;
        if popup.job != Some(job) {
            return None;
        }
        let session_key = client.session_key()?;
        let session = registry.session(session_key)?;
        Some((
            session_key,
            session.current_key(),
            popup
                .style
                .clone(),
            popup
                .border_style
                .clone(),
        ))
    });
    let Some((session, winlink, style, border_style)) = snapshot else {
        return false;
    };
    let mut tree = FormatTree::new_with_defaults(core, None, Some(client_key), Some(session), winlink, None);
    let Some(owner) = current_owner() else {
        return false;
    };
    let mut defaults = core
        .options(owner)
        .style(b"popup-style", Some(&mut tree))
        .unwrap_or_default()
        .cell;
    if let Some(style) = style {
        let mut parsed = Style::from(grid_default_cell);
        if core
            .with_style_hyperlinks(|links| parsed.parse(links, defaults, &style))
            .is_ok()
        {
            defaults.foreground = parsed
                .cell
                .foreground;
            defaults.background = parsed
                .cell
                .background;
        }
    }
    defaults.attributes = CellAttributes::empty();
    let Some(owner) = current_owner() else {
        return false;
    };
    let mut border_cell = core
        .options(owner)
        .style(b"popup-border-style", Some(&mut tree))
        .unwrap_or_default()
        .cell;
    if let Some(border_style) = border_style {
        let mut parsed = Style::from(grid_default_cell);
        if core
            .with_style_hyperlinks(|links| parsed.parse(links, border_cell, &border_style))
            .is_ok()
        {
            border_cell.foreground = parsed
                .cell
                .foreground;
            border_cell.background = parsed
                .cell
                .background;
        }
    }
    border_cell.attributes = CellAttributes::empty();
    drop(tree);

    core.with_registry_mut(|registry| {
        let Some(client) = registry.client_mut(client_key) else {
            return false;
        };
        let Some(popup) = client
            .overlay
            .as_deref_mut()
        else {
            return false;
        };
        if popup.job != Some(job) {
            return false;
        }
        popup.defaults = defaults;
        popup.border_cell = border_cell;
        true
    })
}
fn popup_redraw_cb(core: &CoreState, tty_context: &TtyCommandContext) {
    let TtyCommandTarget::Popup {
        client,
        ..
    } = tty_context.target
    else {
        return;
    };
    core.with_registry_mut(|registry| {
        let Some(client) = registry.client_mut(client) else {
            return;
        };
        client
            .flags
            .insert(crate::app::server_client::ClientFlags::REDRAW_OVERLAY);
    });
}
fn popup_set_client_cb(core: &CoreState, tty_context: &mut TtyCommandContext, key: ClientKey) -> i32 {
    let TtyCommandTarget::Popup {
        client: client_key,
        borderless,
        x,
        y,
        ..
    } = tty_context.target
    else {
        return 0;
    };
    if key != client_key {
        return 0;
    }
    let Some((flags, size)) = core.with_registry(|registry| {
        let client = registry.client(key)?;
        Some((
            client.flags,
            crate::geometry::Size {
                width: client
                    .tty
                    .width,
                height: client
                    .tty
                    .height,
            },
        ))
    }) else {
        return 0;
    };
    if flags.intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY) {
        return 0;
    }
    tty_context.visible_x = 0;
    tty_context.visible_y = 0;
    tty_context.visible_width = size.width;
    tty_context.visible_height = size.height;
    if borderless {
        tty_context.window_offset_x = i32::try_from(x).unwrap();
        tty_context.offset_x = tty_context.window_offset_x;
        tty_context.window_offset_y = i32::try_from(y).unwrap();
        tty_context.offset_y = tty_context.window_offset_y;
    } else {
        tty_context.window_offset_x = i32::try_from(x + 1).unwrap();
        tty_context.offset_x = tty_context.window_offset_x;
        tty_context.window_offset_y = i32::try_from(y + 1).unwrap();
        tty_context.offset_y = tty_context.window_offset_y;
    }
    1
}
fn popup_init_ctx_cb(
    _core: &CoreState,
    target: crate::terminal::screen_write::WriterTarget,
    context: &mut TtyCommandContext,
) {
    let crate::terminal::screen_write::WriterTarget::Popup(target) = target else {
        unreachable!("popup writer has a non-popup target");
    };
    target.initialize_context(context);
    context.redraw = Some(popup_redraw_cb);
    context.set_client = Some(popup_set_client_cb);
}
impl PopupState {
    pub(crate) fn screen_with_cursor(&mut self, cursor_x: &mut u32, cursor_y: &mut u32) -> &Screen {
        if self
            .border_lines
            .0
            == BoxLines::BOX_LINES_NONE.0
        {
            *cursor_x = self.px
                + self
                    .s
                    .cursor_x;
            *cursor_y = self.py
                + self
                    .s
                    .cursor_y;
        } else {
            *cursor_x = self.px
                + 1
                + self
                    .s
                    .cursor_x;
            *cursor_y = self.py
                + 1
                + self
                    .s
                    .cursor_y;
        }
        &self.s
    }

    pub(crate) fn checks_content(&self) -> bool {
        self.checks_content
    }

    pub(crate) fn output_clip(&mut self) -> (crate::geometry::Rect, &mut VisibleRanges) {
        use crate::geometry::{Point, Rect, Size};
        let area = Rect {
            origin: Point {
                x: self.px,
                y: self.py,
            },
            size: Size {
                width: self.sx,
                height: self.sy,
            },
        };
        (area, &mut self.r)
    }

    pub(crate) fn visible_ranges(
        &mut self,
        line_x: u32,
        line_y: u32,
        width: u32,
    ) -> &mut crate::mux::window::VisibleRanges {
        server_client_overlay_range(
            crate::geometry::Rect {
                origin: crate::geometry::Point {
                    x: self.px,
                    y: self.py,
                },
                size: crate::geometry::Size {
                    width: self.sx,
                    height: self.sy,
                },
            },
            crate::geometry::Point {
                x: line_x,
                y: line_y,
            },
            width,
            &mut self.r,
        );
        &mut self.r
    }

    pub(crate) fn draw(core: &CoreState, client_key: ClientKey) {
        let job = core.with_registry(|registry| {
            registry
                .client(client_key)?
                .overlay
                .as_deref()?
                .job
        });
        let Some(job) = job else { return };
        if !popup_reapply_styles(core, client_key, job) {
            return;
        }
        let drawing = core.with_registry(|registry| {
            let popup = registry
                .client(client_key)?
                .overlay
                .as_deref()?;
            (popup.job == Some(job)).then(|| {
                (
                    popup.px,
                    popup.py,
                    popup.sx,
                    popup.sy,
                    popup
                        .palette
                        .borrow()
                        .clone(),
                    popup.defaults,
                )
            })
        });
        let Some((px, py, width, height, palette, mut defaults)) = drawing else {
            return;
        };
        let mut screen = Screen::default();
        screen.init(core, width, height, 0);
        let mut ctx = ScreenWriter::start(core, &mut screen);
        ctx.clear_screen(Colour::Default);
        // Detached drawing cannot dispatch tty output or format callbacks while copying the source.
        core.with_registry(|registry| {
            let popup = registry
                .client(client_key)
                .expect("popup client")
                .overlay
                .as_deref()
                .expect("popup");
            ctx.screen
                .hyperlinks = popup
                .s
                .hyperlinks
                .clone();
            if popup.border_lines == BoxLines::BOX_LINES_NONE {
                ctx.cursor_move(Some(0), Some(0), false);
                ctx.fast_copy(&popup.s, 0, 0, width, height);
            } else if let Some((inner_width, inner_height)) = popup_interior_size(width, height) {
                screen_write_box(
                    &mut ctx,
                    width,
                    height,
                    popup.border_lines,
                    Some(&popup.border_cell),
                    popup
                        .title
                        .as_deref()
                        .map(|title| title.as_slice()),
                );
                ctx.cursor_move(Some(1), Some(1), false);
                ctx.fast_copy(&popup.s, 0, 0, inner_width, inner_height);
            }
        });
        ctx.finish();
        if defaults.foreground == Colour::Default {
            defaults.foreground = palette.foreground;
        }
        if defaults.background == Colour::Default {
            defaults.background = palette.background;
        }
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .expect("popup client")
                .overlay
                .as_deref_mut()
                .expect("popup")
                .checks_content = false;
        });
        let style = TtyCellStyle::new(
            &defaults,
            Some(&palette),
            0,
            screen
                .hyperlinks
                .as_ref(),
        );
        for row in 0..height {
            dispatch_client_tty_output(
                core,
                client_key,
                TtyOutputCommand::DrawLine {
                    screen: &screen,
                    source: Point {
                        x: 0,
                        y: row,
                    },
                    count: width,
                    destination: Point {
                        x: px,
                        y: py + row,
                    },
                    style: Some(style),
                },
            );
        }
        core.with_registry_mut(|registry| {
            if let Some(popup) = registry
                .client_mut(client_key)
                .and_then(|client| {
                    client
                        .overlay
                        .as_deref_mut()
                })
                && popup.job == Some(job)
            {
                popup.checks_content = true;
            }
        });
    }

    pub(crate) fn close(self: Box<Self>, core: &CoreState) {
        if let Some(item) = self.item {
            if let Some(client_key) = core
                .command_queues()
                .item(item)
                .client_key()
            {
                core.with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(client_key)
                        && client
                            .session_key()
                            .is_none()
                    {
                        client.retval = self.status;
                    }
                });
            }
            core.command_queues()
                .continue_item(item);
        }
    }
}
// The grab point can lie left or above the popup after a clipped drag.
fn popup_drag_axis(mouse: u32, grab_offset: i64, size: u32, client_size: u32) -> (u32, i64) {
    // A negative C u_int offset was observed as a position above the mouse
    // range on the next event, pinning the popup to the leading edge.
    let c_grab_offset = if grab_offset < 0 {
        i64::from(u32::MAX) + 1 + grab_offset
    } else {
        grab_offset
    };
    let desired = i64::from(mouse) - c_grab_offset;
    let last_position = i64::from(client_size) - i64::from(size);
    let position = desired.clamp(0, last_position.max(0));
    (u32::try_from(position).unwrap(), i64::from(mouse) - position)
}

fn popup_job_update_cb(job: JobId, client: ClientKey, io: &mut crate::app::driver::IoContext<'_>) {
    let bytes = io
        .jobs
        .take_output(job)
        .expect("an updating job is still registered");
    if bytes.is_empty() {
        return;
    }
    let core = io.core();
    // SAFETY: the job identity resolves only its pinned client's current popup. Its boxed
    // screen and parser stay live through the reserved input callback boundary; content
    // checks are disabled there, and the popup is resolved again before replies are read.
    unsafe {
        let Some(popup) = popup_pointer(core, client, job) else {
            return;
        };
        (*popup).checks_content = false;
        let target = PopupWriterTarget::new(
            client,
            job,
            (*popup).defaults,
            tty_palette_snapshot(
                &(*popup)
                    .palette
                    .borrow(),
            ),
            (*popup)
                .border_lines
                .0
                == BoxLines::BOX_LINES_NONE.0,
            Point {
                x: (*popup).px,
                y: (*popup).py,
            },
        );
        let screen = &mut (*popup).s;
        let parser = (*popup)
            .ictx
            .as_deref_mut()
            .expect("running popup has no input parser");
        input_parse_screen(
            io.core(),
            parser,
            screen,
            Some(popup_init_ctx_cb),
            crate::terminal::screen_write::WriterTarget::Popup(target),
            &bytes,
        );
        let Some(popup) = popup_pointer(core, client, job) else {
            return;
        };
        (*popup).checks_content = true;
        let parser = (*popup)
            .ictx
            .as_deref_mut()
            .expect("running popup has no input parser");
        let replies = input_take_replies(parser);
        if !replies.is_empty() {
            let _ = io
                .jobs
                .write(job, &replies);
        }
    }
}
fn popup_job_complete_cb(job: JobId, client: ClientKey, io: &mut crate::app::driver::IoContext<'_>) {
    let status = io
        .jobs
        .status(job)
        .expect("a completing job is still registered");
    let status = if status & 0x7f == 0 {
        (status & 0xff00) >> 8
    } else if (((status & 0x7f) + 1) as i8 as i32) >> 1 > 0 {
        status & 0x7f
    } else {
        0
    };
    let close = io
        .core()
        .with_registry_mut(|registry| {
            let client = registry.client_mut(client)?;
            let popup = client
                .overlay
                .as_deref_mut()?;
            if popup.job != Some(job) {
                return None;
            }
            popup.status = status;
            popup.job = None;
            Some(
                popup
                    .flags
                    .contains(PopupFlags::CLOSE_EXIT)
                    || popup
                        .flags
                        .contains(PopupFlags::CLOSE_EXIT_ZERO)
                        && status == 0,
            )
        });
    let Some(close) = close else { return };
    if close {
        server_client_clear_overlay(io.core(), client);
    }
}
impl PopupState {
    pub(crate) fn modify(
        core: &CoreState,
        client_key: ClientKey,
        title: Option<&[u8]>,
        style: Option<&[u8]>,
        border_style: Option<&[u8]>,
        lines: BoxLines,
        flags: Option<i32>,
    ) {
        let resize = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("popup client");
            let popup = client
                .overlay
                .as_deref_mut()
                .expect("popup missing from client");
            if let Some(title) = title {
                popup.title = Some(BString::from(c_string_bytes(title)));
            }
            if let Some(border_style) = border_style {
                let border_style = c_string_bytes(border_style);
                popup.border_style = Some(BString::from(border_style));
                let mut parsed = Style::from(popup.border_cell);
                if core
                    .with_style_hyperlinks(|links| parsed.parse(links, popup.border_cell, border_style))
                    .is_ok()
                {
                    popup
                        .border_cell
                        .foreground = parsed
                        .cell
                        .foreground;
                    popup
                        .border_cell
                        .background = parsed
                        .cell
                        .background;
                }
            }
            if let Some(style) = style {
                let style = c_string_bytes(style);
                popup.style = Some(BString::from(style));
                let mut parsed = Style::from(popup.defaults);
                if core
                    .with_style_hyperlinks(|links| parsed.parse(links, popup.defaults, style))
                    .is_ok()
                {
                    popup
                        .defaults
                        .foreground = parsed
                        .cell
                        .foreground;
                    popup
                        .defaults
                        .background = parsed
                        .cell
                        .background;
                }
            }
            let dimensions = if lines == BoxLines::BOX_LINES_DEFAULT || lines == popup.border_lines {
                None
            } else if lines == BoxLines::BOX_LINES_NONE {
                Some((popup.sx, popup.sy))
            } else if popup.borderless() {
                popup_interior_size(popup.sx, popup.sy)
            } else {
                None
            };
            if let Some((width, height)) = dimensions {
                popup
                    .s
                    .resize(width, height, true);
            }
            if lines != BoxLines::BOX_LINES_DEFAULT {
                popup.border_lines = lines;
            }
            if let Some(flags) = flags {
                popup.flags = PopupFlags::from_bits_retain(flags);
            }
            dimensions.map(|(width, height)| (popup.job, width, height))
        });
        if let Some((job, width, height)) = resize {
            popup_job_request(core, job, |job| JobRequest::Resize(job, width, height));
        }
        if lines != BoxLines::BOX_LINES_DEFAULT {
            TtyClient::new(core, client_key).resize();
        }
        core.with_registry_mut(|registry| {
            if let Some(client) = registry.client_mut(client_key) {
                client.request_redraw();
            }
        });
    }
}
/// Displays a popup backed by a job, borrowing command bytes only during launch.
pub(crate) fn popup_display(
    io: &mut crate::app::driver::IoContext<'_>,
    flags: i32,
    mut lines: BoxLines,
    item: Option<QueueItemId>,
    px: u32,
    py: u32,
    sx: u32,
    sy: u32,
    environment: Option<&Environment>,
    command: JobCommand<'_>,
    cwd: Option<&[u8]>,
    title: Option<&[u8]>,
    client: ClientKey,
    session: Option<SessionKey>,
    style: Option<&[u8]>,
    border_style: Option<&[u8]>,
) -> i32 {
    let core = io.core();
    let (window_options, client_size) = core.with_registry(|registry| {
        let client = registry
            .client(client)
            .expect("popup client is registered");
        let session = session
            .or_else(|| client.session_key())
            .expect("popup has a session");
        let session = registry
            .session(session)
            .expect("popup session is registered");
        let winlink = registry
            .winlink(
                session
                    .current_key()
                    .expect("popup current winlink"),
            )
            .expect("popup winlink is registered");
        let window = registry
            .window(
                winlink
                    .window_key()
                    .expect("popup current window"),
            )
            .expect("popup window is registered");
        (
            window.option_owner(),
            Size {
                width: client
                    .tty
                    .width,
                height: client
                    .tty
                    .height,
            },
        )
    });
    let option_view = core.options(window_options);
    if lines.0 == BoxLines::BOX_LINES_DEFAULT.0 {
        lines = BoxLines(option_number(core, window_options, b"popup-border-lines") as i32);
    }
    let size = if lines.0 == BoxLines::BOX_LINES_NONE.0 {
        if sx < 1 || sy < 1 {
            return -1;
        }
        Size {
            width: sx,
            height: sy,
        }
    } else {
        let Some((inner_width, inner_height)) = popup_interior_size(sx, sy) else {
            return -1;
        };
        Size {
            width: inner_width,
            height: inner_height,
        }
    };
    if client_size.width < sx || client_size.height < sy {
        return -1;
    }
    let mut popup = Box::new(PopupState {
        cleanup: io
            .core()
            .cleanup_token(),
        client,
        item,
        flags: PopupFlags::from_bits_retain(flags),
        title: None,
        style: None,
        border_style: None,
        border_cell: Cell::default(),
        border_lines: lines,
        s: Screen::default(),
        defaults: Cell::default(),
        palette: Rc::default(),
        r: VisibleRanges::default(),
        job: None,
        ictx: None,
        status: 128 + SIGHUP,
        px,
        py,
        sx,
        sy,
        ppx: px,
        ppy: py,
        psx: sx,
        psy: sy,
        dragging: PopupDrag::Off,
        dx: 0,
        dy: 0,
        lx: 0,
        ly: 0,
        lb: 0,
        checks_content: true,
    });
    if let Some(title) = title {
        popup.title = Some(BString::from(c_string_bytes(title)));
    }
    if let Some(style) = style {
        popup.style = Some(BString::from(c_string_bytes(style)));
    }
    if let Some(border_style) = border_style {
        popup.border_style = Some(BString::from(c_string_bytes(border_style)));
    }
    crate::app::server_client::server_client_add_ref(core, client);
    popup.border_cell = grid_default_cell;
    style_apply(&mut popup.border_cell, option_view, b"popup-border-style", None);
    if let Some(border_style) = border_style {
        let mut parsed = Style::from(grid_default_cell);
        if io
            .core()
            .with_style_hyperlinks(|links| parsed.parse(links, popup.border_cell, c_string_bytes(border_style)))
            .is_ok()
        {
            popup
                .border_cell
                .foreground = parsed
                .cell
                .foreground;
            popup
                .border_cell
                .background = parsed
                .cell
                .background;
        }
    }
    popup
        .border_cell
        .attributes = CellAttributes::empty();
    popup
        .s
        .init(core, size.width, size.height, 0);
    popup
        .s
        .apply_default_cursor(crate::terminal::screen::DefaultCursor::read(
            io.core()
                .options(crate::config::options::OptionOwner::GlobalWindow),
        ));
    popup
        .palette
        .borrow_mut()
        .update_from_options(io.core(), crate::config::options::OptionOwner::GlobalWindow);
    popup.defaults = grid_default_cell;
    style_apply(&mut popup.defaults, option_view, b"popup-style", None);
    if let Some(style) = style {
        let mut parsed = Style::from(grid_default_cell);
        if io
            .core()
            .with_style_hyperlinks(|links| parsed.parse(links, popup.defaults, c_string_bytes(style)))
            .is_ok()
        {
            popup
                .defaults
                .foreground = parsed
                .cell
                .foreground;
            popup
                .defaults
                .background = parsed
                .cell
                .background;
        }
    }
    popup
        .defaults
        .attributes = CellAttributes::empty();
    popup.job = job_run(
        io,
        command,
        environment,
        session,
        cwd,
        JobCallbacks {
            update: Some(Box::new(move |job, io| popup_job_update_cb(job, client, io))),
            complete: Some(Box::new(move |job, io| popup_job_complete_cb(job, client, io))),
            ..JobCallbacks::default()
        },
        JobFlags::NOWAIT | JobFlags::PTY | JobFlags::KEEPWRITE | JobFlags::DEFAULTSHELL,
        size,
    );
    if popup
        .job
        .is_none()
    {
        drop(popup);
        return -1;
    }
    popup.ictx = Some(InputParser::new_bytes(
        core,
        InputOwner::Screen {
            palette: Some(Rc::clone(&popup.palette)),
            client: Some(client),
        },
    ));
    server_client_set_overlay(core, client, 0, popup);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::Client;

    mod modification {
        use super::*;

        /// A stopped popup with a bordered 8 by 6 screen, owned by a registered client.
        fn popup_client(core: &CoreState) -> ClientKey {
            core.with_registry_mut(|registry| {
                let mut client = Box::new(Client::empty());
                client.core_handle = Some(core.handle());
                client.name = Some(BString::from("popup-test"));
                let key = registry
                    .try_insert_client(client)
                    .ok()
                    .unwrap();
                registry
                    .client_mut(key)
                    .unwrap()
                    .tty
                    .set_client_identity(core.handle(), key);
                let mut screen = Screen::default();
                screen.init(core, 6, 4, 0);
                registry
                    .client_mut(key)
                    .unwrap()
                    .overlay = Some(Box::new(PopupState {
                    cleanup: core.cleanup_token(),
                    client: key,
                    item: None,
                    flags: PopupFlags::empty(),
                    title: None,
                    style: None,
                    border_style: None,
                    border_cell: Cell::default(),
                    border_lines: BoxLines::BOX_LINES_SINGLE,
                    s: screen,
                    defaults: Cell::default(),
                    palette: Rc::default(),
                    r: VisibleRanges::default(),
                    job: None,
                    ictx: None,
                    status: 0,
                    px: 0,
                    py: 0,
                    sx: 8,
                    sy: 6,
                    ppx: 0,
                    ppy: 0,
                    psx: 8,
                    psy: 6,
                    dragging: PopupDrag::Off,
                    dx: 0,
                    dy: 0,
                    lx: 0,
                    ly: 0,
                    lb: 0,
                    checks_content: true,
                }));
                key
            })
        }

        /// Given an overlay with a job identity, when a stale job looks it up, then only the current job resolves.
        #[test]
        fn stale_jobs_cannot_resolve_the_current_popup() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let client = popup_client(core);
            let current = JobId::new(1).unwrap();
            let stale = JobId::new(2).unwrap();
            core.with_registry_mut(|registry| {
                let popup = registry
                    .client_mut(client)
                    .unwrap()
                    .overlay
                    .as_mut()
                    .unwrap();
                popup.job = Some(current);
                popup.cleanup = Weak::new();
            });
            // When / Then
            assert!(popup_pointer(core, client, current).is_some());
            assert!(popup_pointer(core, client, stale).is_none());
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .overlay
                    .take();
            });
        }

        /// Given a bordered popup, when removing and restoring its border, then interior geometry follows tmux.
        #[test]
        fn border_changes_resize_the_screen_and_preserve_raw_title_bytes() {
            // Given
            let _options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = _options.core();
            let key = popup_client(core);
            // When
            PopupState::modify(
                core,
                key,
                Some(b"\xfftitle\0ignored"),
                None,
                None,
                BoxLines::BOX_LINES_NONE,
                Some(POPUP_CLOSEANYKEY),
            );
            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                let popup = client
                    .overlay
                    .as_ref()
                    .unwrap();
                assert_eq!(
                    popup
                        .title
                        .as_deref()
                        .unwrap()
                        .as_slice(),
                    b"\xfftitle"
                );
                assert_eq!(
                    (
                        popup
                            .s
                            .grid()
                            .width,
                        popup
                            .s
                            .grid()
                            .height
                    ),
                    (8, 6)
                );
                assert!(
                    popup
                        .flags
                        .contains(PopupFlags::CLOSE_ANY_KEY)
                );
            });
            // When
            PopupState::modify(core, key, None, None, None, BoxLines::BOX_LINES_SINGLE, None);
            // Then
            let popup = core.with_registry_mut(|registry| {
                registry
                    .client_mut(key)
                    .unwrap()
                    .overlay
                    .take()
                    .unwrap()
            });
            assert_eq!(
                (
                    popup
                        .s
                        .grid()
                        .width,
                    popup
                        .s
                        .grid()
                        .height
                ),
                (6, 4)
            );
            assert!(
                popup
                    .flags
                    .contains(PopupFlags::CLOSE_ANY_KEY)
            );
            // The fixture owns no client pin, so do not run production pin cleanup.
            let mut popup = popup;
            popup.cleanup = Weak::new();
            drop(popup);
        }
    }

    #[test]
    fn geometry_clips_from_preferred_size_and_can_restore_it() {
        let preferred = PopupGeometry {
            x: 8,
            y: 7,
            width: 12,
            height: 9,
        };
        assert_eq!(
            preferred.fit(10, 8),
            PopupGeometry {
                x: 0,
                y: 0,
                width: 10,
                height: 8
            }
        );
        assert_eq!(preferred.fit(40, 30), preferred);
        assert_eq!(
            preferred.fit(0, 0),
            PopupGeometry {
                x: 0,
                y: 0,
                width: 0,
                height: 0
            }
        );
    }

    #[test]
    fn hit_testing_gives_side_borders_precedence_at_corners() {
        let geometry = PopupGeometry {
            x: 3,
            y: 4,
            width: 8,
            height: 6,
        };
        let mut mouse = MouseEvent::default();
        mouse.x = 3;
        mouse.y = 4;
        assert_eq!(geometry.hit_test(&mouse, false), Some(PopupBorder::Left));
        mouse.x = 10;
        assert_eq!(geometry.hit_test(&mouse, false), Some(PopupBorder::Right));
        mouse.x = 5;
        assert_eq!(geometry.hit_test(&mouse, false), Some(PopupBorder::Top));
        assert_eq!(geometry.mouse_coordinates(&mouse, false), (1, u32::MAX));
        assert_eq!(geometry.hit_test(&mouse, true), Some(PopupBorder::None));
        mouse.y = 10;
        assert_eq!(geometry.hit_test(&mouse, false), None);
    }

    #[test]
    fn close_policy_keeps_running_exit_popups_and_ignores_mouse_and_paste() {
        let flags = PopupFlags::CLOSE_EXIT | PopupFlags::CLOSE_ANY_KEY;
        let escape = Key::from_char('\u{1b}');
        assert!(
            !PopupClosePolicy {
                flags,
                running: true
            }
            .closes(escape)
        );
        assert!(
            PopupClosePolicy {
                flags,
                running: false
            }
            .closes(escape)
        );
        assert!(
            PopupClosePolicy {
                flags,
                running: false
            }
            .closes(Key::from_char('a'))
        );
        assert!(
            !PopupClosePolicy {
                flags,
                running: false
            }
            .closes(Key::MOUSE)
        );
        assert!(
            !PopupClosePolicy {
                flags,
                running: false
            }
            .closes(Key::PASTE_START)
        );
    }

    #[test]
    fn bordered_popup_has_no_drawable_interior_below_three_cells() {
        assert_eq!(popup_interior_size(2, 4), None);
        assert_eq!(popup_interior_size(4, 2), None);
        assert_eq!(popup_interior_size(3, 3), Some((1, 1)));
    }

    mod close_policy {
        use super::*;

        /// Given an exit-only popup, when its job stops, then Escape closes it but ordinary keys do not.
        #[test]
        fn stopped_exit_only_popups_keep_ordinary_keys() {
            // Given
            let policy = PopupClosePolicy {
                flags: PopupFlags::CLOSE_EXIT_ZERO,
                running: false,
            };
            // When / Then
            assert!(policy.closes(Key::from_char('\u{1b}')));
            assert!(!policy.closes(Key::from_char('x')));
            assert!(policy.closes(Key::from_char('c') | KeyModifiers::CTRL));
        }
    }

    #[test]
    fn drag_clips_to_client_and_retains_signed_grab_offset() {
        assert_eq!(popup_drag_axis(1, 4, 6, 12), (0, 1));
        assert_eq!(popup_drag_axis(11, 1, 6, 12), (6, 5));
        assert_eq!(popup_drag_axis(2, -2, 6, 12), (0, 2));
    }
}

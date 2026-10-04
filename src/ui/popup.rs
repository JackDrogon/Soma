use crate::app::core::CoreState;
use crate::app::driver::IoContext;
pub use crate::app::server_client::KeyEvent;
use crate::app::server_client::{ClientView, dispatch_client_tty_output};
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::number as option_number;
use crate::format::FormatTree;
use crate::mux::model::{ClientKey, ModelRegistry, SessionKey};

pub use crate::mux::window::VisibleRanges;

use crate::geometry::{Point, Rect, Size};
use crate::platform::bytes::c_string_bytes;
use crate::terminal::colour::{Colour, ColourPalette};
use crate::terminal::grid::{Cell, CellAttributes, GRID_DEFAULT_CELL};
use crate::terminal::input::{InputOwner, InputParserHandle, input_parse_screen};
use crate::terminal::input_keys::{input_key_bytes, mouse_sequence};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{PopupWriterTarget, WriterTarget};
use crate::terminal::style::Style;
use crate::terminal::tty::TtyClient;
use crate::terminal::tty::{
    TtyCellStyle, TtyClientSelection, TtyCommandContext, TtyCommandTarget, TtyOutputCommand,
};
use crate::terminal::tty_keys::{MouseEvent, mouse_button};
pub use crate::ui::menu::BoxLines;
use bitflags::bitflags;
use bstr::BString;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Weak;

pub use crate::environment::Environment;

use crate::process::job::{JobCallbacks, JobCommand, JobFlags, JobRequest, JobSpec, job_run};
use crate::runtime::identity::JobId;

use crate::config::key_string::{Key, KeyModifiers};
pub struct PopupState {
    cleanup: Weak<CoreState>,
    client: ClientKey,
    item: Option<QueueItemId>,
    flags: PopupFlags,
    title: Option<BString>,
    style: Option<BString>,
    border_style: Option<BString>,
    border_cell: Cell,
    border_lines: BoxLines,
    s: Option<Box<Screen>>,
    defaults: Cell,
    palette: Rc<RefCell<ColourPalette>>,
    r: VisibleRanges,
    job: Option<JobId>,
    ictx: Option<InputParserHandle>,
    status: i32,
    px: u32,
    py: u32,
    sx: u32,
    sy: u32,
    ppx: u32,
    ppy: u32,
    psx: u32,
    psy: u32,
    dragging: PopupDrag,
    dx: i64,
    dy: i64,
    lx: u32,
    ly: u32,
    lb: u32,
    checks_content: bool,
}

fn popup_for_job(registry: &mut ModelRegistry, client: ClientKey, job: JobId) -> Option<&mut PopupState> {
    let client = registry.client_mut(client)?;
    let popup = client.overlay_mut()?;
    (popup.job == Some(job)).then_some(popup)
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
    /// Job-exit and key-dismissal policies shared by popup creation and modification.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct PopupFlags: u8 {
        const CLOSE_EXIT = 0x1;
        const CLOSE_EXIT_ZERO = 0x2;
        const CLOSE_ANY_KEY = 0x4;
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
    fn screen(&self) -> &Screen {
        self.s
            .as_deref()
            .expect("popup screen is with its writer")
    }

    fn screen_mut(&mut self) -> &mut Screen {
        self.s
            .as_deref_mut()
            .expect("popup screen is with its writer")
    }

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
        if mouse.button & mouse_button::DRAG == 0 {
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
                let button = mouse.button & mouse_button::BUTTON_MASK;
                let modifiers = mouse.button & mouse_button::MODIFIERS;
                if modifiers == 0
                    && button == mouse_button::RIGHT
                    && matches!(border, PopupBorder::Left | PopupBorder::Top)
                {
                    true
                } else if modifiers == mouse_button::META
                    || (border != PopupBorder::None && mouse.last_button & mouse_button::DRAG == 0)
                {
                    if mouse.button & mouse_button::DRAG != 0 {
                        match mouse.last_button & mouse_button::BUTTON_MASK {
                            mouse_button::LEFT => self.dragging = PopupDrag::Move,
                            mouse_button::RIGHT => self.dragging = PopupDrag::Size,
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
            let Size {
                width,
                height,
            } = client
                .tty()
                .size();
            let popup = client.overlay_mut()?;
            let dimensions = popup.fit(width, height);
            if let Some((width, height)) = dimensions {
                popup
                    .screen_mut()
                    .resize(width, height, false);
            }
            Some((popup.job?, dimensions?))
        });
        if let Some((job, (width, height))) = request {
            popup_job_request(core, Some(job), |job| JobRequest::Resize(job, width, height));
        }
    }

    /// Handles an overlay key and reports whether the caller should dismiss the popup.
    pub(crate) fn handle_key(core: &CoreState, client: ClientKey, event: &KeyEvent) -> bool {
        let (close, request) = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client)
                .expect("popup client");
            let Size {
                width,
                height,
            } = client
                .tty()
                .size();
            let popup = client
                .overlay_mut()
                .expect("popup overlay");
            let decision = popup.key_decision(event, width, height);
            let request = match decision {
                PopupDecision::Keep => return (false, None),
                PopupDecision::Close => return (true, None),
                PopupDecision::Redraw => {
                    client.request_redraw();
                    return (false, None);
                }
                PopupDecision::Resize(width, height) => {
                    popup
                        .screen_mut()
                        .resize(width, height, false);
                    let request = popup
                        .job
                        .map(|job| JobRequest::Resize(job, width, height));
                    client.request_redraw();
                    request
                }
                PopupDecision::ForwardKey => popup
                    .job
                    .map(|job| JobRequest::Write(job, input_key_bytes(core, popup.screen(), event.key))),
                PopupDecision::ForwardMouse(x, y) => {
                    match (
                        popup.job,
                        mouse_sequence(
                            popup
                                .screen()
                                .mode(),
                            &event.m,
                            x,
                            y,
                        ),
                    ) {
                        (Some(job), Some(bytes)) => Some(JobRequest::Write(job, bytes)),
                        _ => None,
                    }
                }
            };
            (false, request)
        });
        if let Some(request) = request {
            core.enqueue_job_request(request);
        }
        close
    }
}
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
    core.enqueue_job_request(request(job));
}

impl Drop for PopupState {
    fn drop(&mut self) {
        if let Some(core) = self
            .cleanup
            .upgrade()
        {
            popup_job_request(&core, self.job, JobRequest::Close);
            ClientView::new(&core, self.client).release();
        }
        drop(
            self.ictx
                .take(),
        );
        drop(
            self.s
                .take(),
        );
    }
}
fn popup_reapply_styles(core: &CoreState, client_key: ClientKey, job: JobId) -> bool {
    let current_owner = || {
        core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            if client
                .overlay()?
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
        let popup = client.overlay()?;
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
        let mut parsed = Style::from(GRID_DEFAULT_CELL);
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
        let mut parsed = Style::from(GRID_DEFAULT_CELL);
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
        let Some(popup) = client.overlay_mut() else {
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
        client.request_redraw_of(crate::app::server_client::ClientFlags::REDRAW_OVERLAY);
    });
}
fn popup_set_client_cb(
    core: &CoreState,
    tty_context: &mut TtyCommandContext,
    key: ClientKey,
) -> TtyClientSelection {
    let TtyCommandTarget::Popup {
        client: client_key,
        borderless,
        x,
        y,
        ..
    } = tty_context.target
    else {
        return TtyClientSelection::Skip;
    };
    if key != client_key {
        return TtyClientSelection::Skip;
    }
    let Some((flags, size)) = core.with_registry(|registry| {
        let client = registry.client(key)?;
        let size = client
            .tty()
            .size();
        Some((client.flags(), size))
    }) else {
        return TtyClientSelection::Skip;
    };
    if flags.intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY) {
        return TtyClientSelection::Skip;
    }
    tty_context.visible_x = 0;
    tty_context.visible_y = 0;
    tty_context.visible_width = size.width;
    tty_context.visible_height = size.height;
    let border = u32::from(!borderless);
    tty_context.window_offset_x = i32::try_from(x + border).unwrap();
    tty_context.offset_x = tty_context.window_offset_x;
    tty_context.window_offset_y = i32::try_from(y + border).unwrap();
    tty_context.offset_y = tty_context.window_offset_y;
    TtyClientSelection::Send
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
    pub(crate) fn with_screen_cursor<R>(&self, read: impl FnOnce(&Screen, Point) -> R) -> R {
        let screen = self.screen();
        let border = u32::from(!self.borderless());
        let cursor = screen.cursor();
        read(
            screen,
            Point {
                x: self.px + border + cursor.x,
                y: self.py + border + cursor.y,
            },
        )
    }

    pub(crate) fn checks_content(&self) -> bool {
        self.checks_content
    }

    pub(crate) fn ranges(&self) -> &VisibleRanges {
        &self.r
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
        self.r
            .exclude_overlay(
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
            );
        &mut self.r
    }

    pub(crate) fn draw(core: &CoreState, client_key: ClientKey) {
        let job = core.with_registry(|registry| {
            registry
                .client(client_key)?
                .overlay()?
                .job
        });
        let Some(job) = job else { return };
        if !popup_reapply_styles(core, client_key, job) {
            return;
        }
        let drawing = core.with_registry(|registry| {
            let popup = registry
                .client(client_key)?
                .overlay()?;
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
                .overlay()
                .expect("popup");
            ctx.screen_mut()
                .set_hyperlinks(
                    popup
                        .screen()
                        .hyperlinks()
                        .cloned(),
                );
            if popup.border_lines == BoxLines::BOX_LINES_NONE {
                ctx.cursor_move(Some(0), Some(0), false);
                ctx.fast_copy(popup.screen(), 0, 0, width, height);
            } else if let Some((inner_width, inner_height)) = popup_interior_size(width, height) {
                ctx.draw_box(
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
                ctx.fast_copy(popup.screen(), 0, 0, inner_width, inner_height);
            }
        });
        ctx.finish();
        drop(ctx);
        if defaults.foreground == Colour::Default {
            defaults.foreground = palette.foreground();
        }
        if defaults.background == Colour::Default {
            defaults.background = palette.background();
        }
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .expect("popup client")
                .overlay_mut()
                .expect("popup")
                .checks_content = false;
        });
        let style = TtyCellStyle::new(&defaults, Some(&palette), 0, screen.hyperlinks());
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
                .and_then(|client| client.overlay_mut())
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
                        client.set_exit_status(self.status);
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
        .jobs_mut()
        .take_output(job)
        .expect("an updating job is still registered");
    if bytes.is_empty() {
        return;
    }
    let core = io.core();
    let frame = core.with_registry_mut(|registry| {
        let popup = popup_for_job(registry, client, job)?;
        popup.checks_content = false;
        let screen = popup
            .s
            .take()
            .expect("popup screen is with its writer");
        let owner = popup
            .ictx
            .as_ref()
            .expect("running popup has no input parser")
            .owner();
        let target = PopupWriterTarget::new(
            client,
            job,
            popup.defaults,
            Rc::new(
                popup
                    .palette
                    .borrow()
                    .clone(),
            ),
            popup.borderless(),
            Point {
                x: popup.px,
                y: popup.py,
            },
        );
        Some((screen, owner, target))
    });
    let Some((mut screen, owner, target)) = frame else {
        return;
    };
    let replies = core
        .with_input_parser(owner, |parser| {
            input_parse_screen(
                core,
                parser,
                screen.as_mut(),
                Some(popup_init_ctx_cb),
                WriterTarget::Popup(target),
                &bytes,
            );
            parser.take_replies()
        })
        .expect("running popup parser is registered");
    let restored = core.with_registry_mut(|registry| {
        let popup = popup_for_job(registry, client, job)?;
        popup.s = Some(screen);
        popup.checks_content = true;
        Some(())
    });
    if restored.is_some() && !replies.is_empty() {
        let _ = io
            .jobs_mut()
            .write(job, &replies);
    }
}
fn popup_job_complete_cb(job: JobId, client: ClientKey, io: &mut crate::app::driver::IoContext<'_>) {
    let status = io
        .jobs()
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
            let popup = client.overlay_mut()?;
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
        ClientView::new(io.core(), client).clear_overlay();
    }
}
impl PopupState {
    /// Updates popup appearance, preserving its close policy when `flags` is absent.
    pub(crate) fn modify(
        io: &IoContext<'_>,
        client_key: ClientKey,
        title: Option<&[u8]>,
        style: Option<&[u8]>,
        border_style: Option<&[u8]>,
        lines: BoxLines,
        flags: Option<PopupFlags>,
    ) {
        let core = io.core();
        let resize = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("popup client");
            let popup = client
                .overlay_mut()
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
                    .screen_mut()
                    .resize(width, height, true);
            }
            if lines != BoxLines::BOX_LINES_DEFAULT {
                popup.border_lines = lines;
            }
            if let Some(flags) = flags {
                popup.flags = flags;
            }
            dimensions.map(|(width, height)| (popup.job, width, height))
        });
        if let Some((job, width, height)) = resize {
            popup_job_request(core, job, |job| JobRequest::Resize(job, width, height));
        }
        if lines != BoxLines::BOX_LINES_DEFAULT {
            TtyClient::new(core, client_key).resize(io.resources());
        }
        core.with_registry_mut(|registry| {
            if let Some(client) = registry.client_mut(client_key) {
                client.request_redraw();
            }
        });
    }
}
/// Borrowed launch inputs for a job-backed popup.
pub(crate) struct PopupDisplayOptions<'a> {
    pub(crate) flags: PopupFlags,
    pub(crate) lines: BoxLines,
    pub(crate) item: Option<QueueItemId>,
    pub(crate) area: Rect,
    pub(crate) environment: Option<&'a Environment>,
    pub(crate) command: JobCommand<'a>,
    pub(crate) cwd: Option<&'a [u8]>,
    pub(crate) title: Option<&'a [u8]>,
    pub(crate) session: Option<SessionKey>,
    pub(crate) styles: [Option<&'a [u8]>; 2],
}

/// Displays a job-backed popup, returning whether launch and installation succeeded.
pub(crate) fn popup_display(
    io: &mut crate::app::driver::IoContext<'_>,
    client: ClientKey,
    mut options: PopupDisplayOptions<'_>,
) -> bool {
    let origin = options
        .area
        .origin;
    let extent = options
        .area
        .size;
    let core = io.core();
    let (window_options, client_size) = core.with_registry(|registry| {
        let client = registry
            .client(client)
            .expect("popup client is registered");
        let session = options
            .session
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
            client
                .tty()
                .size(),
        )
    });
    let option_view = core.options(window_options);
    if options.lines == BoxLines::BOX_LINES_DEFAULT {
        options.lines = BoxLines::from_option(option_number(core, window_options, b"popup-border-lines"));
    }
    let size = if options.lines == BoxLines::BOX_LINES_NONE {
        if extent.width < 1 || extent.height < 1 {
            return false;
        }
        extent
    } else {
        let Some((inner_width, inner_height)) = popup_interior_size(extent.width, extent.height) else {
            return false;
        };
        Size {
            width: inner_width,
            height: inner_height,
        }
    };
    if client_size.width < extent.width || client_size.height < extent.height {
        return false;
    }
    let mut popup = Box::new(PopupState {
        cleanup: io
            .core()
            .cleanup_token(),
        client,
        item: options.item,
        flags: options.flags,
        title: None,
        style: None,
        border_style: None,
        border_cell: Cell::default(),
        border_lines: options.lines,
        s: Some(Box::default()),
        defaults: Cell::default(),
        palette: Rc::default(),
        r: VisibleRanges::default(),
        job: None,
        ictx: None,
        status: 128 + nix::sys::signal::Signal::SIGHUP as i32,
        px: origin.x,
        py: origin.y,
        sx: extent.width,
        sy: extent.height,
        ppx: origin.x,
        ppy: origin.y,
        psx: extent.width,
        psy: extent.height,
        dragging: PopupDrag::Off,
        dx: 0,
        dy: 0,
        lx: 0,
        ly: 0,
        lb: 0,
        checks_content: true,
    });
    if let Some(title) = options.title {
        popup.title = Some(BString::from(c_string_bytes(title)));
    }
    if let Some(style) = options.styles[0] {
        popup.style = Some(BString::from(c_string_bytes(style)));
    }
    if let Some(border_style) = options.styles[1] {
        popup.border_style = Some(BString::from(c_string_bytes(border_style)));
    }
    ClientView::new(core, client).retain();
    popup.border_cell = GRID_DEFAULT_CELL;
    popup
        .border_cell
        .apply_style(option_view, b"popup-border-style", None);
    if let Some(border_style) = options.styles[1] {
        let mut parsed = Style::from(GRID_DEFAULT_CELL);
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
        .screen_mut()
        .init(core, size.width, size.height, 0);
    popup
        .screen_mut()
        .apply_default_cursor(crate::terminal::screen::DefaultCursor::read(
            io.core()
                .options(crate::config::options::OptionOwner::GlobalWindow),
        ));
    popup
        .palette
        .borrow_mut()
        .update_from_options(io.core(), crate::config::options::OptionOwner::GlobalWindow);
    popup.defaults = GRID_DEFAULT_CELL;
    popup
        .defaults
        .apply_style(option_view, b"popup-style", None);
    if let Some(style) = options.styles[0] {
        let mut parsed = Style::from(GRID_DEFAULT_CELL);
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
        JobSpec {
            command: options.command,
            environment: options.environment,
            session: options.session,
            cwd: options.cwd,
            flags: JobFlags::NOWAIT | JobFlags::PTY | JobFlags::KEEPWRITE | JobFlags::DEFAULTSHELL,
            size,
        },
        JobCallbacks::default()
            .on_update(move |job, io| popup_job_update_cb(job, client, io))
            .on_complete(move |job, io| popup_job_complete_cb(job, client, io)),
    );
    if popup
        .job
        .is_none()
    {
        drop(popup);
        return false;
    }
    popup.ictx = Some(InputParserHandle::new_bytes(
        core,
        InputOwner::Screen {
            palette: Some(Rc::clone(&popup.palette)),
            client: Some(client),
        },
    ));
    ClientView::new(core, client).set_overlay(0, popup);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    mod display {
        use super::*;

        /// Given a bounded client, when popup dimensions cannot fit, then no job or overlay is installed.
        #[test]
        fn invalid_dimensions_leave_the_client_without_an_overlay() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for definition in crate::config::options::OPTIONS_TABLE {
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(crate::config::options::OptionScope::SERVER)
                    {
                        core.global_options()
                    } else if definition
                        .scope
                        .contains(crate::config::options::OptionScope::SESSION)
                    {
                        core.global_session_options()
                    } else {
                        core.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(&core, definition);
                }
                let session = crate::app::server_client::test_support::session(&core, b"popup-display");
                let window = core
                    .windows()
                    .create_window(20, 5, 0, 0);
                let link = core
                    .sessions()
                    .attach(session, window, 0)
                    .unwrap();
                let client = crate::app::server_client::test_support::register_test_client_with_session(
                    &core,
                    b"popup-display",
                    session,
                );
                core.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    registry
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 20,
                                height: 5,
                            },
                            Size::default(),
                        );
                });
                for (lines, size) in [
                    (
                        BoxLines::BOX_LINES_SINGLE,
                        Size {
                            width: 2,
                            height: 4,
                        },
                    ),
                    (
                        BoxLines::BOX_LINES_SINGLE,
                        Size {
                            width: 4,
                            height: 2,
                        },
                    ),
                    (
                        BoxLines::BOX_LINES_NONE,
                        Size {
                            width: 0,
                            height: 1,
                        },
                    ),
                    (
                        BoxLines::BOX_LINES_NONE,
                        Size {
                            width: 1,
                            height: 0,
                        },
                    ),
                    (
                        BoxLines::BOX_LINES_NONE,
                        Size {
                            width: 21,
                            height: 1,
                        },
                    ),
                    (
                        BoxLines::BOX_LINES_NONE,
                        Size {
                            width: 1,
                            height: 6,
                        },
                    ),
                ] {
                    // When
                    let result = popup_display(
                        &mut driver.io_context(),
                        client,
                        PopupDisplayOptions {
                            flags: PopupFlags::empty(),
                            lines,
                            item: None,
                            area: Rect {
                                origin: Point::default(),
                                size,
                            },
                            environment: None,
                            command: JobCommand::Shell(b"exit 0"),
                            cwd: None,
                            title: None,
                            session: Some(session),
                            styles: [None; 2],
                        },
                    );
                    // Then
                    assert!(!result, "dimensions {size:?}");
                    assert!(!core.with_registry(|registry| {
                        registry
                            .client(client)
                            .unwrap()
                            .has_overlay()
                    }));
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod modification {
        use super::*;

        /// A stopped popup with a bordered 8 by 6 screen, owned by a registered client.
        fn popup_client(core: &CoreState) -> ClientKey {
            let key = crate::app::server_client::test_support::register_test_client(core, b"popup-test");
            core.with_registry_mut(|registry| {
                let mut screen = Screen::default();
                screen.init(core, 6, 4, 0);
                registry
                    .client_mut(key)
                    .unwrap()
                    .install_overlay(Box::new(PopupState {
                        cleanup: core.cleanup_token(),
                        client: key,
                        item: None,
                        flags: PopupFlags::empty(),
                        title: None,
                        style: None,
                        border_style: None,
                        border_cell: Cell::default(),
                        border_lines: BoxLines::BOX_LINES_SINGLE,
                        s: Some(Box::new(screen)),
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

        /// Given a stopped popup, when flags are preserved or cleared, then only an explicit replacement changes them.
        #[test]
        fn absent_flags_preserve_close_policy_and_empty_flags_clear_it() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::terminal::tty::test_support::drawing_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let client = popup_client(&core);
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };
            for (flags, close) in
                [(Some(PopupFlags::CLOSE_ANY_KEY), true), (None, true), (Some(PopupFlags::empty()), false)]
            {
                // When
                PopupState::modify(
                    &driver.io_context(),
                    client,
                    None,
                    None,
                    None,
                    BoxLines::BOX_LINES_DEFAULT,
                    flags,
                );
                // Then
                assert_eq!(PopupState::handle_key(&core, client, &event), close);
            }
            let escape = KeyEvent {
                key: Key::from_char('\u{1b}'),
                ..KeyEvent::default()
            };
            assert!(PopupState::handle_key(&core, client, &escape));
            let mut popup = core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .take_overlay()
                    .unwrap()
            });
            popup.cleanup = Weak::new();
        }

        /// Given bordered and borderless popups, when placed, then only a border shifts the content origin.
        #[test]
        fn popup_borders_shift_the_content_origin_by_one_cell() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"popup-border");
            for (borderless, expected) in [(false, (3, 4)), (true, (2, 3))] {
                let mut context = TtyCommandContext::default();
                context.target = TtyCommandTarget::Popup {
                    client,
                    job: JobId::new(1).unwrap(),
                    borderless,
                    x: 2,
                    y: 3,
                };
                // When
                let _ = popup_set_client_cb(&core, &mut context, client);
                // Then
                assert_eq!((context.offset_x, context.offset_y), expected);
                assert_eq!((context.window_offset_x, context.window_offset_y), expected);
            }
        }

        /// Given two clients, when a popup drawing callback selects its owner, then unrelated or redrawing clients are skipped.
        #[test]
        fn drawing_callback_places_only_the_popup_owner() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"popup-owner");
            let other = crate::app::server_client::test_support::register_test_client(&core, b"popup-other");
            let mut context = TtyCommandContext::default();
            context.target = TtyCommandTarget::Popup {
                client,
                job: JobId::new(1).unwrap(),
                borderless: false,
                x: 2,
                y: 3,
            };
            // When / Then
            assert_eq!(popup_set_client_cb(&core, &mut context, other), TtyClientSelection::Skip);
            assert_eq!(popup_set_client_cb(&core, &mut context, client), TtyClientSelection::Send);
            assert_eq!((context.offset_x, context.offset_y), (3, 4));
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .request_redraw_of(crate::app::server_client::ClientFlags::REDRAW_OVERLAY)
            });
            assert_eq!(popup_set_client_cb(&core, &mut context, client), TtyClientSelection::Skip);
        }

        /// Given a popup covering the start of a line, when TTY clipping reloads it, then only uncovered cells remain.
        #[test]
        fn tty_clipping_reads_the_popup_range_table() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let client = popup_client(core);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                let popup = client
                    .overlay_mut()
                    .unwrap();
                popup.cleanup = Weak::new();
            });
            let clip = crate::terminal::tty::TtyClip::new(core, client);
            // When
            clip.prepare(
                Point {
                    x: 0,
                    y: 2,
                },
                12,
            );
            // Then
            let range = clip
                .range(0)
                .unwrap();
            assert_eq!((range.px, range.nx), (0, 0));
            let range = clip
                .range(1)
                .unwrap();
            assert_eq!((range.px, range.nx), (8, 4));
            assert!(
                clip.range(2)
                    .is_none(),
                "popup left an extra visible range"
            );
            // When
            clip.prepare(
                Point {
                    x: 0,
                    y: 6,
                },
                12,
            );
            // Then
            let range = clip
                .range(0)
                .unwrap();
            assert_eq!((range.px, range.nx), (0, 12));
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .take_overlay()
            });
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
                    .overlay_mut()
                    .unwrap();
                popup.job = Some(current);
                popup.cleanup = Weak::new();
            });
            // When / Then
            core.with_registry_mut(|registry| {
                assert!(popup_for_job(registry, client, current).is_some());
                assert!(popup_for_job(registry, client, stale).is_none());
                registry
                    .client_mut(client)
                    .unwrap()
                    .take_overlay();
            });
        }

        /// Given a popup cursor, when reading its screen, then its absolute position includes only an active border.
        #[test]
        fn screen_cursor_includes_popup_position_and_border() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let client = popup_client(core);
            core.with_registry_mut(|registry| {
                let popup = registry
                    .client_mut(client)
                    .unwrap()
                    .overlay_mut()
                    .unwrap();
                popup.cleanup = Weak::new();
                popup.px = 7;
                popup.py = 9;
                popup
                    .screen_mut()
                    .set_cursor(Point {
                        x: 2,
                        y: 3,
                    });
                for (border, expected) in [
                    (
                        BoxLines::BOX_LINES_SINGLE,
                        Point {
                            x: 10,
                            y: 13,
                        },
                    ),
                    (
                        BoxLines::BOX_LINES_NONE,
                        Point {
                            x: 9,
                            y: 12,
                        },
                    ),
                ] {
                    popup.border_lines = border;
                    // When
                    popup.with_screen_cursor(|screen, cursor| {
                        // Then
                        assert_eq!(cursor, expected, "border {border:?}");
                        assert_eq!(
                            screen.cursor(),
                            Point {
                                x: 2,
                                y: 3
                            }
                        );
                        assert_eq!(
                            (
                                screen
                                    .grid()
                                    .width(),
                                screen
                                    .grid()
                                    .height()
                            ),
                            (6, 4)
                        );
                    });
                }
                registry
                    .client_mut(client)
                    .unwrap()
                    .take_overlay();
            });
        }

        /// Given a bordered popup, when removing and restoring its border, then interior geometry follows tmux.
        #[test]
        fn border_changes_resize_the_screen_and_preserve_raw_title_bytes() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::terminal::tty::test_support::drawing_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = popup_client(&core);
            // When
            PopupState::modify(
                &driver.io_context(),
                key,
                Some(b"\xfftitle\0ignored"),
                None,
                None,
                BoxLines::BOX_LINES_NONE,
                Some(PopupFlags::CLOSE_ANY_KEY),
            );
            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                let popup = client
                    .overlay()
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
                            .screen()
                            .grid()
                            .width(),
                        popup
                            .screen()
                            .grid()
                            .height()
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
            PopupState::modify(&driver.io_context(), key, None, None, None, BoxLines::BOX_LINES_SINGLE, None);
            // Then
            let popup = core.with_registry_mut(|registry| {
                registry
                    .client_mut(key)
                    .unwrap()
                    .take_overlay()
                    .unwrap()
            });
            assert_eq!(
                (
                    popup
                        .screen()
                        .grid()
                        .width(),
                    popup
                        .screen()
                        .grid()
                        .height()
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
        let mut mouse = MouseEvent {
            x: 3,
            y: 4,
            ..MouseEvent::default()
        };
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

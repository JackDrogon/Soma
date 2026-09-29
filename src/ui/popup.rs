use crate::app::core::CoreHandle;
pub use crate::app::server_client::{Client, KeyEvent};
use crate::app::server_client::{
    server_client_clear_overlay, server_client_overlay_range, server_client_set_overlay, server_client_unref,
};
use crate::app::server_fn::server_redraw_client;
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::number as option_number;
use crate::format::FormatTree;
use crate::mux::model::ClientKey;
pub use crate::mux::session::Session;

pub use crate::mux::window::VisibleRanges;

use crate::terminal::colour::{Colour, ColourPalette};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{input_init_bytes, input_parse_screen, input_take_replies};
use crate::terminal::input_keys::{input_key_bytes, input_key_get_mouse};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    PopupWriterTarget, screen_write_box, screen_write_clearscreen, screen_write_cursormove,
    screen_write_fast_copy,
};
use crate::terminal::style::{Style, style_apply};
use crate::terminal::tty::TtyContextFlags;
use crate::terminal::tty::{Tty, TtyCommandContext, TtyCommandTarget, TtyStyleContext};
use crate::terminal::tty::{tty_palette_snapshot, tty_resize};
use crate::terminal::tty_draw::tty_draw_line;
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::menu::BoxLines;
use core::ffi::{CStr, c_void as CVoid};
use std::ptr;

pub use crate::environment::Environment;

use crate::platform::xmalloc::xstrdup;
use crate::process::job::{JobCallbacks, JobRequest, job_run};
use crate::runtime::identity::JobId;

use crate::config::key_string::{Key, KeyModifiers};
use crate::platform::libc_bindings::free;
pub type PopupCloseCallback = Option<unsafe extern "C" fn(i32, *mut ::core::ffi::c_void) -> ()>;
pub struct PopupState {
    core: CoreHandle,
    client: ClientKey,
    pub item: Option<QueueItemId>,
    pub flags: i32,
    pub title: *mut ::core::ffi::c_char,
    pub style: *mut ::core::ffi::c_char,
    pub border_style: *mut ::core::ffi::c_char,
    pub border_cell: Cell,
    pub border_lines: BoxLines,
    pub s: Screen,
    pub defaults: Cell,
    pub palette: ColourPalette,
    pub r: VisibleRanges,
    pub job: Option<JobId>,
    pub ictx: Option<Box<InputParser>>,
    pub status: i32,
    pub cb: PopupCloseCallback,
    pub arg: *mut ::core::ffi::c_void,
    pub close: i32,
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

impl PopupState {
    unsafe fn client_pointer(&self) -> *mut Client {
        self.core
            .with_registry(|registry| {
                registry
                    .client_mut(self.client)
                    .map_or(ptr::null_mut(), ptr::from_mut)
            })
    }
}

unsafe fn popup_pointer(core: CoreHandle, client: ClientKey, job: JobId) -> Option<*mut PopupState> {
    core.with_registry(|registry| {
        let client = registry.client_mut(client)?;
        let popup = client
            .overlay
            .as_deref_mut()?;
        (popup.job == Some(job)).then(|| ptr::from_mut(popup))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PopupDrag {
    Off,
    Move,
    Size,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupBorder {
    None,
    Left,
    Right,
    Top,
    Bottom,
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

pub const JOB_NOWAIT: i32 = 1;
pub const JOB_KEEPWRITE: i32 = 2;
pub const JOB_PTY: i32 = 4;
pub const JOB_DEFAULTSHELL: i32 = 8;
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
unsafe fn popup_job_request(popup: &PopupState, request: impl FnOnce(JobId) -> JobRequest) {
    let Some(job) = popup.job else {
        return;
    };
    popup
        .core
        .try_enqueue_job_request(request(job))
        .unwrap_or_else(|_| crate::fatalx!("job request queue allocation failed"));
}

impl Drop for PopupState {
    fn drop(&mut self) {
        // SAFETY: the popup owns these resources until its single Box owner is dropped.
        unsafe {
            popup_job_request(self, JobRequest::Close);
            server_client_unref(self.client_pointer());
            drop(
                self.ictx
                    .take(),
            );
            self.s
                .free();
            free(self.title as *mut CVoid);
            free(self.style as *mut CVoid);
            free(self.border_style as *mut CVoid);
        }
    }
}
unsafe fn popup_reapply_styles(core: CoreHandle, client_key: ClientKey, job: JobId) -> bool {
    let state = core.state();
    let current_owner = || {
        let popup = popup_pointer(core, client_key, job)?;
        let client = &*(*popup).client_pointer();
        let session = client
            .session()
            .as_ref()?;
        let winlink = session
            .current()
            .as_ref()?;
        let window = winlink
            .window()
            .as_ref()?;
        Some(window.option_owner())
    };
    let Some(popup_state) = popup_pointer(core, client_key, job) else {
        return false;
    };
    let popup = &*popup_state;
    let client_pointer = popup.client_pointer();
    let client = &*client_pointer;
    let session_ptr = client.session();
    if session_ptr.is_null() {
        return false;
    }
    let session = &*session_ptr;
    let winlink_pointer = session.current();
    let style = popup
        .style
        .as_ref()
        .map(|style| {
            CStr::from_ptr(style)
                .to_bytes()
                .to_vec()
        });
    let border_style = popup
        .border_style
        .as_ref()
        .map(|style| {
            CStr::from_ptr(style)
                .to_bytes()
                .to_vec()
        });
    let mut tree = FormatTree::new_with_defaults(
        client
            .core_handle
            .expect("client missing core handle"),
        None,
        client_pointer,
        session_ptr,
        winlink_pointer,
        ptr::null_mut(),
    );
    let ft = ptr::from_mut(&mut *tree);
    let Some(owner) = current_owner() else {
        return false;
    };
    let mut defaults = grid_default_cell;
    style_apply(
        &mut defaults,
        state.options(owner),
        b"popup-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    if let Some(style) = style {
        let mut parsed = Style::from(grid_default_cell);
        if state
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
    let mut border_cell = grid_default_cell;
    let Some(owner) = current_owner() else {
        return false;
    };
    style_apply(
        &mut border_cell,
        state.options(owner),
        b"popup-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    if let Some(border_style) = border_style {
        let mut parsed = Style::from(grid_default_cell);
        if state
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

    let Some(popup_state) = popup_pointer(core, client_key, job) else {
        return false;
    };
    (*popup_state).defaults = defaults;
    (*popup_state).border_cell = border_cell;
    true
}
unsafe fn popup_redraw_cb(tty_context: &TtyCommandContext) {
    let TtyCommandTarget::Popup {
        core,
        client,
        ..
    } = tty_context.target
    else {
        return;
    };
    core.with_registry(|registry| {
        let Some(client) = registry.client_mut(client) else {
            return;
        };
        client
            .flags
            .insert(crate::app::server_client::ClientFlags::REDRAW_OVERLAY);
    });
}
unsafe fn popup_set_client_cb(tty_context: &mut TtyCommandContext, c: *mut Client) -> i32 {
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
    if (*c).model_key != Some(client_key) {
        return 0;
    }
    let client = &*c;
    if client
        .flags
        .intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY)
    {
        return 0;
    }
    tty_context.visible_x = 0;
    tty_context.visible_y = 0;
    tty_context.visible_width = (*c)
        .tty
        .width;
    tty_context.visible_height = (*c)
        .tty
        .height;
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
    return 1;
}
unsafe fn popup_init_ctx_cb(
    target: crate::terminal::screen_write::WriterTarget,
    ttyctx: *mut TtyCommandContext,
) {
    let crate::terminal::screen_write::WriterTarget::Popup(target) = target else {
        unreachable!("popup writer has a non-popup target");
    };
    (*ttyctx).defaults = target.defaults;
    (*ttyctx)
        .flags
        .remove(TtyContextFlags::WINDOW_BIGGER);
    (*ttyctx)
        .style
        .set_palette_snapshot(target.palette);
    (*ttyctx).redraw = Some(popup_redraw_cb);
    (*ttyctx).set_client = Some(popup_set_client_cb);
    (*ttyctx).target = TtyCommandTarget::Popup {
        core: target.core,
        client: target.client,
        job: target.job,
        borderless: target.borderless,
        x: target.x,
        y: target.y,
    };
}
impl PopupState {
    pub(crate) fn screen_with_cursor(&mut self, cursor_x: &mut u32, cursor_y: &mut u32) -> *mut Screen {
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
        &raw mut self.s
    }

    pub(crate) fn checks_content(&self) -> bool {
        self.checks_content
    }

    pub(crate) unsafe fn visible_ranges(
        &mut self,
        line_x: u32,
        line_y: u32,
        width: u32,
    ) -> *mut crate::mux::window::VisibleRanges {
        let ranges = &raw mut self.r;
        server_client_overlay_range(self.px, self.py, self.sx, self.sy, line_x, line_y, width, ranges);
        ranges
    }

    pub(crate) unsafe fn draw(mut c: *mut Client, pd: *mut PopupState) {
        let (core, client_key, job) = ((*pd).core, (*pd).client, (*pd).job);
        let Some(job) = job else {
            return;
        };
        if !popup_reapply_styles(core, client_key, job) {
            return;
        }
        let Some(pd) = popup_pointer(core, client_key, job) else {
            return;
        };
        c = (*pd).client_pointer();
        let tty: *mut Tty = &raw mut (*c).tty;
        let mut s: Screen = Screen::default();
        let mut ctx;
        let px: u32 = (*pd).px;
        let py: u32 = (*pd).py;
        let width = (*pd).sx;
        let height = (*pd).sy;
        let palette = tty_palette_snapshot(&(*pd).palette);
        let mut defaults = (*pd).defaults;
        let mut style_ctx: TtyStyleContext = TtyStyleContext {
            defaults: ptr::null(),
            palette: ptr::from_ref(palette.as_ref()).cast_mut(),
            dim: 0,
            hyperlinks: ptr::null(),
        };
        s.init(width, height, 0);
        if let Some(links) = &(*pd)
            .s
            .hyperlinks
        {
            s.hyperlinks = Some(links.clone());
        }
        ctx = ScreenWriter::start(&mut s);
        screen_write_clearscreen(&mut ctx, Colour::Default);
        if (*pd)
            .border_lines
            .0
            == BoxLines::BOX_LINES_NONE.0
        {
            screen_write_cursormove(&mut ctx, Some(0), Some(0), false);
            screen_write_fast_copy(&mut ctx, &raw mut (*pd).s, 0, 0, width, height);
        } else if let Some((inner_width, inner_height)) = popup_interior_size(width, height) {
            screen_write_box(
                &mut ctx,
                width,
                height,
                (*pd).border_lines,
                &raw mut (*pd).border_cell,
                (*pd).title,
            );
            screen_write_cursormove(&mut ctx, Some(1), Some(1), false);
            screen_write_fast_copy(&mut ctx, &raw mut (*pd).s, 0, 0, inner_width, inner_height);
        }
        ctx.finish();
        if defaults.foreground == Colour::Default {
            defaults.foreground = palette.foreground;
        }
        if defaults.background == Colour::Default {
            defaults.background = palette.background;
        }
        style_ctx.defaults = &raw mut defaults;
        style_ctx.hyperlinks = s
            .hyperlinks
            .as_ref()
            .map_or(ptr::null(), ptr::from_ref);
        (*pd).checks_content = false;
        for row in 0..height {
            tty_draw_line(tty, &raw mut s, 0, row, width, px, py + row, &raw const style_ctx);
        }
        s.free();
        if let Some(popup) = popup_pointer(core, client_key, job) {
            (*popup).checks_content = true;
        }
    }

    pub(crate) unsafe fn close(self: Box<Self>) {
        if let Some(callback) = self.cb {
            callback(self.status, self.arg);
        }
        if let Some(item) = self.item {
            let core = self
                .core
                .state();
            if let Some(client) = core
                .queue_item(item)
                .client()
                .as_mut()
            {
                let session = client.session();
                if session.is_null() {
                    client.retval = self.status;
                }
            }
            core.continue_item(item);
        }
    }

    pub(crate) unsafe fn resize(mut c: *mut Client, pd: *mut PopupState) {
        let mut tty: *mut Tty = &raw mut (*c).tty;
        if (*pd).psy > (*tty).height {
            (*pd).sy = (*tty).height;
        } else {
            (*pd).sy = (*pd).psy;
        }
        if (*pd).psx > (*tty).width {
            (*pd).sx = (*tty).width;
        } else {
            (*pd).sx = (*pd).psx;
        }
        if (*pd).ppy > (*tty).height - (*pd).sy {
            (*pd).py = (*tty).height - (*pd).sy;
        } else {
            (*pd).py = (*pd).ppy;
        }
        if (*pd).ppx > (*tty).width - (*pd).sx {
            (*pd).px = (*tty).width - (*pd).sx;
        } else {
            (*pd).px = (*pd).ppx;
        }
        if (*pd)
            .border_lines
            .0
            == BoxLines::BOX_LINES_NONE.0
        {
            (*pd)
                .s
                .resize((*pd).sx, (*pd).sy, false);
            let (width, height) = ((*pd).sx, (*pd).sy);
            popup_job_request(&*pd, |job| JobRequest::Resize(job, width, height));
        } else if let Some((inner_width, inner_height)) = popup_interior_size((*pd).sx, (*pd).sy) {
            (*pd)
                .s
                .resize(inner_width, inner_height, false);
            popup_job_request(&*pd, |job| JobRequest::Resize(job, inner_width, inner_height));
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

unsafe fn popup_handle_drag(mut c: *mut Client, mut pd: *mut PopupState, mut m: *mut MouseEvent) {
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    if (*m).button & MOUSE_MASK_DRAG as u32 == 0 {
        (*pd).dragging = PopupDrag::Off;
    } else if (*pd).dragging == PopupDrag::Move {
        let (next_x, next_dx) = popup_drag_axis(
            (*m).x,
            (*pd).dx,
            (*pd).sx,
            (*c).tty
                .width,
        );
        let (next_y, next_dy) = popup_drag_axis(
            (*m).y,
            (*pd).dy,
            (*pd).sy,
            (*c).tty
                .height,
        );
        px = next_x;
        py = next_y;
        (*pd).px = px;
        (*pd).py = py;
        (*pd).dx = next_dx;
        (*pd).dy = next_dy;
        (*pd).ppx = px;
        (*pd).ppy = py;
        server_redraw_client(c);
    } else if (*pd).dragging == PopupDrag::Size {
        if (*pd)
            .border_lines
            .0
            == BoxLines::BOX_LINES_NONE.0
        {
            if (*m).x < (*pd).px + 1 {
                return;
            }
            if (*m).y < (*pd).py + 1 {
                return;
            }
        } else {
            if (*m).x < (*pd).px + 3 {
                return;
            }
            if (*m).y < (*pd).py + 3 {
                return;
            }
        }
        (*pd).sx = (*m).x - (*pd).px;
        (*pd).sy = (*m).y - (*pd).py;
        (*pd).psx = (*pd).sx;
        (*pd).psy = (*pd).sy;
        if (*pd)
            .border_lines
            .0
            == BoxLines::BOX_LINES_NONE.0
        {
            (*pd)
                .s
                .resize((*pd).sx, (*pd).sy, false);
            let (width, height) = ((*pd).sx, (*pd).sy);
            popup_job_request(&*pd, |job| JobRequest::Resize(job, width, height));
        } else {
            (*pd)
                .s
                .resize((*pd).sx - 2, (*pd).sy - 2, false);
            let (width, height) = ((*pd).sx - 2, (*pd).sy - 2);
            popup_job_request(&*pd, |job| JobRequest::Resize(job, width, height));
        }
        server_redraw_client(c);
    }
}
impl PopupState {
    pub(crate) unsafe fn handle_key(mut c: *mut Client, pd: *mut PopupState, event: &mut KeyEvent) -> i32 {
        let mut m: *mut MouseEvent = &raw mut (*event).m;
        let mut px: u32 = 0;
        let mut py: u32 = 0;
        let mut border = PopupBorder::None;
        's_123: {
            if (*event)
                .key
                .is_mouse()
            {
                if (*pd).dragging != PopupDrag::Off {
                    popup_handle_drag(c, pd, m);
                } else {
                    if (*pd).sx == 0
                        || (*pd).sy == 0
                        || (*m).x < (*pd).px
                        || (*m).x - (*pd).px >= (*pd).sx
                        || (*m).y < (*pd).py
                        || (*m).y - (*pd).py >= (*pd).sy
                    {
                        return 0;
                    }
                    if (*pd)
                        .border_lines
                        .0
                        != BoxLines::BOX_LINES_NONE.0
                    {
                        if (*m).x == (*pd).px {
                            border = PopupBorder::Left;
                        } else if (*m).x - (*pd).px == (*pd).sx - 1 {
                            border = PopupBorder::Right;
                        } else if (*m).y == (*pd).py {
                            border = PopupBorder::Top;
                        } else if (*m).y - (*pd).py == (*pd).sy - 1 {
                            border = PopupBorder::Bottom;
                        }
                    }
                    if !((*m).button & MOUSE_MASK_MODIFIERS as u32 == 0
                        && (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_3 as u32
                        && (border == PopupBorder::Left || border == PopupBorder::Top))
                    {
                        if (*m).button & MOUSE_MASK_MODIFIERS as u32 == MOUSE_MASK_META as u32
                            || border != PopupBorder::None && (*m).last_button & MOUSE_MASK_DRAG as u32 == 0
                        {
                            if (*m).button & MOUSE_MASK_DRAG as u32 != 0 {
                                if (*m).last_button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32 {
                                    (*pd).dragging = PopupDrag::Move;
                                } else if (*m).last_button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_3 as u32 {
                                    (*pd).dragging = PopupDrag::Size;
                                }
                                (*pd).dx = i64::from((*m).last_x) - i64::from((*pd).px);
                                (*pd).dy = i64::from((*m).last_y) - i64::from((*pd).py);
                            }
                        } else {
                            break 's_123;
                        }
                    }
                }
                (*pd).lx = (*m).x;
                (*pd).ly = (*m).y;
                (*pd).lb = (*m).button;
                return 0;
            }
        }
        if ((*pd).flags & (POPUP_CLOSEEXIT | POPUP_CLOSEEXITZERO) == 0
            || (*pd)
                .job
                .is_none())
            && ((*event).key == Key::from_char('\u{1b}')
                || (*event).key == Key::from_char('c') | KeyModifiers::CTRL)
        {
            return 1;
        }
        if (*pd)
            .job
            .is_none()
            && (*pd).flags & POPUP_CLOSEANYKEY != 0
            && !(*event)
                .key
                .is_mouse()
            && !(*event)
                .key
                .is_paste()
        {
            return 1;
        }
        if (*pd)
            .job
            .is_some()
        {
            if (*event)
                .key
                .is_mouse()
            {
                if (*pd)
                    .border_lines
                    .0
                    == BoxLines::BOX_LINES_NONE.0
                {
                    px = (*m).x - (*pd).px;
                    py = (*m).y - (*pd).py;
                } else {
                    // C forwards a border event as UINT_MAX on that axis; the
                    // mouse encoder maps this to its off-screen coordinate.
                    px = (*m).x - (*pd).px;
                    py = (*m).y - (*pd).py;
                    px = if px == 0 { u32::MAX } else { px - 1 };
                    py = if py == 0 { u32::MAX } else { py - 1 };
                }
                let Some(bytes) = input_key_get_mouse(&(*pd).s, &*m, px, py) else {
                    return 0;
                };
                popup_job_request(&*pd, |job| JobRequest::Write(job, bytes));
                return 0;
            }
            let bytes = input_key_bytes(&(*pd).s, (*event).key);
            popup_job_request(&*pd, |job| JobRequest::Write(job, bytes));
        }
        return 0;
    }
}
unsafe fn popup_job_update_cb(
    job: JobId,
    core: CoreHandle,
    client: ClientKey,
    io: &mut crate::app::driver::IoContext<'_>,
) {
    let bytes = io
        .jobs
        .take_output(job)
        .expect("an updating job is still registered");
    if bytes.is_empty() {
        return;
    }
    let Some(popup) = popup_pointer(core, client, job) else {
        return;
    };
    (*popup).checks_content = false;
    let target = PopupWriterTarget {
        core,
        client,
        job,
        defaults: (*popup).defaults,
        palette: tty_palette_snapshot(&(*popup).palette),
        borderless: (*popup)
            .border_lines
            .0
            == BoxLines::BOX_LINES_NONE.0,
        x: (*popup).px,
        y: (*popup).py,
    };
    let screen = &raw mut (*popup).s;
    let parser = (*popup)
        .ictx
        .as_deref_mut()
        .expect("running popup has no input parser");
    input_parse_screen(
        parser,
        screen,
        Some(popup_init_ctx_cb),
        crate::terminal::screen_write::WriterTarget::Popup(target),
        bytes.as_ptr(),
        bytes.len(),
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
unsafe fn popup_job_complete_cb(
    job: JobId,
    core: CoreHandle,
    client: ClientKey,
    io: &mut crate::app::driver::IoContext<'_>,
) {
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
    let Some(popup) = popup_pointer(core, client, job) else {
        return;
    };
    (*popup).status = status;
    (*popup).job = None;
    let close =
        (*popup).flags & POPUP_CLOSEEXIT != 0 || (*popup).flags & POPUP_CLOSEEXITZERO != 0 && status == 0;
    if close {
        let client_pointer = (*popup).client_pointer();
        server_client_clear_overlay(client_pointer);
    }
}
pub unsafe fn popup_present(mut c: *mut Client) -> i32 {
    return (&*c)
        .has_overlay()
        .into();
}

pub(crate) unsafe fn popup_input_ctx(c: *mut Client) -> *mut InputParser {
    let Some(popup) = (&mut *c).overlay_pointer() else {
        return ptr::null_mut();
    };
    match (*popup)
        .ictx
        .as_deref_mut()
    {
        Some(parser) => parser,
        None => ptr::null_mut(),
    }
}
pub unsafe fn popup_modify(
    mut c: *mut Client,
    mut title: *const ::core::ffi::c_char,
    mut style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut lines: BoxLines,
    mut flags: i32,
) -> i32 {
    let pd = (&mut *c)
        .overlay_pointer()
        .expect("popup missing from client");
    let core = (*pd)
        .core
        .state();
    let mut sytmp: Style = Style::default();
    if !title.is_null() {
        if !(*pd)
            .title
            .is_null()
        {
            free((*pd).title as *mut ::core::ffi::c_void);
        }
        (*pd).title = xstrdup(title);
    }
    if !border_style.is_null() {
        free((*pd).border_style as *mut ::core::ffi::c_void);
        (*pd).border_style = xstrdup(border_style);
        sytmp = Style::from((*pd).border_cell);
        if core
            .with_style_hyperlinks(|links| {
                sytmp.parse(links, (*pd).border_cell, CStr::from_ptr(border_style).to_bytes())
            })
            .is_ok()
        {
            (*pd)
                .border_cell
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .border_cell
                .background = sytmp
                .cell
                .background;
        }
    }
    if !style.is_null() {
        free((*pd).style as *mut ::core::ffi::c_void);
        (*pd).style = xstrdup(style);
        sytmp = Style::from((*pd).defaults);
        if core
            .with_style_hyperlinks(|links| sytmp.parse(links, (*pd).defaults, CStr::from_ptr(style).to_bytes()))
            .is_ok()
        {
            (*pd)
                .defaults
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .defaults
                .background = sytmp
                .cell
                .background;
        }
    }
    if lines.0 != BoxLines::BOX_LINES_DEFAULT.0 {
        if lines.0 == BoxLines::BOX_LINES_NONE.0
            && (*pd)
                .border_lines
                .0
                != lines.0
        {
            (*pd)
                .s
                .resize((*pd).sx, (*pd).sy, true);
            let (width, height) = ((*pd).sx, (*pd).sy);
            popup_job_request(&*pd, |job| JobRequest::Resize(job, width, height));
        } else if (*pd)
            .border_lines
            .0
            == BoxLines::BOX_LINES_NONE.0
            && (*pd)
                .border_lines
                .0
                != lines.0
        {
            if let Some((inner_width, inner_height)) = popup_interior_size((*pd).sx, (*pd).sy) {
                (*pd)
                    .s
                    .resize(inner_width, inner_height, true);
                popup_job_request(&*pd, |job| JobRequest::Resize(job, inner_width, inner_height));
            }
        }
        (*pd).border_lines = lines;
        tty_resize(&raw mut (*c).tty);
    }
    if flags != -1 {
        (*pd).flags = flags;
    }
    server_redraw_client(c);
    return 0;
}
pub unsafe fn popup_display(
    io: &mut crate::app::driver::IoContext<'_>,
    mut flags: i32,
    mut lines: BoxLines,
    item: Option<QueueItemId>,
    mut px: u32,
    mut py: u32,
    mut sx: u32,
    mut sy: u32,
    environment: Option<&Environment>,
    mut shellcmd: *const ::core::ffi::c_char,
    mut argc: i32,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut cwd: *const ::core::ffi::c_char,
    mut title: *const ::core::ffi::c_char,
    mut c: *mut Client,
    mut s: *mut Session,
    mut style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut cb: PopupCloseCallback,
    mut arg: *mut ::core::ffi::c_void,
) -> i32 {
    let mut pd: *mut PopupState;
    let mut jx: u32 = 0;
    let mut jy: u32 = 0;
    let mut sytmp: Style = Style::default();
    let window_pointer = if !s.is_null() {
        let session = &*s;
        let winlink = &*session.current();
        winlink.window()
    } else {
        let client = &*c;
        let session = &*client.session();
        let winlink = &*session.current();
        winlink.window()
    };
    let window = &*window_pointer;
    let option_view = io
        .core()
        .options(window.option_owner());
    if lines.0 == BoxLines::BOX_LINES_DEFAULT.0 {
        lines = BoxLines(option_number(io.core(), window.option_owner(), b"popup-border-lines") as i32);
    }
    if lines.0 == BoxLines::BOX_LINES_NONE.0 {
        if sx < 1 || sy < 1 {
            return -1;
        }
        jx = sx;
        jy = sy;
    } else {
        let Some((inner_width, inner_height)) = popup_interior_size(sx, sy) else {
            return -1;
        };
        jx = inner_width;
        jy = inner_height;
    }
    if (*c)
        .tty
        .width
        < sx
        || (*c)
            .tty
            .height
            < sy
    {
        return -1;
    }
    let core = (*c)
        .core_handle
        .expect("popup client missing core owner");
    let client_key = (*c)
        .model_key
        .expect("popup client missing model key");
    let mut popup = Box::new(PopupState {
        core,
        client: client_key,
        item,
        flags,
        title: ptr::null_mut(),
        style: ptr::null_mut(),
        border_style: ptr::null_mut(),
        border_cell: Cell::default(),
        border_lines: lines,
        s: Screen::default(),
        defaults: Cell::default(),
        palette: ColourPalette::default(),
        r: VisibleRanges::default(),
        job: None,
        ictx: None,
        status: 128 + SIGHUP,
        cb,
        arg,
        close: 0,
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
    pd = ptr::from_mut(popup.as_mut());
    if !title.is_null() {
        (*pd).title = xstrdup(title);
    }
    if !style.is_null() {
        (*pd).style = xstrdup(style);
    }
    if !border_style.is_null() {
        (*pd).border_style = xstrdup(border_style);
    }
    crate::app::server_client::server_client_add_ref(&*c);
    (*pd).border_cell = grid_default_cell;
    style_apply(
        &mut (*pd).border_cell,
        option_view,
        b"popup-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    if !border_style.is_null() {
        sytmp = Style::from(grid_default_cell);
        if io
            .core()
            .with_style_hyperlinks(|links| {
                sytmp.parse(links, (*pd).border_cell, CStr::from_ptr(border_style).to_bytes())
            })
            .is_ok()
        {
            (*pd)
                .border_cell
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .border_cell
                .background = sytmp
                .cell
                .background;
        }
    }
    (*pd)
        .border_cell
        .attributes = CellAttributes::empty();
    (*pd)
        .s
        .init(jx, jy, 0);
    (*pd)
        .s
        .set_default_cursor(
            io.core()
                .options(crate::config::options::OptionOwner::GlobalWindow),
        );
    (*pd)
        .palette
        .update_from_options(io.core(), crate::config::options::OptionOwner::GlobalWindow);
    (*pd).defaults = grid_default_cell;
    style_apply(
        &mut (*pd).defaults,
        option_view,
        b"popup-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    if !style.is_null() {
        sytmp = Style::from(grid_default_cell);
        if io
            .core()
            .with_style_hyperlinks(|links| sytmp.parse(links, (*pd).defaults, CStr::from_ptr(style).to_bytes()))
            .is_ok()
        {
            (*pd)
                .defaults
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .defaults
                .background = sytmp
                .cell
                .background;
        }
    }
    (*pd)
        .defaults
        .attributes = CellAttributes::empty();
    (*pd).job = job_run(
        io,
        shellcmd,
        argc,
        argv,
        environment,
        s,
        cwd,
        JobCallbacks {
            update: Some(Box::new(move |job, io| popup_job_update_cb(job, core, client_key, io))),
            complete: Some(Box::new(move |job, io| popup_job_complete_cb(job, core, client_key, io))),
            ..JobCallbacks::default()
        },
        JOB_NOWAIT | JOB_PTY | JOB_KEEPWRITE | JOB_DEFAULTSHELL,
        i32::try_from(jx).unwrap(),
        i32::try_from(jy).unwrap(),
    );
    if (*pd)
        .job
        .is_none()
    {
        drop(popup);
        return -1;
    }
    (*pd).ictx = Some(input_init_bytes(
        (*c).core_handle
            .expect("popup client missing core owner"),
        ptr::null_mut(),
        &raw mut (*pd).palette,
        c,
    ));
    server_client_set_overlay(c, 0, popup);
    return 0;
}

#[cfg(test)]
mod tests {
    use super::{popup_drag_axis, popup_interior_size};

    #[test]
    fn bordered_popup_has_no_drawable_interior_below_three_cells() {
        assert_eq!(popup_interior_size(2, 4), None);
        assert_eq!(popup_interior_size(4, 2), None);
        assert_eq!(popup_interior_size(3, 3), Some((1, 1)));
    }

    #[test]
    fn drag_clips_to_client_and_retains_signed_grab_offset() {
        assert_eq!(popup_drag_axis(1, 4, 6, 12), (0, 1));
        assert_eq!(popup_drag_axis(11, 1, 6, 12), (6, 5));
        assert_eq!(popup_drag_axis(2, -2, 6, 12), (0, 2));
    }
}

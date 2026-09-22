pub use crate::app::server_client::{client, key_event, mouse_event};
use crate::app::server_client::{
    server_client_clear_overlay, server_client_overlay_range, server_client_set_overlay,
    server_client_unref,
};
use crate::app::server_fn::server_redraw_client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_continue, cmdq_get_client};
pub use crate::config::options::options;
pub use crate::format::format_tree;
use crate::format::{format_create_defaults, format_free};
pub use crate::mux::session::session;
pub use crate::mux::window::{colour_palette, visible_ranges, window_pane};
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::hyperlinks::hyperlinks;
pub use crate::terminal::input::input_ctx;
use crate::terminal::input::{
    input_free, input_init_bytes, input_parse_screen, input_take_replies,
};
use crate::terminal::input_keys::input_key_bytes;
pub use crate::terminal::screen::screen;
pub use crate::terminal::screen::screen_sel;
pub use crate::terminal::screen::screen_titles;
pub use crate::terminal::screen_write::screen_write_cline;
pub use crate::terminal::screen_write::screen_write_ctx;
pub use crate::terminal::style::{
    style, style_align, style_default_type, style_list, style_range_type,
};
use crate::terminal::style::{style_apply, style_parse, style_set};
use crate::terminal::tty::tty_resize;
pub use crate::terminal::tty::{
    tty, tty_ctx, tty_ctx_redraw_cb, tty_ctx_set_client_cb, tty_style_ctx,
};
use crate::terminal::tty_draw::tty_draw_line;
pub use crate::ui::menu::box_lines;

pub use crate::environment::environ;

pub use crate::terminal::screen_write::screen_write_citem;

pub use crate::process::job::job;
use crate::process::job::{
    JobHandle, job_free, job_get_data, job_get_status, job_resize, job_run, job_take_output,
    job_write,
};

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    static mut global_w_options: *mut options;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn input_key_get_mouse(
        _: *mut screen,
        _: *mut mouse_event,
        _: u_int,
        _: u_int,
        _: *mut *const ::core::ffi::c_char,
        _: *mut size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn colour_palette_init(_: *mut colour_palette);
    unsafe fn colour_palette_free(_: *mut colour_palette);
    unsafe fn colour_palette_from_option(_: *mut colour_palette, _: *mut options);
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_fast_copy(
        _: *mut screen_write_ctx,
        _: *mut screen,
        _: u_int,
        _: u_int,
        _: u_int,
        _: u_int,
    );
    unsafe fn screen_write_box(
        _: *mut screen_write_ctx,
        _: u_int,
        _: u_int,
        _: box_lines,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_clearscreen(_: *mut screen_write_ctx, _: u_int);
    unsafe fn screen_init(_: *mut screen, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_free(_: *mut screen);
    unsafe fn screen_set_default_cursor(_: *mut screen, _: *mut options);
    unsafe fn screen_resize(_: *mut screen, _: u_int, _: u_int, _: ::core::ffi::c_int);
    unsafe fn hyperlinks_copy(_: *mut hyperlinks) -> *mut hyperlinks;
    unsafe fn hyperlinks_free(_: *mut hyperlinks);
}
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::{key_code, key_code_type};
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{free, memcpy};
pub use crate::platform::libc_bindings::{size_t, u_int, u_short, uint64_t};
pub type popup_close_cb =
    Option<unsafe extern "C" fn(::core::ffi::c_int, *mut ::core::ffi::c_void) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct popup_data {
    pub c: *mut client,
    pub item: *mut cmdq_item,
    pub flags: ::core::ffi::c_int,
    pub title: *mut ::core::ffi::c_char,
    pub style: *mut ::core::ffi::c_char,
    pub border_style: *mut ::core::ffi::c_char,
    pub border_cell: grid_cell,
    pub border_lines: box_lines,
    pub s: screen,
    pub defaults: grid_cell,
    pub palette: colour_palette,
    pub r: visible_ranges,
    pub job: JobHandle,
    pub ictx: *mut input_ctx,
    pub status: ::core::ffi::c_int,
    pub cb: popup_close_cb,
    pub arg: *mut ::core::ffi::c_void,
    pub close: ::core::ffi::c_int,
    pub px: u_int,
    pub py: u_int,
    pub sx: u_int,
    pub sy: u_int,
    pub ppx: u_int,
    pub ppy: u_int,
    pub psx: u_int,
    pub psy: u_int,
    pub dragging: C2Rust_Unnamed_39,
    pub dx: u_int,
    pub dy: u_int,
    pub lx: u_int,
    pub ly: u_int,
    pub lb: u_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_39(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_39 {
    pub const OFF: Self = Self(0);
    pub const MOVE: Self = Self(1);
    pub const SIZE: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_40(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_40 {
    pub const NONE: Self = Self(0);
    pub const LEFT: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const TOP: Self = Self(3);
    pub const BOTTOM: Self = Self(4);
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::SIGHUP;
pub const KEYC_CTRL: ::core::ffi::c_ulonglong = 0x200000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_MASK_SHIFT: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const MOUSE_MASK_META: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const MOUSE_MASK_CTRL: ::core::ffi::c_int = 16 as ::core::ffi::c_int;
pub const MOUSE_MASK_DRAG: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const MOUSE_MASK_MODIFIERS: ::core::ffi::c_int =
    MOUSE_MASK_SHIFT | MOUSE_MASK_META | MOUSE_MASK_CTRL;
pub const MOUSE_BUTTON_1: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_3: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const TTY_CTX_WINDOW_BIGGER: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_REDRAWOVERLAY: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const JOB_KEEPWRITE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const JOB_PTY: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const JOB_DEFAULTSHELL: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const POPUP_CLOSEEXIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const POPUP_CLOSEEXITZERO: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const POPUP_CLOSEANYKEY: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
unsafe extern "C" fn popup_free(mut pd: *mut popup_data) {
    server_client_unref((*pd).c);
    if !(*pd).job.is_null() {
        job_free((*pd).job.get());
    }
    if !(*pd).ictx.is_null() {
        input_free((*pd).ictx);
    }
    free((*pd).r.ranges as *mut ::core::ffi::c_void);
    screen_free(&raw mut (*pd).s);
    colour_palette_free(&raw mut (*pd).palette);
    free((*pd).title as *mut ::core::ffi::c_void);
    free((*pd).style as *mut ::core::ffi::c_void);
    free((*pd).border_style as *mut ::core::ffi::c_void);
    free(pd as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn popup_reapply_styles(mut pd: *mut popup_data) {
    let mut c: *mut client = (*pd).c;
    let mut s: *mut session = (*c).session;
    let mut o: *mut options = ::core::ptr::null_mut::<options>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut sytmp: style = style {
        gc: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    if s.is_null() {
        return;
    }
    o = (*(*(*s).curw).window).options;
    ft = format_create_defaults(
        (*c).core_handle.expect("client missing core handle"),
        ::core::ptr::null_mut::<cmdq_item>(),
        c,
        s,
        (*s).curw,
        ::core::ptr::null_mut::<window_pane>(),
    );
    memcpy(
        &raw mut (*pd).defaults as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    style_apply(
        &raw mut (*pd).defaults,
        o,
        b"popup-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    if !(*pd).style.is_null() {
        style_set(&raw mut sytmp, &raw const grid_default_cell);
        if style_parse(&raw mut sytmp, &raw mut (*pd).defaults, (*pd).style)
            == 0 as ::core::ffi::c_int
        {
            (*pd).defaults.fg = sytmp.gc.fg;
            (*pd).defaults.bg = sytmp.gc.bg;
        }
    }
    (*pd).defaults.attr = 0 as u_short;
    memcpy(
        &raw mut (*pd).border_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    style_apply(
        &raw mut (*pd).border_cell,
        o,
        b"popup-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    if !(*pd).border_style.is_null() {
        style_set(&raw mut sytmp, &raw const grid_default_cell);
        if style_parse(
            &raw mut sytmp,
            &raw mut (*pd).border_cell,
            (*pd).border_style,
        ) == 0 as ::core::ffi::c_int
        {
            (*pd).border_cell.fg = sytmp.gc.fg;
            (*pd).border_cell.bg = sytmp.gc.bg;
        }
    }
    (*pd).border_cell.attr = 0 as u_short;
    format_free(ft);
}
unsafe extern "C" fn popup_redraw_cb(mut ttyctx: *const tty_ctx) {
    let mut pd: *mut popup_data = (*ttyctx).arg as *mut popup_data;
    (*(*pd).c).flags |= CLIENT_REDRAWOVERLAY as uint64_t;
}
unsafe extern "C" fn popup_set_client_cb(
    mut ttyctx: *mut tty_ctx,
    mut c: *mut client,
) -> ::core::ffi::c_int {
    let mut pd: *mut popup_data = (*ttyctx).arg as *mut popup_data;
    if c != (*pd).c {
        return 0 as ::core::ffi::c_int;
    }
    if (*(*pd).c).flags & CLIENT_REDRAWOVERLAY as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    (*ttyctx).wox = 0 as u_int;
    (*ttyctx).woy = 0 as u_int;
    (*ttyctx).wsx = (*c).tty.sx;
    (*ttyctx).wsy = (*c).tty.sy;
    if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0 {
        (*ttyctx).rxoff = (*pd).px as ::core::ffi::c_int;
        (*ttyctx).xoff = (*ttyctx).rxoff;
        (*ttyctx).ryoff = (*pd).py as ::core::ffi::c_int;
        (*ttyctx).yoff = (*ttyctx).ryoff;
    } else {
        (*ttyctx).rxoff = (*pd).px.wrapping_add(1 as u_int) as ::core::ffi::c_int;
        (*ttyctx).xoff = (*ttyctx).rxoff;
        (*ttyctx).ryoff = (*pd).py.wrapping_add(1 as u_int) as ::core::ffi::c_int;
        (*ttyctx).yoff = (*ttyctx).ryoff;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn popup_init_ctx_cb(mut ctx: *mut screen_write_ctx, mut ttyctx: *mut tty_ctx) {
    let mut pd: *mut popup_data = (*ctx).arg as *mut popup_data;
    memcpy(
        &raw mut (*ttyctx).defaults as *mut ::core::ffi::c_void,
        &raw mut (*pd).defaults as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*ttyctx).flags &= !TTY_CTX_WINDOW_BIGGER;
    (*ttyctx).style_ctx.defaults = &raw mut (*ttyctx).defaults;
    (*ttyctx).style_ctx.palette = &raw mut (*pd).palette;
    (*ttyctx).redraw_cb =
        Some(popup_redraw_cb as unsafe extern "C" fn(*const tty_ctx) -> ()) as tty_ctx_redraw_cb;
    (*ttyctx).set_client_cb = Some(
        popup_set_client_cb
            as unsafe extern "C" fn(*mut tty_ctx, *mut client) -> ::core::ffi::c_int,
    ) as tty_ctx_set_client_cb;
    (*ttyctx).arg = pd as *mut ::core::ffi::c_void;
}
unsafe extern "C" fn popup_mode_cb(
    _c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut cx: *mut u_int,
    mut cy: *mut u_int,
) -> *mut screen {
    let mut pd: *mut popup_data = data as *mut popup_data;
    if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0 {
        *cx = (*pd).px.wrapping_add((*pd).s.cx);
        *cy = (*pd).py.wrapping_add((*pd).s.cy);
    } else {
        *cx = (*pd).px.wrapping_add(1 as u_int).wrapping_add((*pd).s.cx);
        *cy = (*pd).py.wrapping_add(1 as u_int).wrapping_add((*pd).s.cy);
    }
    return &raw mut (*pd).s;
}
unsafe extern "C" fn popup_check_cb(
    _c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
) -> *mut crate::mux::window::visible_ranges {
    let mut pd: *mut popup_data = data as *mut popup_data;
    let mut r: *mut visible_ranges = &raw mut (*pd).r;
    server_client_overlay_range((*pd).px, (*pd).py, (*pd).sx, (*pd).sy, px, py, nx, r);
    return r as *mut crate::mux::window::visible_ranges;
}
unsafe extern "C" fn popup_draw_cb(mut c: *mut client, mut data: *mut ::core::ffi::c_void) {
    let mut pd: *mut popup_data = data as *mut popup_data;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut s: screen = screen {
        title: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        titles: ::core::ptr::null_mut::<screen_titles>(),
        ntitles: 0,
        grid: ::core::ptr::null_mut::<crate::terminal::grid::grid>(),
        cx: 0,
        cy: 0,
        cstyle: crate::terminal::screen::screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        default_cstyle: crate::terminal::screen::screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        default_ccolour: 0,
        rupper: 0,
        rlower: 0,
        mode: 0,
        default_mode: 0,
        saved_cx: 0,
        saved_cy: 0,
        saved_grid: ::core::ptr::null_mut::<crate::terminal::grid::grid>(),
        saved_cell: crate::terminal::grid::grid_cell {
            data: crate::terminal::grid::utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        saved_flags: 0,
        tabs: ::core::ptr::null_mut::<bitstr_t>(),
        sel: ::core::ptr::null_mut::<screen_sel>(),
        write_list: ::core::ptr::null_mut::<screen_write_cline>(),
        hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        progress_bar: crate::terminal::screen::progress_bar {
            state: crate::terminal::screen::progress_bar_state::PROGRESS_BAR_HIDDEN,
            progress: 0,
        },
    };
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut i: u_int = 0;
    let mut px: u_int = (*pd).px;
    let mut py: u_int = (*pd).py;
    let mut defaults: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut style_ctx: tty_style_ctx = tty_style_ctx {
        defaults: ::core::ptr::null::<grid_cell>(),
        palette: ::core::ptr::null_mut::<colour_palette>(),
        dim: 0,
        hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
    };
    popup_reapply_styles(pd);
    screen_init(&raw mut s, (*pd).sx, (*pd).sy, 0 as u_int);
    if !(*pd).s.hyperlinks.is_null() {
        hyperlinks_free(s.hyperlinks);
        s.hyperlinks = hyperlinks_copy((*pd).s.hyperlinks);
    }
    screen_write_start(&raw mut ctx, &raw mut s);
    screen_write_clearscreen(&raw mut ctx, 8 as u_int);
    if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0 {
        screen_write_cursormove(
            &raw mut ctx,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_fast_copy(
            &raw mut ctx,
            &raw mut (*pd).s,
            0 as u_int,
            0 as u_int,
            (*pd).sx,
            (*pd).sy,
        );
    } else if (*pd).sx > 2 as u_int && (*pd).sy > 2 as u_int {
        screen_write_box(
            &raw mut ctx,
            (*pd).sx,
            (*pd).sy,
            (*pd).border_lines,
            &raw mut (*pd).border_cell,
            (*pd).title,
        );
        screen_write_cursormove(
            &raw mut ctx,
            1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_fast_copy(
            &raw mut ctx,
            &raw mut (*pd).s,
            0 as u_int,
            0 as u_int,
            (*pd).sx.wrapping_sub(2 as u_int),
            (*pd).sy.wrapping_sub(2 as u_int),
        );
    }
    screen_write_stop(&raw mut ctx);
    memcpy(
        &raw mut defaults as *mut ::core::ffi::c_void,
        &raw mut (*pd).defaults as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    if defaults.fg == 8 as ::core::ffi::c_int {
        defaults.fg = (*pd).palette.fg;
    }
    if defaults.bg == 8 as ::core::ffi::c_int {
        defaults.bg = (*pd).palette.bg;
    }
    style_ctx.defaults = &raw mut defaults;
    style_ctx.palette = &raw mut (*pd).palette;
    style_ctx.dim = 0 as u_int;
    style_ctx.hyperlinks = s.hyperlinks;
    (*c).overlay_check = None;
    (*c).overlay_data = NULL;
    i = 0 as u_int;
    while i < (*pd).sy {
        tty_draw_line(
            tty,
            &raw mut s,
            0 as u_int,
            i,
            (*pd).sx,
            px,
            py.wrapping_add(i),
            &raw const style_ctx,
        );
        i = i.wrapping_add(1);
    }
    screen_free(&raw mut s);
    (*c).overlay_check = Some(
        popup_check_cb
            as unsafe extern "C" fn(
                *mut client,
                *mut ::core::ffi::c_void,
                u_int,
                u_int,
                u_int,
            ) -> *mut crate::mux::window::visible_ranges,
    );
    (*c).overlay_data = pd as *mut ::core::ffi::c_void;
}
unsafe extern "C" fn popup_free_cb(_c: *mut client, mut data: *mut ::core::ffi::c_void) {
    let mut pd: *mut popup_data = data as *mut popup_data;
    let mut item: *mut cmdq_item = (*pd).item;
    if (*pd).cb.is_some() {
        (*pd).cb.expect("non-null function pointer")((*pd).status, (*pd).arg);
    }
    if !item.is_null() {
        if !cmdq_get_client(item).is_null() && (*cmdq_get_client(item)).session.is_null() {
            (*cmdq_get_client(item)).retval = (*pd).status;
        }
        cmdq_continue(item);
    }
    popup_free(pd);
}
unsafe extern "C" fn popup_resize_cb(mut c: *mut client, mut data: *mut ::core::ffi::c_void) {
    let mut pd: *mut popup_data = data as *mut popup_data;
    let mut tty: *mut tty = &raw mut (*c).tty;
    if pd.is_null() {
        return;
    }
    if (*pd).psy > (*tty).sy {
        (*pd).sy = (*tty).sy;
    } else {
        (*pd).sy = (*pd).psy;
    }
    if (*pd).psx > (*tty).sx {
        (*pd).sx = (*tty).sx;
    } else {
        (*pd).sx = (*pd).psx;
    }
    if (*pd).ppy.wrapping_add((*pd).sy) > (*tty).sy {
        (*pd).py = (*tty).sy.wrapping_sub((*pd).sy);
    } else {
        (*pd).py = (*pd).ppy;
    }
    if (*pd).ppx.wrapping_add((*pd).sx) > (*tty).sx {
        (*pd).px = (*tty).sx.wrapping_sub((*pd).sx);
    } else {
        (*pd).px = (*pd).ppx;
    }
    if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0 {
        screen_resize(
            &raw mut (*pd).s,
            (*pd).sx,
            (*pd).sy,
            0 as ::core::ffi::c_int,
        );
        if !(*pd).job.is_null() {
            job_resize((*pd).job.get(), (*pd).sx, (*pd).sy);
        }
    } else if (*pd).sx > 2 as u_int && (*pd).sy > 2 as u_int {
        screen_resize(
            &raw mut (*pd).s,
            (*pd).sx.wrapping_sub(2 as u_int),
            (*pd).sy.wrapping_sub(2 as u_int),
            0 as ::core::ffi::c_int,
        );
        if !(*pd).job.is_null() {
            job_resize(
                (*pd).job.get(),
                (*pd).sx.wrapping_sub(2 as u_int),
                (*pd).sy.wrapping_sub(2 as u_int),
            );
        }
    }
}
unsafe extern "C" fn popup_handle_drag(
    mut c: *mut client,
    mut pd: *mut popup_data,
    mut m: *mut mouse_event,
) {
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    if (*m).b & MOUSE_MASK_DRAG as u_int == 0 {
        (*pd).dragging = C2Rust_Unnamed_39::OFF;
    } else if (*pd).dragging.0 == C2Rust_Unnamed_39::MOVE.0 {
        if (*m).x < (*pd).dx {
            px = 0 as u_int;
        } else if (*m).x.wrapping_sub((*pd).dx).wrapping_add((*pd).sx) > (*c).tty.sx {
            px = (*c).tty.sx.wrapping_sub((*pd).sx);
        } else {
            px = (*m).x.wrapping_sub((*pd).dx);
        }
        if (*m).y < (*pd).dy {
            py = 0 as u_int;
        } else if (*m).y.wrapping_sub((*pd).dy).wrapping_add((*pd).sy) > (*c).tty.sy {
            py = (*c).tty.sy.wrapping_sub((*pd).sy);
        } else {
            py = (*m).y.wrapping_sub((*pd).dy);
        }
        (*pd).px = px;
        (*pd).py = py;
        (*pd).dx = (*m).x.wrapping_sub((*pd).px);
        (*pd).dy = (*m).y.wrapping_sub((*pd).py);
        (*pd).ppx = px;
        (*pd).ppy = py;
        server_redraw_client(c);
    } else if (*pd).dragging.0 == C2Rust_Unnamed_39::SIZE.0 {
        if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0 {
            if (*m).x < (*pd).px.wrapping_add(1 as u_int) {
                return;
            }
            if (*m).y < (*pd).py.wrapping_add(1 as u_int) {
                return;
            }
        } else {
            if (*m).x < (*pd).px.wrapping_add(3 as u_int) {
                return;
            }
            if (*m).y < (*pd).py.wrapping_add(3 as u_int) {
                return;
            }
        }
        (*pd).sx = (*m).x.wrapping_sub((*pd).px);
        (*pd).sy = (*m).y.wrapping_sub((*pd).py);
        (*pd).psx = (*pd).sx;
        (*pd).psy = (*pd).sy;
        if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0 {
            screen_resize(
                &raw mut (*pd).s,
                (*pd).sx,
                (*pd).sy,
                0 as ::core::ffi::c_int,
            );
            if !(*pd).job.is_null() {
                job_resize((*pd).job.get(), (*pd).sx, (*pd).sy);
            }
        } else {
            screen_resize(
                &raw mut (*pd).s,
                (*pd).sx.wrapping_sub(2 as u_int),
                (*pd).sy.wrapping_sub(2 as u_int),
                0 as ::core::ffi::c_int,
            );
            if !(*pd).job.is_null() {
                job_resize(
                    (*pd).job.get(),
                    (*pd).sx.wrapping_sub(2 as u_int),
                    (*pd).sy.wrapping_sub(2 as u_int),
                );
            }
        }
        server_redraw_client(c);
    }
}
unsafe extern "C" fn popup_key_cb(
    mut c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut event: *mut key_event,
) -> ::core::ffi::c_int {
    let mut pd: *mut popup_data = data as *mut popup_data;
    let mut m: *mut mouse_event = &raw mut (*event).m;
    let mut buf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut border: C2Rust_Unnamed_40 = C2Rust_Unnamed_40::NONE;
    's_123: {
        if (*event).key & KEYC_MASK_KEY
            == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
            || (*event).key & KEYC_MASK_TYPE
                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
                && (*event).key & KEYC_MASK_TYPE
                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int
        {
            if (*pd).dragging.0 != C2Rust_Unnamed_39::OFF.0 {
                popup_handle_drag(c, pd, m);
            } else {
                if (*m).x < (*pd).px
                    || (*m).x > (*pd).px.wrapping_add((*pd).sx).wrapping_sub(1 as u_int)
                    || (*m).y < (*pd).py
                    || (*m).y > (*pd).py.wrapping_add((*pd).sy).wrapping_sub(1 as u_int)
                {
                    return 0 as ::core::ffi::c_int;
                }
                if (*pd).border_lines.0 != box_lines::BOX_LINES_NONE.0 {
                    if (*m).x == (*pd).px {
                        border = C2Rust_Unnamed_40::LEFT;
                    } else if (*m).x == (*pd).px.wrapping_add((*pd).sx).wrapping_sub(1 as u_int) {
                        border = C2Rust_Unnamed_40::RIGHT;
                    } else if (*m).y == (*pd).py {
                        border = C2Rust_Unnamed_40::TOP;
                    } else if (*m).y == (*pd).py.wrapping_add((*pd).sy).wrapping_sub(1 as u_int) {
                        border = C2Rust_Unnamed_40::BOTTOM;
                    }
                }
                if !((*m).b & MOUSE_MASK_MODIFIERS as u_int == 0 as u_int
                    && (*m).b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_3 as u_int
                    && (border.0 == C2Rust_Unnamed_40::LEFT.0
                        || border.0 == C2Rust_Unnamed_40::TOP.0))
                {
                    if (*m).b & MOUSE_MASK_MODIFIERS as u_int == MOUSE_MASK_META as u_int
                        || border.0 != C2Rust_Unnamed_40::NONE.0
                            && (*m).lb & MOUSE_MASK_DRAG as u_int == 0
                    {
                        if (*m).b & MOUSE_MASK_DRAG as u_int != 0 {
                            if (*m).lb & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_1 as u_int {
                                (*pd).dragging = C2Rust_Unnamed_39::MOVE;
                            } else if (*m).lb & MOUSE_MASK_BUTTONS as u_int
                                == MOUSE_BUTTON_3 as u_int
                            {
                                (*pd).dragging = C2Rust_Unnamed_39::SIZE;
                            }
                            (*pd).dx = (*m).lx.wrapping_sub((*pd).px);
                            (*pd).dy = (*m).ly.wrapping_sub((*pd).py);
                        }
                    } else {
                        break 's_123;
                    }
                }
            }
            (*pd).lx = (*m).x;
            (*pd).ly = (*m).y;
            (*pd).lb = (*m).b;
            return 0 as ::core::ffi::c_int;
        }
    }
    if ((*pd).flags & (POPUP_CLOSEEXIT | POPUP_CLOSEEXITZERO) == 0 as ::core::ffi::c_int
        || (*pd).job.is_null())
        && ((*event).key == '\u{1b}' as key_code
            || (*event).key == 'c' as ::core::ffi::c_ulonglong | KEYC_CTRL)
    {
        return 1 as ::core::ffi::c_int;
    }
    if (*pd).job.is_null()
        && (*pd).flags & POPUP_CLOSEANYKEY != 0
        && !((*event).key & KEYC_MASK_KEY
            == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
            || (*event).key & KEYC_MASK_TYPE
                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
                && (*event).key & KEYC_MASK_TYPE
                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int)
        && !((*event).key & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_FUNCTION.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && ((*event).key & KEYC_MASK_KEY
                == key_code_special::KEYC_PASTE_START.0 as ::core::ffi::c_ulonglong
                || (*event).key & KEYC_MASK_KEY
                    == key_code_special::KEYC_PASTE_END.0 as ::core::ffi::c_ulonglong))
    {
        return 1 as ::core::ffi::c_int;
    }
    if !(*pd).job.is_null() {
        if (*event).key & KEYC_MASK_KEY
            == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
            || (*event).key & KEYC_MASK_TYPE
                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
                && (*event).key & KEYC_MASK_TYPE
                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int
        {
            if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0 {
                px = (*m).x.wrapping_sub((*pd).px);
                py = (*m).y.wrapping_sub((*pd).py);
            } else {
                px = (*m).x.wrapping_sub((*pd).px).wrapping_sub(1 as u_int);
                py = (*m).y.wrapping_sub((*pd).py).wrapping_sub(1 as u_int);
            }
            if input_key_get_mouse(&raw mut (*pd).s, m, px, py, &raw mut buf, &raw mut len) == 0 {
                return 0 as ::core::ffi::c_int;
            }
            let bytes = ::core::slice::from_raw_parts(buf.cast::<u8>(), len);
            let _ = job_write((*pd).job.get(), bytes);
            return 0 as ::core::ffi::c_int;
        }
        let bytes = input_key_bytes(&raw mut (*pd).s, (*event).key);
        let _ = job_write((*pd).job.get(), &bytes);
    }
    return 0 as ::core::ffi::c_int;
}
unsafe fn popup_job_update_cb(mut job: *mut job, _io: &mut crate::app::driver::IoContext<'_>) {
    let mut pd: *mut popup_data = job_get_data(job) as *mut popup_data;
    let mut c: *mut client = (*pd).c;
    let mut s: *mut screen = &raw mut (*pd).s;
    let bytes = job_take_output(job);
    if bytes.is_empty() {
        return;
    }
    (*c).overlay_check = None;
    (*c).overlay_data = NULL;
    input_parse_screen(
        (*pd).ictx,
        s,
        Some(popup_init_ctx_cb as unsafe extern "C" fn(*mut screen_write_ctx, *mut tty_ctx) -> ()),
        pd as *mut ::core::ffi::c_void,
        bytes.as_ptr(),
        bytes.len(),
    );
    (*c).overlay_check = Some(
        popup_check_cb
            as unsafe extern "C" fn(
                *mut client,
                *mut ::core::ffi::c_void,
                u_int,
                u_int,
                u_int,
            ) -> *mut crate::mux::window::visible_ranges,
    );
    (*c).overlay_data = pd as *mut ::core::ffi::c_void;
    let replies = input_take_replies((*pd).ictx);
    if !replies.is_empty() {
        let _ = job_write(job, &replies);
    }
}
unsafe fn popup_job_complete_cb(mut job: *mut job, _io: &mut crate::app::driver::IoContext<'_>) {
    let mut pd: *mut popup_data = job_get_data(job) as *mut popup_data;
    let mut status: ::core::ffi::c_int = 0;
    status = job_get_status((*pd).job.get());
    if status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        (*pd).status = (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int;
    } else if ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
        as ::core::ffi::c_schar as ::core::ffi::c_int
        >> 1 as ::core::ffi::c_int
        > 0 as ::core::ffi::c_int
    {
        (*pd).status = status & 0x7f as ::core::ffi::c_int;
    } else {
        (*pd).status = 0 as ::core::ffi::c_int;
    }
    (*pd).job = JobHandle::NULL;
    if (*pd).flags & POPUP_CLOSEEXIT != 0
        || (*pd).flags & POPUP_CLOSEEXITZERO != 0 && (*pd).status == 0 as ::core::ffi::c_int
    {
        server_client_clear_overlay((*pd).c);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn popup_present(mut c: *mut client) -> ::core::ffi::c_int {
    return ((*c).overlay_draw.is_some_and(|draw| {
        std::ptr::fn_addr_eq(
            draw,
            popup_draw_cb as unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> (),
        )
    })) as ::core::ffi::c_int;
}

pub(crate) unsafe fn popup_input_ctx(c: *mut client) -> *mut input_ctx {
    if popup_present(c) == 0 || (*c).overlay_data.is_null() {
        return ::core::ptr::null_mut();
    }
    let popup = (*c).overlay_data.cast::<popup_data>();
    (*popup).ictx
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn popup_modify(
    mut c: *mut client,
    mut title: *const ::core::ffi::c_char,
    mut style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut lines: box_lines,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut pd: *mut popup_data = (*c).overlay_data as *mut popup_data;
    let mut sytmp: style = style {
        gc: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    if !title.is_null() {
        if !(*pd).title.is_null() {
            free((*pd).title as *mut ::core::ffi::c_void);
        }
        (*pd).title = xstrdup(title);
    }
    if !border_style.is_null() {
        free((*pd).border_style as *mut ::core::ffi::c_void);
        (*pd).border_style = xstrdup(border_style);
        style_set(&raw mut sytmp, &raw mut (*pd).border_cell);
        if style_parse(&raw mut sytmp, &raw mut (*pd).border_cell, border_style)
            == 0 as ::core::ffi::c_int
        {
            (*pd).border_cell.fg = sytmp.gc.fg;
            (*pd).border_cell.bg = sytmp.gc.bg;
        }
    }
    if !style.is_null() {
        free((*pd).style as *mut ::core::ffi::c_void);
        (*pd).style = xstrdup(style);
        style_set(&raw mut sytmp, &raw mut (*pd).defaults);
        if style_parse(&raw mut sytmp, &raw mut (*pd).defaults, style) == 0 as ::core::ffi::c_int {
            (*pd).defaults.fg = sytmp.gc.fg;
            (*pd).defaults.bg = sytmp.gc.bg;
        }
    }
    if lines.0 != box_lines::BOX_LINES_DEFAULT.0 {
        if lines.0 == box_lines::BOX_LINES_NONE.0 && (*pd).border_lines.0 != lines.0 {
            screen_resize(
                &raw mut (*pd).s,
                (*pd).sx,
                (*pd).sy,
                1 as ::core::ffi::c_int,
            );
            job_resize((*pd).job.get(), (*pd).sx, (*pd).sy);
        } else if (*pd).border_lines.0 == box_lines::BOX_LINES_NONE.0
            && (*pd).border_lines.0 != lines.0
        {
            screen_resize(
                &raw mut (*pd).s,
                (*pd).sx.wrapping_sub(2 as u_int),
                (*pd).sy.wrapping_sub(2 as u_int),
                1 as ::core::ffi::c_int,
            );
            job_resize(
                (*pd).job.get(),
                (*pd).sx.wrapping_sub(2 as u_int),
                (*pd).sy.wrapping_sub(2 as u_int),
            );
        }
        (*pd).border_lines = lines;
        tty_resize(&raw mut (*c).tty);
    }
    if flags != -1 as ::core::ffi::c_int {
        (*pd).flags = flags;
    }
    server_redraw_client(c);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn popup_display(
    io: &mut crate::app::driver::IoContext<'_>,
    mut flags: ::core::ffi::c_int,
    mut lines: box_lines,
    mut item: *mut cmdq_item,
    mut px: u_int,
    mut py: u_int,
    mut sx: u_int,
    mut sy: u_int,
    mut env: *mut environ,
    mut shellcmd: *const ::core::ffi::c_char,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut cwd: *const ::core::ffi::c_char,
    mut title: *const ::core::ffi::c_char,
    mut c: *mut client,
    mut s: *mut session,
    mut style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut cb: popup_close_cb,
    mut arg: *mut ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut pd: *mut popup_data = ::core::ptr::null_mut::<popup_data>();
    let mut jx: u_int = 0;
    let mut jy: u_int = 0;
    let mut o: *mut options = ::core::ptr::null_mut::<options>();
    let mut sytmp: style = style {
        gc: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    if !s.is_null() {
        o = (*(*(*s).curw).window).options;
    } else {
        o = (*(*(*(*c).session).curw).window).options;
    }
    if lines.0 == box_lines::BOX_LINES_DEFAULT.0 {
        lines = box_lines(options_get_number(
            o,
            b"popup-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
        ) as ::core::ffi::c_int);
    }
    if lines.0 == box_lines::BOX_LINES_NONE.0 {
        if sx < 1 as u_int || sy < 1 as u_int {
            return -1 as ::core::ffi::c_int;
        }
        jx = sx;
        jy = sy;
    } else {
        if sx < 3 as u_int || sy < 3 as u_int {
            return -1 as ::core::ffi::c_int;
        }
        jx = sx.wrapping_sub(2 as u_int);
        jy = sy.wrapping_sub(2 as u_int);
    }
    if (*c).tty.sx < sx || (*c).tty.sy < sy {
        return -1 as ::core::ffi::c_int;
    }
    pd = xcalloc(1 as size_t, ::core::mem::size_of::<popup_data>()) as *mut popup_data;
    (*pd).item = item;
    (*pd).flags = flags;
    if !title.is_null() {
        (*pd).title = xstrdup(title);
    }
    if !style.is_null() {
        (*pd).style = xstrdup(style);
    }
    if !border_style.is_null() {
        (*pd).border_style = xstrdup(border_style);
    }
    (*pd).c = c;
    (*(*pd).c).references += 1;
    (*pd).cb = cb;
    (*pd).arg = arg;
    (*pd).status = 128 as ::core::ffi::c_int + SIGHUP;
    (*pd).border_lines = lines;
    memcpy(
        &raw mut (*pd).border_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    style_apply(
        &raw mut (*pd).border_cell,
        o,
        b"popup-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    if !border_style.is_null() {
        style_set(&raw mut sytmp, &raw const grid_default_cell);
        if style_parse(&raw mut sytmp, &raw mut (*pd).border_cell, border_style)
            == 0 as ::core::ffi::c_int
        {
            (*pd).border_cell.fg = sytmp.gc.fg;
            (*pd).border_cell.bg = sytmp.gc.bg;
        }
    }
    (*pd).border_cell.attr = 0 as u_short;
    screen_init(&raw mut (*pd).s, jx, jy, 0 as u_int);
    screen_set_default_cursor(&raw mut (*pd).s, global_w_options);
    colour_palette_init(&raw mut (*pd).palette);
    colour_palette_from_option(&raw mut (*pd).palette, global_w_options);
    memcpy(
        &raw mut (*pd).defaults as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    style_apply(
        &raw mut (*pd).defaults,
        o,
        b"popup-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    if !style.is_null() {
        style_set(&raw mut sytmp, &raw const grid_default_cell);
        if style_parse(&raw mut sytmp, &raw mut (*pd).defaults, style) == 0 as ::core::ffi::c_int {
            (*pd).defaults.fg = sytmp.gc.fg;
            (*pd).defaults.bg = sytmp.gc.bg;
        }
    }
    (*pd).defaults.attr = 0 as u_short;
    (*pd).px = px;
    (*pd).py = py;
    (*pd).sx = sx;
    (*pd).sy = sy;
    (*pd).ppx = px;
    (*pd).ppy = py;
    (*pd).psx = sx;
    (*pd).psy = sy;
    (*pd).job = JobHandle::new(job_run(
        io,
        shellcmd,
        argc,
        argv,
        env,
        s,
        cwd,
        Some(popup_job_update_cb),
        Some(popup_job_complete_cb),
        None,
        pd as *mut ::core::ffi::c_void,
        JOB_NOWAIT | JOB_PTY | JOB_KEEPWRITE | JOB_DEFAULTSHELL,
        jx as ::core::ffi::c_int,
        jy as ::core::ffi::c_int,
    ));
    if (*pd).job.is_null() {
        popup_free(pd);
        return -1 as ::core::ffi::c_int;
    }
    (*pd).ictx = input_init_bytes(
        (*c).core_handle.expect("popup client missing core owner"),
        ::core::ptr::null_mut::<window_pane>(),
        &raw mut (*pd).palette,
        c,
    );
    server_client_set_overlay(
        c,
        0 as u_int,
        Some(
            popup_check_cb
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    u_int,
                    u_int,
                    u_int,
                ) -> *mut crate::mux::window::visible_ranges,
        ),
        Some(
            popup_mode_cb
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *mut u_int,
                    *mut u_int,
                ) -> *mut screen,
        ),
        Some(popup_draw_cb as unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()),
        Some(
            popup_key_cb
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *mut key_event,
                ) -> ::core::ffi::c_int,
        ),
        Some(popup_free_cb as unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()),
        Some(popup_resize_cb as unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()),
        pd as *mut ::core::ffi::c_void,
    );
    return 0 as ::core::ffi::c_int;
}

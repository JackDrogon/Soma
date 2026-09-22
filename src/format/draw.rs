use crate::platform::libc_bindings::{free, memcpy, memset, strcmp, strlcpy, strlen};
pub use crate::terminal::screen::screen;
pub use crate::terminal::screen_write::screen_write_ctx;

pub use crate::mux::window::window_pane;
pub use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::hyperlinks::hyperlinks;
pub use crate::terminal::screen::screen_sel;
pub use crate::terminal::screen::screen_titles;
pub use crate::terminal::screen_write::screen_write_cline;

pub use crate::terminal::screen_write::screen_write_citem;

pub use crate::terminal::style::{style, style_align, style_default_type, style_list};
use crate::terminal::style::{style_copy, style_link, style_parse, style_set, style_tostring};

pub use crate::terminal::utf8::utf8_state;
use crate::terminal::utf8::{utf8_append, utf8_open, utf8_set};

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xstrndup(_: *const ::core::ffi::c_char, _: size_t) -> *mut ::core::ffi::c_char;
    unsafe fn format_skip(
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_putc(_: *mut screen_write_ctx, _: *const grid_cell, _: u_char);
    unsafe fn screen_write_fast_copy(
        _: *mut screen_write_ctx,
        _: *mut screen,
        _: u_int,
        _: u_int,
        _: u_int,
        _: u_int,
    );
    unsafe fn screen_write_clearendofline(_: *mut screen_write_ctx, _: u_int);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_cell(_: *mut screen_write_ctx, _: *const grid_cell);
    unsafe fn screen_init(_: *mut screen, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_free(_: *mut screen);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn hyperlinks_put(
        _: *mut hyperlinks,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> u_int;
}
pub use crate::platform::libc_bindings::bitstr_t;
pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_range_type(pub ::core::ffi::c_uint);
impl style_range_type {
    pub const STYLE_RANGE_NONE: Self = Self(0);
    pub const STYLE_RANGE_LEFT: Self = Self(1);
    pub const STYLE_RANGE_RIGHT: Self = Self(2);
    pub const STYLE_RANGE_PANE: Self = Self(3);
    pub const STYLE_RANGE_WINDOW: Self = Self(4);
    pub const STYLE_RANGE_SESSION: Self = Self(5);
    pub const STYLE_RANGE_USER: Self = Self(6);
    pub const STYLE_RANGE_CONTROL: Self = Self(7);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_line_entry {
    pub expanded: *mut ::core::ffi::c_char,
    pub ranges: style_ranges,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_ranges {
    pub tqh_first: *mut style_range,
    pub tqh_last: *mut *mut style_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_range {
    pub r#type: style_range_type,
    pub argument: u_int,
    pub string: [::core::ffi::c_char; 16],
    pub start: u_int,
    pub end: u_int,
    pub entry: C2Rust_Unnamed_29,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_29 {
    pub tqe_next: *mut style_range,
    pub tqe_prev: *mut *mut style_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct format_range {
    pub index: u_int,
    pub s: *mut screen,
    pub start: u_int,
    pub end: u_int,
    pub r#type: style_range_type,
    pub argument: u_int,
    pub string: [::core::ffi::c_char; 16],
    pub entry: C2Rust_Unnamed_38,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub tqe_next: *mut format_range,
    pub tqe_prev: *mut *mut format_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct format_ranges {
    pub tqh_first: *mut format_range,
    pub tqh_last: *mut *mut format_range,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_39(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_39 {
    pub const LEFT: Self = Self(0);
    pub const CENTRE: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const ABSOLUTE_CENTRE: Self = Self(3);
    pub const LIST: Self = Self(4);
    pub const LIST_LEFT: Self = Self(5);
    pub const LIST_RIGHT: Self = Self(6);
    pub const AFTER: Self = Self(7);
    pub const TOTAL: Self = Self(8);
}
unsafe extern "C" fn format_is_type(
    mut fr: *mut format_range,
    mut sy: *mut style,
) -> ::core::ffi::c_int {
    if (*fr).r#type.0 != (*sy).range_type.0 {
        return 0 as ::core::ffi::c_int;
    }
    match (*fr).r#type {
        style_range_type::STYLE_RANGE_NONE
        | style_range_type::STYLE_RANGE_LEFT
        | style_range_type::STYLE_RANGE_RIGHT
        | style_range_type::STYLE_RANGE_CONTROL => return 1 as ::core::ffi::c_int,
        style_range_type::STYLE_RANGE_PANE
        | style_range_type::STYLE_RANGE_WINDOW
        | style_range_type::STYLE_RANGE_SESSION => {
            return ((*fr).argument == (*sy).range_argument) as ::core::ffi::c_int;
        }
        style_range_type::STYLE_RANGE_USER => {
            return (strcmp(
                &raw mut (*fr).string as *mut ::core::ffi::c_char,
                &raw mut (*sy).range_string as *mut ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
        }
        _ => {}
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn format_free_range(mut frs: *mut format_ranges, mut fr: *mut format_range) {
    if !(*fr).entry.tqe_next.is_null() {
        (*(*fr).entry.tqe_next).entry.tqe_prev = (*fr).entry.tqe_prev;
    } else {
        (*frs).tqh_last = (*fr).entry.tqe_prev;
    }
    *(*fr).entry.tqe_prev = (*fr).entry.tqe_next;
    free(fr as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn format_update_ranges(
    mut frs: *mut format_ranges,
    mut s: *mut screen,
    mut offset: u_int,
    mut start: u_int,
    mut width: u_int,
) {
    let mut fr: *mut format_range = ::core::ptr::null_mut::<format_range>();
    let mut fr1: *mut format_range = ::core::ptr::null_mut::<format_range>();
    if frs.is_null() {
        return;
    }
    fr = (*frs).tqh_first;
    while !fr.is_null() && {
        fr1 = (*fr).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*fr).s == s {
            if (*fr).end <= start || (*fr).start >= start.wrapping_add(width) {
                format_free_range(frs, fr);
            } else {
                if (*fr).start < start {
                    (*fr).start = start;
                }
                if (*fr).end > start.wrapping_add(width) {
                    (*fr).end = start.wrapping_add(width);
                }
                if (*fr).start == (*fr).end {
                    format_free_range(frs, fr);
                } else {
                    (*fr).start = (*fr).start.wrapping_sub(start);
                    (*fr).end = (*fr).end.wrapping_sub(start);
                    (*fr).start = (*fr).start.wrapping_add(offset);
                    (*fr).end = (*fr).end.wrapping_add(offset);
                }
            }
        }
        fr = fr1;
    }
}
unsafe extern "C" fn format_draw_put(
    mut octx: *mut screen_write_ctx,
    mut ocx: u_int,
    mut ocy: u_int,
    mut s: *mut screen,
    mut frs: *mut format_ranges,
    mut offset: u_int,
    mut start: u_int,
    mut width: u_int,
) {
    screen_write_cursormove(
        octx,
        ocx.wrapping_add(offset) as ::core::ffi::c_int,
        ocy as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_fast_copy(octx, s, start, 0 as u_int, width, 1 as u_int);
    format_update_ranges(frs, s, offset, start, width);
}
unsafe extern "C" fn format_draw_put_list(
    mut octx: *mut screen_write_ctx,
    mut ocx: u_int,
    mut ocy: u_int,
    mut offset: u_int,
    mut width: u_int,
    mut list: *mut screen,
    mut list_left: *mut screen,
    mut list_right: *mut screen,
    mut focus_start: ::core::ffi::c_int,
    mut focus_end: ::core::ffi::c_int,
    mut frs: *mut format_ranges,
) {
    let mut start: u_int = 0;
    let mut focus_centre: u_int = 0;
    if width >= (*list).cx {
        format_draw_put(octx, ocx, ocy, list, frs, offset, 0 as u_int, width);
        return;
    }
    focus_centre = (focus_start + (focus_end - focus_start) / 2 as ::core::ffi::c_int) as u_int;
    if focus_centre < width.wrapping_div(2 as u_int) {
        start = 0 as u_int;
    } else {
        start = focus_centre.wrapping_sub(width.wrapping_div(2 as u_int));
    }
    if start.wrapping_add(width) > (*list).cx {
        start = (*list).cx.wrapping_sub(width);
    }
    if start != 0 as u_int && width > (*list_left).cx {
        screen_write_cursormove(
            octx,
            ocx.wrapping_add(offset) as ::core::ffi::c_int,
            ocy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_fast_copy(
            octx,
            list_left,
            0 as u_int,
            0 as u_int,
            (*list_left).cx,
            1 as u_int,
        );
        offset = offset.wrapping_add((*list_left).cx);
        start = start.wrapping_add((*list_left).cx);
        width = width.wrapping_sub((*list_left).cx);
    }
    if start.wrapping_add(width) < (*list).cx && width > (*list_right).cx {
        screen_write_cursormove(
            octx,
            ocx.wrapping_add(offset)
                .wrapping_add(width)
                .wrapping_sub((*list_right).cx) as ::core::ffi::c_int,
            ocy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_fast_copy(
            octx,
            list_right,
            0 as u_int,
            0 as u_int,
            (*list_right).cx,
            1 as u_int,
        );
        width = width.wrapping_sub((*list_right).cx);
    }
    format_draw_put(octx, ocx, ocy, list, frs, offset, start, width);
}
unsafe extern "C" fn format_draw_none(
    mut octx: *mut screen_write_ctx,
    mut available: u_int,
    mut ocx: u_int,
    mut ocy: u_int,
    mut left: *mut screen,
    mut centre: *mut screen,
    mut right: *mut screen,
    mut abs_centre: *mut screen,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u_int = 0;
    let mut width_centre: u_int = 0;
    let mut width_right: u_int = 0;
    let mut width_abs_centre: u_int = 0;
    width_left = (*left).cx;
    width_centre = (*centre).cx;
    width_right = (*right).cx;
    width_abs_centre = (*abs_centre).cx;
    while width_left
        .wrapping_add(width_centre)
        .wrapping_add(width_right)
        > available
    {
        if width_centre > 0 as u_int {
            width_centre = width_centre.wrapping_sub(1);
        } else if width_right > 0 as u_int {
            width_right = width_right.wrapping_sub(1);
        } else {
            width_left = width_left.wrapping_sub(1);
        }
    }
    format_draw_put(
        octx, ocx, ocy, left, frs, 0 as u_int, 0 as u_int, width_left,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available.wrapping_sub(width_right),
        (*right).cx.wrapping_sub(width_right),
        width_right,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        width_left
            .wrapping_add(
                available
                    .wrapping_sub(width_right)
                    .wrapping_sub(width_left)
                    .wrapping_div(2 as u_int),
            )
            .wrapping_sub(width_centre.wrapping_div(2 as u_int)),
        (*centre)
            .cx
            .wrapping_div(2 as u_int)
            .wrapping_sub(width_centre.wrapping_div(2 as u_int)),
        width_centre,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(
        octx,
        ocx,
        ocy,
        abs_centre,
        frs,
        available
            .wrapping_sub(width_abs_centre)
            .wrapping_div(2 as u_int),
        0 as u_int,
        width_abs_centre,
    );
}
unsafe extern "C" fn format_draw_left(
    mut octx: *mut screen_write_ctx,
    mut available: u_int,
    mut ocx: u_int,
    mut ocy: u_int,
    mut left: *mut screen,
    mut centre: *mut screen,
    mut right: *mut screen,
    mut abs_centre: *mut screen,
    mut list: *mut screen,
    mut list_left: *mut screen,
    mut list_right: *mut screen,
    mut after: *mut screen,
    mut focus_start: ::core::ffi::c_int,
    mut focus_end: ::core::ffi::c_int,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u_int = 0;
    let mut width_centre: u_int = 0;
    let mut width_right: u_int = 0;
    let mut width_list: u_int = 0;
    let mut width_after: u_int = 0;
    let mut width_abs_centre: u_int = 0;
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
    width_left = (*left).cx;
    width_centre = (*centre).cx;
    width_right = (*right).cx;
    width_abs_centre = (*abs_centre).cx;
    width_list = (*list).cx;
    width_after = (*after).cx;
    while width_left
        .wrapping_add(width_centre)
        .wrapping_add(width_right)
        .wrapping_add(width_list)
        .wrapping_add(width_after)
        > available
    {
        if width_centre > 0 as u_int {
            width_centre = width_centre.wrapping_sub(1);
        } else if width_list > 0 as u_int {
            width_list = width_list.wrapping_sub(1);
        } else if width_right > 0 as u_int {
            width_right = width_right.wrapping_sub(1);
        } else if width_after > 0 as u_int {
            width_after = width_after.wrapping_sub(1);
        } else {
            width_left = width_left.wrapping_sub(1);
        }
    }
    if width_list == 0 as u_int {
        screen_write_start(&raw mut ctx, left);
        screen_write_fast_copy(
            &raw mut ctx,
            after,
            0 as u_int,
            0 as u_int,
            width_after,
            1 as u_int,
        );
        screen_write_stop(&raw mut ctx);
        format_draw_none(
            octx, available, ocx, ocy, left, centre, right, abs_centre, frs,
        );
        return;
    }
    format_draw_put(
        octx, ocx, ocy, left, frs, 0 as u_int, 0 as u_int, width_left,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available.wrapping_sub(width_right),
        (*right).cx.wrapping_sub(width_right),
        width_right,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        after,
        frs,
        width_left.wrapping_add(width_list),
        0 as u_int,
        width_after,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        width_left
            .wrapping_add(width_list)
            .wrapping_add(width_after)
            .wrapping_add(
                available
                    .wrapping_sub(width_right)
                    .wrapping_sub(
                        width_left
                            .wrapping_add(width_list)
                            .wrapping_add(width_after),
                    )
                    .wrapping_div(2 as u_int),
            )
            .wrapping_sub(width_centre.wrapping_div(2 as u_int)),
        (*centre)
            .cx
            .wrapping_div(2 as u_int)
            .wrapping_sub(width_centre.wrapping_div(2 as u_int)),
        width_centre,
    );
    if focus_start == -1 as ::core::ffi::c_int || focus_end == -1 as ::core::ffi::c_int {
        focus_end = 0 as ::core::ffi::c_int;
        focus_start = focus_end;
    }
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        width_left,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(
        octx,
        ocx,
        ocy,
        abs_centre,
        frs,
        available
            .wrapping_sub(width_abs_centre)
            .wrapping_div(2 as u_int),
        0 as u_int,
        width_abs_centre,
    );
}
unsafe extern "C" fn format_draw_centre(
    mut octx: *mut screen_write_ctx,
    mut available: u_int,
    mut ocx: u_int,
    mut ocy: u_int,
    mut left: *mut screen,
    mut centre: *mut screen,
    mut right: *mut screen,
    mut abs_centre: *mut screen,
    mut list: *mut screen,
    mut list_left: *mut screen,
    mut list_right: *mut screen,
    mut after: *mut screen,
    mut focus_start: ::core::ffi::c_int,
    mut focus_end: ::core::ffi::c_int,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u_int = 0;
    let mut width_centre: u_int = 0;
    let mut width_right: u_int = 0;
    let mut middle: u_int = 0;
    let mut width_list: u_int = 0;
    let mut width_after: u_int = 0;
    let mut width_abs_centre: u_int = 0;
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
    width_left = (*left).cx;
    width_centre = (*centre).cx;
    width_right = (*right).cx;
    width_abs_centre = (*abs_centre).cx;
    width_list = (*list).cx;
    width_after = (*after).cx;
    while width_left
        .wrapping_add(width_centre)
        .wrapping_add(width_right)
        .wrapping_add(width_list)
        .wrapping_add(width_after)
        > available
    {
        if width_list > 0 as u_int {
            width_list = width_list.wrapping_sub(1);
        } else if width_after > 0 as u_int {
            width_after = width_after.wrapping_sub(1);
        } else if width_centre > 0 as u_int {
            width_centre = width_centre.wrapping_sub(1);
        } else if width_right > 0 as u_int {
            width_right = width_right.wrapping_sub(1);
        } else {
            width_left = width_left.wrapping_sub(1);
        }
    }
    if width_list == 0 as u_int {
        screen_write_start(&raw mut ctx, centre);
        screen_write_fast_copy(
            &raw mut ctx,
            after,
            0 as u_int,
            0 as u_int,
            width_after,
            1 as u_int,
        );
        screen_write_stop(&raw mut ctx);
        format_draw_none(
            octx, available, ocx, ocy, left, centre, right, abs_centre, frs,
        );
        return;
    }
    format_draw_put(
        octx, ocx, ocy, left, frs, 0 as u_int, 0 as u_int, width_left,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available.wrapping_sub(width_right),
        (*right).cx.wrapping_sub(width_right),
        width_right,
    );
    middle = width_left.wrapping_add(
        available
            .wrapping_sub(width_right)
            .wrapping_sub(width_left)
            .wrapping_div(2 as u_int),
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        middle
            .wrapping_sub(width_list.wrapping_div(2 as u_int))
            .wrapping_sub(width_centre),
        0 as u_int,
        width_centre,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        after,
        frs,
        middle
            .wrapping_sub(width_list.wrapping_div(2 as u_int))
            .wrapping_add(width_list),
        0 as u_int,
        width_after,
    );
    if focus_start == -1 as ::core::ffi::c_int || focus_end == -1 as ::core::ffi::c_int {
        focus_end = (*list).cx.wrapping_div(2 as u_int) as ::core::ffi::c_int;
        focus_start = focus_end;
    }
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        middle.wrapping_sub(width_list.wrapping_div(2 as u_int)),
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(
        octx,
        ocx,
        ocy,
        abs_centre,
        frs,
        available
            .wrapping_sub(width_abs_centre)
            .wrapping_div(2 as u_int),
        0 as u_int,
        width_abs_centre,
    );
}
unsafe extern "C" fn format_draw_right(
    mut octx: *mut screen_write_ctx,
    mut available: u_int,
    mut ocx: u_int,
    mut ocy: u_int,
    mut left: *mut screen,
    mut centre: *mut screen,
    mut right: *mut screen,
    mut abs_centre: *mut screen,
    mut list: *mut screen,
    mut list_left: *mut screen,
    mut list_right: *mut screen,
    mut after: *mut screen,
    mut focus_start: ::core::ffi::c_int,
    mut focus_end: ::core::ffi::c_int,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u_int = 0;
    let mut width_centre: u_int = 0;
    let mut width_right: u_int = 0;
    let mut width_list: u_int = 0;
    let mut width_after: u_int = 0;
    let mut width_abs_centre: u_int = 0;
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
    width_left = (*left).cx;
    width_centre = (*centre).cx;
    width_right = (*right).cx;
    width_abs_centre = (*abs_centre).cx;
    width_list = (*list).cx;
    width_after = (*after).cx;
    while width_left
        .wrapping_add(width_centre)
        .wrapping_add(width_right)
        .wrapping_add(width_list)
        .wrapping_add(width_after)
        > available
    {
        if width_centre > 0 as u_int {
            width_centre = width_centre.wrapping_sub(1);
        } else if width_list > 0 as u_int {
            width_list = width_list.wrapping_sub(1);
        } else if width_right > 0 as u_int {
            width_right = width_right.wrapping_sub(1);
        } else if width_after > 0 as u_int {
            width_after = width_after.wrapping_sub(1);
        } else {
            width_left = width_left.wrapping_sub(1);
        }
    }
    if width_list == 0 as u_int {
        screen_write_start(&raw mut ctx, right);
        screen_write_fast_copy(
            &raw mut ctx,
            after,
            0 as u_int,
            0 as u_int,
            width_after,
            1 as u_int,
        );
        screen_write_stop(&raw mut ctx);
        format_draw_none(
            octx, available, ocx, ocy, left, centre, right, abs_centre, frs,
        );
        return;
    }
    format_draw_put(
        octx, ocx, ocy, left, frs, 0 as u_int, 0 as u_int, width_left,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        after,
        frs,
        available.wrapping_sub(width_after),
        (*after).cx.wrapping_sub(width_after),
        width_after,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available
            .wrapping_sub(width_right)
            .wrapping_sub(width_list)
            .wrapping_sub(width_after),
        0 as u_int,
        width_right,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        width_left
            .wrapping_add(
                available
                    .wrapping_sub(width_right)
                    .wrapping_sub(width_list)
                    .wrapping_sub(width_after)
                    .wrapping_sub(width_left)
                    .wrapping_div(2 as u_int),
            )
            .wrapping_sub(width_centre.wrapping_div(2 as u_int)),
        (*centre)
            .cx
            .wrapping_div(2 as u_int)
            .wrapping_sub(width_centre.wrapping_div(2 as u_int)),
        width_centre,
    );
    if focus_start == -1 as ::core::ffi::c_int || focus_end == -1 as ::core::ffi::c_int {
        focus_end = 0 as ::core::ffi::c_int;
        focus_start = focus_end;
    }
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        available.wrapping_sub(width_list).wrapping_sub(width_after),
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    if width_abs_centre > available {
        width_abs_centre = available;
    }
    format_draw_put(
        octx,
        ocx,
        ocy,
        abs_centre,
        frs,
        available
            .wrapping_sub(width_abs_centre)
            .wrapping_div(2 as u_int),
        0 as u_int,
        width_abs_centre,
    );
}
unsafe extern "C" fn format_draw_absolute_centre(
    mut octx: *mut screen_write_ctx,
    mut available: u_int,
    mut ocx: u_int,
    mut ocy: u_int,
    mut left: *mut screen,
    mut centre: *mut screen,
    mut right: *mut screen,
    mut abs_centre: *mut screen,
    mut list: *mut screen,
    mut list_left: *mut screen,
    mut list_right: *mut screen,
    mut after: *mut screen,
    mut focus_start: ::core::ffi::c_int,
    mut focus_end: ::core::ffi::c_int,
    mut frs: *mut format_ranges,
) {
    let mut width_left: u_int = 0;
    let mut width_centre: u_int = 0;
    let mut width_right: u_int = 0;
    let mut width_abs_centre: u_int = 0;
    let mut width_list: u_int = 0;
    let mut width_after: u_int = 0;
    let mut middle: u_int = 0;
    let mut abs_centre_offset: u_int = 0;
    width_left = (*left).cx;
    width_centre = (*centre).cx;
    width_right = (*right).cx;
    width_abs_centre = (*abs_centre).cx;
    width_list = (*list).cx;
    width_after = (*after).cx;
    while width_left
        .wrapping_add(width_centre)
        .wrapping_add(width_right)
        > available
    {
        if width_centre > 0 as u_int {
            width_centre = width_centre.wrapping_sub(1);
        } else if width_right > 0 as u_int {
            width_right = width_right.wrapping_sub(1);
        } else {
            width_left = width_left.wrapping_sub(1);
        }
    }
    while width_list
        .wrapping_add(width_after)
        .wrapping_add(width_abs_centre)
        > available
    {
        if width_list > 0 as u_int {
            width_list = width_list.wrapping_sub(1);
        } else if width_after > 0 as u_int {
            width_after = width_after.wrapping_sub(1);
        } else {
            width_abs_centre = width_abs_centre.wrapping_sub(1);
        }
    }
    format_draw_put(
        octx, ocx, ocy, left, frs, 0 as u_int, 0 as u_int, width_left,
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        right,
        frs,
        available.wrapping_sub(width_right),
        (*right).cx.wrapping_sub(width_right),
        width_right,
    );
    middle = width_left.wrapping_add(
        available
            .wrapping_sub(width_right)
            .wrapping_sub(width_left)
            .wrapping_div(2 as u_int),
    );
    format_draw_put(
        octx,
        ocx,
        ocy,
        centre,
        frs,
        middle.wrapping_sub(width_centre),
        0 as u_int,
        width_centre,
    );
    if focus_start == -1 as ::core::ffi::c_int || focus_end == -1 as ::core::ffi::c_int {
        focus_end = (*list).cx.wrapping_div(2 as u_int) as ::core::ffi::c_int;
        focus_start = focus_end;
    }
    abs_centre_offset = available
        .wrapping_sub(width_list)
        .wrapping_sub(width_abs_centre)
        .wrapping_div(2 as u_int);
    format_draw_put(
        octx,
        ocx,
        ocy,
        abs_centre,
        frs,
        abs_centre_offset,
        0 as u_int,
        width_abs_centre,
    );
    abs_centre_offset = abs_centre_offset.wrapping_add(width_abs_centre);
    format_draw_put_list(
        octx,
        ocx,
        ocy,
        abs_centre_offset,
        width_list,
        list,
        list_left,
        list_right,
        focus_start,
        focus_end,
        frs,
    );
    abs_centre_offset = abs_centre_offset.wrapping_add(width_list);
    format_draw_put(
        octx,
        ocx,
        ocy,
        after,
        frs,
        abs_centre_offset,
        0 as u_int,
        width_after,
    );
}
unsafe extern "C" fn format_leading_hashes(
    mut cp: *const ::core::ffi::c_char,
    mut n: *mut u_int,
    mut width: *mut u_int,
) -> *const ::core::ffi::c_char {
    *n = 0 as u_int;
    while *cp.offset(*n as isize) as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
        *n = (*n).wrapping_add(1);
    }
    if *n == 0 as u_int {
        *width = 0 as u_int;
        return cp;
    }
    if *cp.offset(*n as isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int {
        if (*n).wrapping_rem(2 as u_int) == 0 as u_int {
            *width = (*n).wrapping_div(2 as u_int);
        } else {
            *width = (*n).wrapping_div(2 as u_int).wrapping_add(1 as u_int);
        }
        return cp.offset(*n as isize);
    }
    *width = (*n).wrapping_div(2 as u_int);
    if (*n).wrapping_rem(2 as u_int) == 0 as u_int {
        return cp.offset(*n as isize);
    }
    return cp
        .offset(*n as isize)
        .offset(-(1 as ::core::ffi::c_int as isize));
}
unsafe extern "C" fn format_draw_many(
    mut ctx: *mut screen_write_ctx,
    mut sy: *mut style,
    mut ch: ::core::ffi::c_char,
    mut n: u_int,
) {
    let mut i: u_int = 0;
    utf8_set(&raw mut (*sy).gc.data, ch as u_char);
    i = 0 as u_int;
    while i < n {
        screen_write_cell(ctx, &raw mut (*sy).gc);
        i = i.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_draw(
    mut octx: *mut screen_write_ctx,
    mut base: *const grid_cell,
    mut available: u_int,
    mut expanded: *const ::core::ffi::c_char,
    mut srs: *mut style_ranges,
    mut default_colours: ::core::ffi::c_int,
) {
    let mut current: C2Rust_Unnamed_39 = C2Rust_Unnamed_39::LEFT;
    let mut last: C2Rust_Unnamed_39 = C2Rust_Unnamed_39::LEFT;
    let mut names: [*const ::core::ffi::c_char; 8] = [
        b"LEFT\0".as_ptr() as *const ::core::ffi::c_char,
        b"CENTRE\0".as_ptr() as *const ::core::ffi::c_char,
        b"RIGHT\0".as_ptr() as *const ::core::ffi::c_char,
        b"ABSOLUTE_CENTRE\0".as_ptr() as *const ::core::ffi::c_char,
        b"LIST\0".as_ptr() as *const ::core::ffi::c_char,
        b"LIST_LEFT\0".as_ptr() as *const ::core::ffi::c_char,
        b"LIST_RIGHT\0".as_ptr() as *const ::core::ffi::c_char,
        b"AFTER\0".as_ptr() as *const ::core::ffi::c_char,
    ];
    let mut size: size_t = strlen(expanded);
    let mut os: *mut screen = (*octx).s;
    let mut s: [screen; 8] = [screen {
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
    }; 8];
    let mut hl: *mut hyperlinks = (*os).hyperlinks;
    let mut ctx: [screen_write_ctx; 8] = [screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    }; 8];
    let mut ocx: u_int = (*os).cx;
    let mut ocy: u_int = (*os).cy;
    let mut n: u_int = 0;
    let mut i: u_int = 0;
    let mut width: [u_int; 8] = [0; 8];
    let mut map: [u_int; 5] = [
        C2Rust_Unnamed_39::LEFT.0 as ::core::ffi::c_int as u_int,
        C2Rust_Unnamed_39::LEFT.0 as ::core::ffi::c_int as u_int,
        C2Rust_Unnamed_39::CENTRE.0 as ::core::ffi::c_int as u_int,
        C2Rust_Unnamed_39::RIGHT.0 as ::core::ffi::c_int as u_int,
        C2Rust_Unnamed_39::ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as u_int,
    ];
    let mut focus_start: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut focus_end: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut list_state: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut fill: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut even: ::core::ffi::c_int = 0;
    let mut list_align: style_align = style_align::STYLE_ALIGN_DEFAULT;
    let mut gc: grid_cell = grid_cell {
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
    let mut current_default: grid_cell = grid_cell {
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
    let mut base_default: grid_cell = grid_cell {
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
    let mut sy: style = style {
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
    let mut saved_sy: style = style {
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
    let mut ud: *mut utf8_data = &raw mut sy.gc.data;
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut link_uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut fr: *mut format_range = ::core::ptr::null_mut::<format_range>();
    let mut fr1: *mut format_range = ::core::ptr::null_mut::<format_range>();
    let mut frs: format_ranges = format_ranges {
        tqh_first: ::core::ptr::null_mut::<format_range>(),
        tqh_last: ::core::ptr::null_mut::<*mut format_range>(),
    };
    let mut sr: *mut style_range = ::core::ptr::null_mut::<style_range>();
    memcpy(
        &raw mut base_default as *mut ::core::ffi::c_void,
        base as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    memcpy(
        &raw mut current_default as *mut ::core::ffi::c_void,
        base as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    base = &raw mut base_default;
    style_set(&raw mut sy, &raw mut current_default);
    frs.tqh_first = ::core::ptr::null_mut::<format_range>();
    frs.tqh_last = &raw mut frs.tqh_first;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
        expanded,
    );
    i = 0 as u_int;
    while i < C2Rust_Unnamed_39::TOTAL.0 as ::core::ffi::c_int as u_int {
        screen_init(
            (&raw mut s as *mut screen).offset(i as isize),
            size as u_int,
            1 as u_int,
            0 as u_int,
        );
        screen_write_start(
            (&raw mut ctx as *mut screen_write_ctx).offset(i as isize),
            (&raw mut s as *mut screen).offset(i as isize),
        );
        screen_write_clearendofline(
            (&raw mut ctx as *mut screen_write_ctx).offset(i as isize),
            current_default.bg as u_int,
        );
        width[i as usize] = 0 as u_int;
        i = i.wrapping_add(1);
    }
    cp = expanded;
    '_out: {
        while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            if *cp.offset(0isize) as ::core::ffi::c_int == '#' as ::core::ffi::c_int
                && *cp.offset(1isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int
                && *cp.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            {
                n = 1 as u_int;
                while *cp.offset(n as isize) as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
                    n = n.wrapping_add(1);
                }
                even = (n.wrapping_rem(2 as u_int) == 0 as u_int) as ::core::ffi::c_int;
                if *cp.offset(n as isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int {
                    cp = cp.offset(n as isize);
                    if even != 0 {
                        n = n.wrapping_div(2 as u_int);
                    } else {
                        n = n.wrapping_div(2 as u_int).wrapping_add(1 as u_int);
                    }
                    width[current.0 as usize] = width[current.0 as usize].wrapping_add(n);
                    format_draw_many(
                        (&raw mut ctx as *mut screen_write_ctx).offset(current.0 as isize),
                        &raw mut sy,
                        '#' as ::core::ffi::c_char,
                        n,
                    );
                } else {
                    if even != 0 {
                        cp = cp.offset(n.wrapping_add(1 as u_int) as isize);
                    } else {
                        cp = cp.offset(n.wrapping_sub(1 as u_int) as isize);
                    }
                    if sy.ignore != 0 {
                        continue;
                    }
                    format_draw_many(
                        (&raw mut ctx as *mut screen_write_ctx).offset(current.0 as isize),
                        &raw mut sy,
                        '#' as ::core::ffi::c_char,
                        n.wrapping_div(2 as u_int),
                    );
                    width[current.0 as usize] =
                        width[current.0 as usize].wrapping_add(n.wrapping_div(2 as u_int));
                    if even != 0 {
                        utf8_set(ud, '[' as u_char);
                        screen_write_cell(
                            (&raw mut ctx as *mut screen_write_ctx).offset(current.0 as isize),
                            &raw mut sy.gc,
                        );
                        width[current.0 as usize] = width[current.0 as usize].wrapping_add(1);
                    }
                }
            } else if *cp.offset(0isize) as ::core::ffi::c_int != '#' as ::core::ffi::c_int
                || *cp.offset(1isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int
                || sy.ignore != 0
            {
                more = utf8_open(ud, *cp as u_char);
                if more.0 == utf8_state::UTF8_MORE.0 {
                    loop {
                        cp = cp.offset(1);
                        if !(*cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                            && more.0 == utf8_state::UTF8_MORE.0)
                        {
                            break;
                        }
                        more = utf8_append(ud, *cp as u_char);
                    }
                    if more.0 != utf8_state::UTF8_DONE.0 {
                        cp = cp.offset(-((*ud).have as ::core::ffi::c_int as isize));
                    }
                }
                if more.0 != utf8_state::UTF8_DONE.0 {
                    if (*cp as ::core::ffi::c_int) < 0x20 as ::core::ffi::c_int
                        || *cp as ::core::ffi::c_int > 0x7e as ::core::ffi::c_int
                    {
                        cp = cp.offset(1);
                        continue;
                    } else {
                        utf8_set(ud, *cp as u_char);
                        cp = cp.offset(1);
                    }
                }
                screen_write_cell(
                    (&raw mut ctx as *mut screen_write_ctx).offset(current.0 as isize),
                    &raw mut sy.gc,
                );
                width[current.0 as usize] =
                    width[current.0 as usize].wrapping_add((*ud).width as u_int);
            } else {
                end = format_skip(
                    cp.offset(2 as ::core::ffi::c_int as isize),
                    b"]\0".as_ptr() as *const ::core::ffi::c_char,
                );
                if end.is_null() {
                    log_debug(
                        b"%s: no terminating ] at '%s'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        cp.offset(2 as ::core::ffi::c_int as isize),
                    );
                    fr = frs.tqh_first;
                    while !fr.is_null() && {
                        fr1 = (*fr).entry.tqe_next;
                        1 as ::core::ffi::c_int != 0
                    } {
                        format_free_range(&raw mut frs, fr);
                        fr = fr1;
                    }
                    break '_out;
                } else {
                    tmp = xstrndup(
                        cp.offset(2 as ::core::ffi::c_int as isize),
                        end.offset_from(cp.offset(2 as ::core::ffi::c_int as isize)) as size_t,
                    );
                    style_copy(&raw mut saved_sy, &raw mut sy);
                    if style_parse(&raw mut sy, &raw mut current_default, tmp)
                        != 0 as ::core::ffi::c_int
                    {
                        log_debug(
                            b"%s: invalid style '%s'\0".as_ptr() as *const ::core::ffi::c_char,
                            b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                            tmp,
                        );
                        free(tmp as *mut ::core::ffi::c_void);
                        cp = end.offset(1 as ::core::ffi::c_int as isize);
                    } else {
                        log_debug(
                            b"%s: style '%s' -> '%s'\0".as_ptr() as *const ::core::ffi::c_char,
                            b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                            tmp,
                            style_tostring(&raw mut sy),
                        );
                        free(tmp as *mut ::core::ffi::c_void);
                        if default_colours != 0 {
                            sy.gc.bg = (*base).bg;
                            sy.gc.fg = (*base).fg;
                        }
                        link_uri = style_link(&raw mut sy);
                        if !link_uri.is_null() && !hl.is_null() {
                            sy.gc.link = hyperlinks_put(hl, link_uri, link_uri);
                        } else {
                            sy.gc.link = 0 as u_int;
                        }
                        if sy.fill != 8 as ::core::ffi::c_int {
                            fill = sy.fill;
                        }
                        if sy.default_type.0 == style_default_type::STYLE_DEFAULT_PUSH.0 {
                            memcpy(
                                &raw mut current_default as *mut ::core::ffi::c_void,
                                &raw mut saved_sy.gc as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<grid_cell>(),
                            );
                            sy.default_type = style_default_type::STYLE_DEFAULT_BASE;
                        } else if sy.default_type.0 == style_default_type::STYLE_DEFAULT_POP.0 {
                            memcpy(
                                &raw mut current_default as *mut ::core::ffi::c_void,
                                base as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<grid_cell>(),
                            );
                            sy.default_type = style_default_type::STYLE_DEFAULT_BASE;
                        } else if sy.default_type.0 == style_default_type::STYLE_DEFAULT_SET.0 {
                            memcpy(
                                &raw mut base_default as *mut ::core::ffi::c_void,
                                &raw mut saved_sy.gc as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<grid_cell>(),
                            );
                            memcpy(
                                &raw mut current_default as *mut ::core::ffi::c_void,
                                &raw mut saved_sy.gc as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<grid_cell>(),
                            );
                            sy.default_type = style_default_type::STYLE_DEFAULT_BASE;
                        }
                        match sy.list {
                            style_list::STYLE_LIST_ON => {
                                if list_state != 0 as ::core::ffi::c_int {
                                    if !fr.is_null() {
                                        free(fr as *mut ::core::ffi::c_void);
                                        fr = ::core::ptr::null_mut::<format_range>();
                                    }
                                    list_state = 0 as ::core::ffi::c_int;
                                    list_align = sy.align;
                                }
                                if focus_start != -1 as ::core::ffi::c_int
                                    && focus_end == -1 as ::core::ffi::c_int
                                {
                                    focus_end = s
                                        [C2Rust_Unnamed_39::LIST.0 as ::core::ffi::c_int as usize]
                                        .cx
                                        as ::core::ffi::c_int;
                                }
                                current = C2Rust_Unnamed_39::LIST;
                            }
                            style_list::STYLE_LIST_FOCUS => {
                                if list_state == 0 as ::core::ffi::c_int {
                                    if focus_start == -1 as ::core::ffi::c_int {
                                        focus_start = s[C2Rust_Unnamed_39::LIST.0
                                            as ::core::ffi::c_int
                                            as usize]
                                            .cx
                                            as ::core::ffi::c_int;
                                    }
                                }
                            }
                            style_list::STYLE_LIST_OFF => {
                                if list_state == 0 as ::core::ffi::c_int {
                                    if !fr.is_null() {
                                        free(fr as *mut ::core::ffi::c_void);
                                        fr = ::core::ptr::null_mut::<format_range>();
                                    }
                                    if focus_start != -1 as ::core::ffi::c_int
                                        && focus_end == -1 as ::core::ffi::c_int
                                    {
                                        focus_end = s[C2Rust_Unnamed_39::LIST.0
                                            as ::core::ffi::c_int
                                            as usize]
                                            .cx
                                            as ::core::ffi::c_int;
                                    }
                                    map[list_align.0 as usize] =
                                        C2Rust_Unnamed_39::AFTER.0 as ::core::ffi::c_int as u_int;
                                    if list_align.0 == style_align::STYLE_ALIGN_LEFT.0 {
                                        map[style_align::STYLE_ALIGN_DEFAULT.0 as ::core::ffi::c_int
                                            as usize] = C2Rust_Unnamed_39::AFTER.0
                                            as ::core::ffi::c_int
                                            as u_int;
                                    }
                                    list_state = 1 as ::core::ffi::c_int;
                                }
                                current = C2Rust_Unnamed_39(map[sy.align.0 as usize]);
                            }
                            style_list::STYLE_LIST_LEFT_MARKER => {
                                if list_state == 0 as ::core::ffi::c_int {
                                    if s[C2Rust_Unnamed_39::LIST_LEFT.0 as ::core::ffi::c_int
                                        as usize]
                                        .cx
                                        == 0 as u_int
                                    {
                                        if !fr.is_null() {
                                            free(fr as *mut ::core::ffi::c_void);
                                            fr = ::core::ptr::null_mut::<format_range>();
                                        }
                                        if focus_start != -1 as ::core::ffi::c_int
                                            && focus_end == -1 as ::core::ffi::c_int
                                        {
                                            focus_end = -1 as ::core::ffi::c_int;
                                            focus_start = focus_end;
                                        }
                                        current = C2Rust_Unnamed_39::LIST_LEFT;
                                    }
                                }
                            }
                            style_list::STYLE_LIST_RIGHT_MARKER => {
                                if list_state == 0 as ::core::ffi::c_int {
                                    if s[C2Rust_Unnamed_39::LIST_RIGHT.0 as ::core::ffi::c_int
                                        as usize]
                                        .cx
                                        == 0 as u_int
                                    {
                                        if !fr.is_null() {
                                            free(fr as *mut ::core::ffi::c_void);
                                            fr = ::core::ptr::null_mut::<format_range>();
                                        }
                                        if focus_start != -1 as ::core::ffi::c_int
                                            && focus_end == -1 as ::core::ffi::c_int
                                        {
                                            focus_end = -1 as ::core::ffi::c_int;
                                            focus_start = focus_end;
                                        }
                                        current = C2Rust_Unnamed_39::LIST_RIGHT;
                                    }
                                }
                            }
                            _ => {}
                        }
                        if current.0 != last.0 {
                            log_debug(
                                b"%s: change %s -> %s\0".as_ptr() as *const ::core::ffi::c_char,
                                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                                names[last.0 as usize],
                                names[current.0 as usize],
                            );
                            last = current;
                        }
                        if !srs.is_null() {
                            if !fr.is_null() && format_is_type(fr, &raw mut sy) == 0 {
                                if s[current.0 as usize].cx != (*fr).start {
                                    (*fr).end = s[current.0 as usize].cx;
                                    (*fr).entry.tqe_next = ::core::ptr::null_mut::<format_range>();
                                    (*fr).entry.tqe_prev = frs.tqh_last;
                                    *frs.tqh_last = fr;
                                    frs.tqh_last = &raw mut (*fr).entry.tqe_next;
                                } else {
                                    free(fr as *mut ::core::ffi::c_void);
                                }
                                fr = ::core::ptr::null_mut::<format_range>();
                            }
                            if fr.is_null()
                                && sy.range_type.0 != style_range_type::STYLE_RANGE_NONE.0
                            {
                                fr = xcalloc(1 as size_t, ::core::mem::size_of::<format_range>())
                                    as *mut format_range;
                                (*fr).index = current.0;
                                (*fr).s = (&raw mut s as *mut screen).offset(current.0 as isize);
                                (*fr).start = s[current.0 as usize].cx;
                                (*fr).r#type = sy.range_type;
                                (*fr).argument = sy.range_argument;
                                strlcpy(
                                    &raw mut (*fr).string as *mut ::core::ffi::c_char,
                                    &raw mut sy.range_string as *mut ::core::ffi::c_char,
                                    ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
                                );
                            }
                        }
                        cp = end.offset(1 as ::core::ffi::c_int as isize);
                    }
                }
            }
        }
        free(fr as *mut ::core::ffi::c_void);
        i = 0 as u_int;
        while i < C2Rust_Unnamed_39::TOTAL.0 as ::core::ffi::c_int as u_int {
            screen_write_stop((&raw mut ctx as *mut screen_write_ctx).offset(i as isize));
            log_debug(
                b"%s: width %s is %u\0".as_ptr() as *const ::core::ffi::c_char,
                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                names[i as usize],
                width[i as usize],
            );
            i = i.wrapping_add(1);
        }
        if focus_start != -1 as ::core::ffi::c_int && focus_end != -1 as ::core::ffi::c_int {
            log_debug(
                b"%s: focus %d-%d\0".as_ptr() as *const ::core::ffi::c_char,
                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                focus_start,
                focus_end,
            );
        }
        fr = frs.tqh_first;
        while !fr.is_null() {
            log_debug(
                b"%s: range %d|%u is %s %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                (*fr).r#type.0,
                (*fr).argument,
                names[(*fr).index as usize],
                (*fr).start,
                (*fr).end,
            );
            fr = (*fr).entry.tqe_next;
        }
        if fill != -1 as ::core::ffi::c_int {
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            gc.bg = fill;
            i = 0 as u_int;
            while i < available {
                screen_write_putc(octx, &raw mut gc, ' ' as u_char);
                i = i.wrapping_add(1);
            }
        }
        match list_align {
            style_align::STYLE_ALIGN_DEFAULT => {
                format_draw_none(
                    octx,
                    available,
                    ocx,
                    ocy,
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::CENTRE.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen).offset(
                        C2Rust_Unnamed_39::ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as isize,
                    ),
                    &raw mut frs,
                );
            }
            style_align::STYLE_ALIGN_LEFT => {
                format_draw_left(
                    octx,
                    available,
                    ocx,
                    ocy,
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::CENTRE.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen).offset(
                        C2Rust_Unnamed_39::ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as isize,
                    ),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::AFTER.0 as ::core::ffi::c_int as isize),
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
            style_align::STYLE_ALIGN_CENTRE => {
                format_draw_centre(
                    octx,
                    available,
                    ocx,
                    ocy,
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::CENTRE.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen).offset(
                        C2Rust_Unnamed_39::ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as isize,
                    ),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::AFTER.0 as ::core::ffi::c_int as isize),
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
            style_align::STYLE_ALIGN_RIGHT => {
                format_draw_right(
                    octx,
                    available,
                    ocx,
                    ocy,
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::CENTRE.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen).offset(
                        C2Rust_Unnamed_39::ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as isize,
                    ),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::AFTER.0 as ::core::ffi::c_int as isize),
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
            style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => {
                format_draw_absolute_centre(
                    octx,
                    available,
                    ocx,
                    ocy,
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::CENTRE.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen).offset(
                        C2Rust_Unnamed_39::ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as isize,
                    ),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_LEFT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::LIST_RIGHT.0 as ::core::ffi::c_int as isize),
                    (&raw mut s as *mut screen)
                        .offset(C2Rust_Unnamed_39::AFTER.0 as ::core::ffi::c_int as isize),
                    focus_start,
                    focus_end,
                    &raw mut frs,
                );
            }
            _ => {}
        }
        fr = frs.tqh_first;
        while !fr.is_null() && {
            fr1 = (*fr).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            sr = xcalloc(1 as size_t, ::core::mem::size_of::<style_range>()) as *mut style_range;
            (*sr).r#type = (*fr).r#type;
            (*sr).argument = (*fr).argument;
            strlcpy(
                &raw mut (*sr).string as *mut ::core::ffi::c_char,
                &raw mut (*fr).string as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
            );
            (*sr).start = (*fr).start;
            (*sr).end = (*fr).end;
            (*sr).entry.tqe_next = ::core::ptr::null_mut::<style_range>();
            (*sr).entry.tqe_prev = (*srs).tqh_last;
            *(*srs).tqh_last = sr;
            (*srs).tqh_last = &raw mut (*sr).entry.tqe_next;
            match (*sr).r#type {
                style_range_type::STYLE_RANGE_LEFT => {
                    log_debug(
                        b"%s: range left at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                style_range_type::STYLE_RANGE_RIGHT => {
                    log_debug(
                        b"%s: range right at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                style_range_type::STYLE_RANGE_PANE => {
                    log_debug(
                        b"%s: range pane|%%%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                style_range_type::STYLE_RANGE_WINDOW => {
                    log_debug(
                        b"%s: range window|%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                style_range_type::STYLE_RANGE_SESSION => {
                    log_debug(
                        b"%s: range session|$%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                style_range_type::STYLE_RANGE_USER => {
                    log_debug(
                        b"%s: range user|%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                style_range_type::STYLE_RANGE_CONTROL => {
                    log_debug(
                        b"%s: range control|%u at %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                        b"format_draw\0".as_ptr() as *const ::core::ffi::c_char,
                        (*sr).argument,
                        (*sr).start,
                        (*sr).end,
                    );
                }
                style_range_type::STYLE_RANGE_NONE | _ => {}
            }
            format_free_range(&raw mut frs, fr);
            fr = fr1;
        }
    }
    i = 0 as u_int;
    while i < C2Rust_Unnamed_39::TOTAL.0 as ::core::ffi::c_int as u_int {
        screen_free((&raw mut s as *mut screen).offset(i as isize));
        i = i.wrapping_add(1);
    }
    screen_write_cursormove(
        octx,
        ocx as ::core::ffi::c_int,
        ocy as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_width(mut expanded: *const ::core::ffi::c_char) -> u_int {
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut n: u_int = 0;
    let mut leading_width: u_int = 0;
    let mut width: u_int = 0 as u_int;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    cp = expanded;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            end = format_leading_hashes(cp, &raw mut n, &raw mut leading_width);
            width = width.wrapping_add(leading_width);
            cp = end;
            if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
                end = format_skip(
                    cp.offset(2 as ::core::ffi::c_int as isize),
                    b"]\0".as_ptr() as *const ::core::ffi::c_char,
                );
                if end.is_null() {
                    return 0 as u_int;
                }
                cp = end.offset(1 as ::core::ffi::c_int as isize);
            }
        } else {
            more = utf8_open(&raw mut ud, *cp as u_char);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    cp = cp.offset(1);
                    if !(*cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                        && more.0 == utf8_state::UTF8_MORE.0)
                    {
                        break;
                    }
                    more = utf8_append(&raw mut ud, *cp as u_char);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    width = width.wrapping_add(ud.width as u_int);
                }
            } else if *cp as ::core::ffi::c_int > 0x1f as ::core::ffi::c_int
                && (*cp as ::core::ffi::c_int) < 0x7f as ::core::ffi::c_int
            {
                width = width.wrapping_add(1);
                cp = cp.offset(1);
            } else {
                cp = cp.offset(1);
            }
        }
    }
    return width;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_trim_left(
    mut expanded: *const ::core::ffi::c_char,
    mut limit: u_int,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *const ::core::ffi::c_char = expanded;
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut n: u_int = 0;
    let mut width: u_int = 0 as u_int;
    let mut leading_width: u_int = 0;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    copy = xcalloc(2 as size_t, strlen(expanded).wrapping_add(1 as size_t))
        as *mut ::core::ffi::c_char;
    out = copy;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if width >= limit {
            break;
        }
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            end = format_leading_hashes(cp, &raw mut n, &raw mut leading_width);
            if leading_width > limit.wrapping_sub(width) {
                leading_width = limit.wrapping_sub(width);
            }
            if leading_width != 0 as u_int {
                if n == 1 as u_int {
                    let c2rust_fresh0 = out;
                    out = out.offset(1);
                    *c2rust_fresh0 = '#' as ::core::ffi::c_char;
                } else {
                    memset(
                        out as *mut ::core::ffi::c_void,
                        '#' as ::core::ffi::c_int,
                        (2 as u_int).wrapping_mul(leading_width) as size_t,
                    );
                    out = out.offset((2 as u_int).wrapping_mul(leading_width) as isize);
                }
                width = width.wrapping_add(leading_width);
            }
            cp = end;
            if *cp as ::core::ffi::c_int != '#' as ::core::ffi::c_int {
                continue;
            }
            end = format_skip(
                cp.offset(2 as ::core::ffi::c_int as isize),
                b"]\0".as_ptr() as *const ::core::ffi::c_char,
            );
            if end.is_null() {
                break;
            }
            memcpy(
                out as *mut ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                end.offset(1 as ::core::ffi::c_int as isize).offset_from(cp) as size_t,
            );
            out = out.offset(end.offset(1 as ::core::ffi::c_int as isize).offset_from(cp) as isize);
            cp = end.offset(1 as ::core::ffi::c_int as isize);
        } else {
            more = utf8_open(&raw mut ud, *cp as u_char);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    cp = cp.offset(1);
                    if !(*cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                        && more.0 == utf8_state::UTF8_MORE.0)
                    {
                        break;
                    }
                    more = utf8_append(&raw mut ud, *cp as u_char);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    if width.wrapping_add(ud.width as u_int) <= limit {
                        memcpy(
                            out as *mut ::core::ffi::c_void,
                            &raw mut ud.data as *mut u_char as *const ::core::ffi::c_void,
                            ud.size as size_t,
                        );
                        out = out.offset(ud.size as ::core::ffi::c_int as isize);
                    }
                    width = width.wrapping_add(ud.width as u_int);
                } else {
                    cp = cp.offset(-(ud.have as ::core::ffi::c_int as isize));
                    cp = cp.offset(1);
                }
            } else if *cp as ::core::ffi::c_int > 0x1f as ::core::ffi::c_int
                && (*cp as ::core::ffi::c_int) < 0x7f as ::core::ffi::c_int
            {
                if width.wrapping_add(1 as u_int) <= limit {
                    let c2rust_fresh1 = out;
                    out = out.offset(1);
                    *c2rust_fresh1 = *cp;
                }
                width = width.wrapping_add(1);
                cp = cp.offset(1);
            } else {
                cp = cp.offset(1);
            }
        }
    }
    *out = '\0' as ::core::ffi::c_char;
    return copy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_trim_right(
    mut expanded: *const ::core::ffi::c_char,
    mut limit: u_int,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *const ::core::ffi::c_char = expanded;
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut width: u_int = 0 as u_int;
    let mut total_width: u_int = 0;
    let mut skip: u_int = 0;
    let mut n: u_int = 0;
    let mut leading_width: u_int = 0;
    let mut copy_width: u_int = 0;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    total_width = format_width(expanded);
    if total_width <= limit {
        return xstrdup(expanded);
    }
    skip = total_width.wrapping_sub(limit);
    copy = xcalloc(2 as size_t, strlen(expanded).wrapping_add(1 as size_t))
        as *mut ::core::ffi::c_char;
    out = copy;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            end = format_leading_hashes(cp, &raw mut n, &raw mut leading_width);
            copy_width = leading_width;
            if width <= skip {
                if skip.wrapping_sub(width) >= copy_width {
                    copy_width = 0 as u_int;
                } else {
                    copy_width = copy_width.wrapping_sub(skip.wrapping_sub(width));
                }
            }
            if copy_width != 0 as u_int {
                if n == 1 as u_int {
                    let c2rust_fresh2 = out;
                    out = out.offset(1);
                    *c2rust_fresh2 = '#' as ::core::ffi::c_char;
                } else {
                    memset(
                        out as *mut ::core::ffi::c_void,
                        '#' as ::core::ffi::c_int,
                        (2 as u_int).wrapping_mul(copy_width) as size_t,
                    );
                    out = out.offset((2 as u_int).wrapping_mul(copy_width) as isize);
                }
            }
            width = width.wrapping_add(leading_width);
            cp = end;
            if *cp as ::core::ffi::c_int != '#' as ::core::ffi::c_int {
                continue;
            }
            end = format_skip(
                cp.offset(2 as ::core::ffi::c_int as isize),
                b"]\0".as_ptr() as *const ::core::ffi::c_char,
            );
            if end.is_null() {
                break;
            }
            memcpy(
                out as *mut ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                end.offset(1 as ::core::ffi::c_int as isize).offset_from(cp) as size_t,
            );
            out = out.offset(end.offset(1 as ::core::ffi::c_int as isize).offset_from(cp) as isize);
            cp = end.offset(1 as ::core::ffi::c_int as isize);
        } else {
            more = utf8_open(&raw mut ud, *cp as u_char);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    cp = cp.offset(1);
                    if !(*cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                        && more.0 == utf8_state::UTF8_MORE.0)
                    {
                        break;
                    }
                    more = utf8_append(&raw mut ud, *cp as u_char);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    if width >= skip {
                        memcpy(
                            out as *mut ::core::ffi::c_void,
                            &raw mut ud.data as *mut u_char as *const ::core::ffi::c_void,
                            ud.size as size_t,
                        );
                        out = out.offset(ud.size as ::core::ffi::c_int as isize);
                    }
                    width = width.wrapping_add(ud.width as u_int);
                } else {
                    cp = cp.offset(-(ud.have as ::core::ffi::c_int as isize));
                    cp = cp.offset(1);
                }
            } else if *cp as ::core::ffi::c_int > 0x1f as ::core::ffi::c_int
                && (*cp as ::core::ffi::c_int) < 0x7f as ::core::ffi::c_int
            {
                if width >= skip {
                    let c2rust_fresh3 = out;
                    out = out.offset(1);
                    *c2rust_fresh3 = *cp;
                }
                width = width.wrapping_add(1);
                cp = cp.offset(1);
            } else {
                cp = cp.offset(1);
            }
        }
    }
    *out = '\0' as ::core::ffi::c_char;
    return copy;
}

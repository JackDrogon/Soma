use crate::app::server_client::server_client_ensure_ranges;
pub use crate::mux::window::visible_range;
pub use crate::mux::window::visible_ranges;
pub use crate::mux::window::window_pane_get_pane_lines;
pub use crate::mux::window::window_panes_zindex;
pub use crate::mux::window::{pane_lines, window, window_pane};
use crate::mux::window::{window_pane_is_floating, window_pane_is_visible, window_pane_scrollbar_reserve};

use crate::platform::libc_bindings::memcpy;
pub use crate::platform::libc_bindings::{size_t, u_int};
use crate::platform::xmalloc::xcalloc;
pub const PANE_SCROLLBARS_LEFT: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_position_is_visible(
    mut r: *mut visible_ranges,
    mut px: u_int,
) -> ::core::ffi::c_int {
    let mut i: u_int = 0;
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    if r.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while i < (*r).used {
        ri = (*r)
            .ranges
            .offset(i as isize);
        if (*ri).nx != 0 as u_int
            && px >= (*ri).px
            && px
                < (*ri)
                    .px
                    .wrapping_add((*ri).nx)
        {
            return 1 as ::core::ffi::c_int;
        }
        i = i.wrapping_add(1);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_visible_ranges(
    mut base_wp: *mut window_pane,
    mut px: ::core::ffi::c_int,
    mut py: ::core::ffi::c_int,
    mut width: u_int,
    mut r: *mut visible_ranges,
) -> *mut visible_ranges {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    static mut sr: visible_ranges = visible_ranges {
        ranges: ::core::ptr::null_mut::<visible_range>(),
        used: 0 as u_int,
        size: 0 as u_int,
    };
    let mut found_self: ::core::ffi::c_int = 0;
    let mut sb_w: ::core::ffi::c_int = 0;
    let mut sb_pos: ::core::ffi::c_int = 0;
    let mut lb: ::core::ffi::c_int = 0;
    let mut rb: ::core::ffi::c_int = 0;
    let mut tb: ::core::ffi::c_int = 0;
    let mut bb: ::core::ffi::c_int = 0;
    let mut sx: ::core::ffi::c_int = 0;
    let mut ex: ::core::ffi::c_int = 0;
    let mut no_border: ::core::ffi::c_int = 0;
    let mut i: u_int = 0;
    let mut s: u_int = 0;
    '_empty: {
        if !(py < 0 as ::core::ffi::c_int || width == 0 as u_int) {
            if px < 0 as ::core::ffi::c_int {
                if -px as u_int >= width {
                    break '_empty;
                } else {
                    width = width.wrapping_sub(-px as u_int);
                    px = 0 as ::core::ffi::c_int;
                }
            }
            if base_wp.is_null() {
                if !r.is_null() {
                    return r;
                }
                if sr
                    .ranges
                    .is_null()
                {
                    sr.ranges =
                        xcalloc(1 as size_t, ::core::mem::size_of::<visible_range>()) as *mut visible_range;
                }
                (*sr.ranges
                    .offset(0isize))
                .px = px as u_int;
                (*sr.ranges
                    .offset(0isize))
                .nx = width;
                sr.size = 1 as u_int;
                sr.used = 1 as u_int;
                return &raw mut sr;
            }
            w = (*base_wp).window as *mut window;
            if !(py as u_int >= (*w).sy || px as u_int >= (*w).sx) {
                if (px as u_int).wrapping_add(width) > (*w).sx {
                    width = (*w)
                        .sx
                        .wrapping_sub(px as u_int);
                }
                if r.is_null() {
                    server_client_ensure_ranges(&raw mut (*base_wp).r, 1 as u_int);
                    r = &raw mut (*base_wp).r;
                    (*(*r)
                        .ranges
                        .offset(0isize))
                    .px = px as u_int;
                    (*(*r)
                        .ranges
                        .offset(0isize))
                    .nx = width;
                    (*r).used = 1 as u_int;
                }
                found_self = 0 as ::core::ffi::c_int;
                wp = *(*((*w)
                    .z_index
                    .tqh_last as *mut window_panes_zindex))
                    .tqh_last;
                while !wp.is_null() {
                    if wp == base_wp {
                        found_self = 1 as ::core::ffi::c_int;
                    } else {
                        if window_pane_is_floating(wp) != 0
                            && window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0
                        {
                            no_border = 1 as ::core::ffi::c_int;
                        } else {
                            no_border = 0 as ::core::ffi::c_int;
                        }
                        if no_border != 0 {
                            tb = (*wp).yoff;
                            bb = (*wp).yoff + (*wp).sy as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
                        } else {
                            tb = if (*wp).yoff > 0 as ::core::ffi::c_int {
                                (*wp).yoff - 1 as ::core::ffi::c_int
                            } else {
                                0 as ::core::ffi::c_int
                            };
                            bb = (*wp).yoff + (*wp).sy as ::core::ffi::c_int;
                        }
                        if !(found_self == 0 || window_pane_is_visible(wp) == 0 || py < tb || py > bb) {
                            if !(window_pane_is_floating(wp) == 0 && (py == tb || py == bb)) {
                                sb_w = (*wp)
                                    .scrollbar_style
                                    .scrollbar_width()
                                    + (*wp)
                                        .scrollbar_style
                                        .scrollbar_pad();
                                if window_pane_scrollbar_reserve(wp) != 0 {
                                    sb_pos = (*w).sb_pos;
                                } else {
                                    sb_pos = 0 as ::core::ffi::c_int;
                                    sb_w = sb_pos;
                                }
                                i = 0 as u_int;
                                while i < (*r).used {
                                    ri = (*r)
                                        .ranges
                                        .offset(i as isize);
                                    if (*ri).nx != 0 as u_int {
                                        if no_border != 0 {
                                            lb = (*wp).xoff;
                                            rb = (*wp).xoff + (*wp).sx as ::core::ffi::c_int
                                                - 1 as ::core::ffi::c_int;
                                        } else if sb_pos == PANE_SCROLLBARS_LEFT {
                                            if (*wp).xoff > sb_w {
                                                lb = (*wp).xoff - 1 as ::core::ffi::c_int - sb_w;
                                            } else {
                                                lb = 0 as ::core::ffi::c_int;
                                            }
                                        } else if (*wp).xoff > 0 as ::core::ffi::c_int {
                                            lb = (*wp).xoff - 1 as ::core::ffi::c_int;
                                        } else {
                                            lb = 0 as ::core::ffi::c_int;
                                        }
                                        if no_border == 0 {
                                            if sb_pos == PANE_SCROLLBARS_LEFT {
                                                rb = (*wp).xoff + (*wp).sx as ::core::ffi::c_int;
                                            } else {
                                                rb = (*wp).xoff + (*wp).sx as ::core::ffi::c_int + sb_w;
                                            }
                                        }
                                        if lb < 0 as ::core::ffi::c_int {
                                            lb = 0 as ::core::ffi::c_int;
                                        }
                                        if rb >= 0 as ::core::ffi::c_int {
                                            if no_border != 0 && rb >= (*w).sx as ::core::ffi::c_int {
                                                rb = (*w)
                                                    .sx
                                                    .wrapping_sub(1 as u_int)
                                                    as ::core::ffi::c_int;
                                            } else if no_border == 0 && rb > (*w).sx as ::core::ffi::c_int {
                                                rb = (*w)
                                                    .sx
                                                    .wrapping_sub(1 as u_int)
                                                    as ::core::ffi::c_int;
                                            }
                                            if lb <= rb {
                                                sx = (*ri).px as ::core::ffi::c_int;
                                                ex = (sx as u_int)
                                                    .wrapping_add((*ri).nx)
                                                    .wrapping_sub(1 as u_int)
                                                    as ::core::ffi::c_int;
                                                if lb > sx && lb <= ex && rb > ex {
                                                    (*ri).nx = (lb - sx) as u_int;
                                                } else if rb >= sx && rb <= ex && lb <= sx {
                                                    (*ri).nx = (ex - rb) as u_int;
                                                    (*ri).px = (rb + 1 as ::core::ffi::c_int) as u_int;
                                                } else if lb > sx && rb <= ex {
                                                    server_client_ensure_ranges(
                                                        r,
                                                        (*r).used
                                                            .wrapping_add(1 as u_int),
                                                    );
                                                    s = (*r).used;
                                                    while s > i {
                                                        memcpy(
                                                            (*r).ranges
                                                                .offset(s as isize)
                                                                as *mut ::core::ffi::c_void,
                                                            (*r).ranges
                                                                .offset(s.wrapping_sub(1 as u_int) as isize)
                                                                as *const ::core::ffi::c_void,
                                                            ::core::mem::size_of::<visible_range>(),
                                                        );
                                                        s = s.wrapping_sub(1);
                                                    }
                                                    ri = (*r)
                                                        .ranges
                                                        .offset(i as isize);
                                                    (*(*r)
                                                        .ranges
                                                        .offset(i.wrapping_add(1 as u_int) as isize))
                                                    .px = (rb + 1 as ::core::ffi::c_int) as u_int;
                                                    (*(*r)
                                                        .ranges
                                                        .offset(i.wrapping_add(1 as u_int) as isize))
                                                    .nx = (ex - rb) as u_int;
                                                    (*ri).nx = (lb - sx) as u_int;
                                                    (*r).used = (*r)
                                                        .used
                                                        .wrapping_add(1);
                                                } else if lb <= sx && rb > ex {
                                                    (*ri).nx = 0 as u_int;
                                                }
                                            }
                                        }
                                    }
                                    i = i.wrapping_add(1);
                                }
                            }
                        }
                    }
                    wp = *(*((*wp)
                        .zentry
                        .tqe_prev as *mut window_panes_zindex))
                        .tqh_last;
                }
                return r;
            }
        }
    }
    if r.is_null() {
        if sr
            .ranges
            .is_null()
        {
            sr.ranges = xcalloc(1 as size_t, ::core::mem::size_of::<visible_range>()) as *mut visible_range;
        }
        sr.size = 1 as u_int;
        sr.used = 0 as u_int;
        return &raw mut sr;
    }
    (*r).used = 0 as u_int;
    return r;
}

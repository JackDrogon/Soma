use crate::app::server_client::server_client_ensure_ranges;

pub use crate::mux::window::visible_range;
pub use crate::mux::window::visible_ranges;
pub use crate::mux::window::window_pane_get_pane_lines;
pub use crate::mux::window::{pane_lines, window, window_pane};
use crate::mux::window::{window_pane_is_floating, window_pane_is_visible, window_pane_scrollbar_reserve};
use std::ptr;

use crate::platform::libc_bindings::memcpy;
use crate::platform::xmalloc::xcalloc;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;
pub unsafe fn window_position_is_visible(mut r: *mut visible_ranges, mut px: u32) -> i32 {
    let mut i: u32 = 0;
    let mut ri: *mut visible_range = ptr::null_mut();
    if r.is_null() {
        return 1 as i32;
    }
    i = 0 as u32;
    while i < (*r).used {
        ri = (*r)
            .ranges
            .offset(i as isize);
        if (*ri).nx != 0 as u32 && px >= (*ri).px && px < (*ri).px + (*ri).nx {
            return 1 as i32;
        }
        i += 1;
    }
    return 0 as i32;
}
pub unsafe fn window_visible_ranges(
    mut base_wp: *mut window_pane,
    mut px: i32,
    mut py: i32,
    mut width: u32,
    mut r: *mut visible_ranges,
) -> *mut visible_ranges {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut ri: *mut visible_range = ptr::null_mut();
    static mut sr: visible_ranges = visible_ranges {
        ranges: ptr::null_mut(),
        used: 0 as u32,
        size: 0 as u32,
    };
    let mut found_self: i32 = 0;
    let mut sb_w: i32 = 0;
    let mut sb_pos: i32 = 0;
    let mut lb: i32 = 0;
    let mut rb: i32 = 0;
    let mut tb: i32 = 0;
    let mut bb: i32 = 0;
    let mut sx: i32 = 0;
    let mut ex: i32 = 0;
    let mut no_border: i32 = 0;
    let mut i: u32 = 0;
    let mut s: u32 = 0;
    '_empty: {
        if !(py < 0 as i32 || width == 0 as u32) {
            if px < 0 as i32 {
                // A negative pane offset clips the visible range from the left.
                let Some(shift) = px.checked_neg() else {
                    break '_empty;
                };
                if shift as u32 >= width {
                    break '_empty;
                } else {
                    width -= shift as u32;
                    px = 0 as i32;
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
                    sr.ranges = xcalloc(1 as usize, size_of::<visible_range>()) as *mut visible_range;
                }
                (*sr.ranges
                    .offset(0isize))
                .px = px as u32;
                (*sr.ranges
                    .offset(0isize))
                .nx = width;
                sr.size = 1 as u32;
                sr.used = 1 as u32;
                return &raw mut sr;
            }
            let base_pane = &*base_wp;
            w = base_pane.window();
            let window = &*w;
            if !(py as u32 >= window.sy || px as u32 >= window.sx) {
                // `px` was clamped to `[0, sx)`.
                if px as u32 + width > window.sx {
                    width = window.sx - px as u32;
                }
                if r.is_null() {
                    server_client_ensure_ranges(&raw mut (*base_wp).r, 1 as u32);
                    r = &raw mut (*base_wp).r;
                    let range = &mut *(*r)
                        .ranges
                        .offset(0isize);
                    range.px = px as u32;
                    range.nx = width;
                    (*r).used = 1 as u32;
                }
                found_self = 0 as i32;
                wp = crate::mux::window::window_pane_zlast(w);
                while !wp.is_null() {
                    if wp == base_wp {
                        found_self = 1 as i32;
                    } else {
                        let pane = &*wp;
                        if window_pane_is_floating(wp) != 0
                            && window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0
                        {
                            no_border = 1 as i32;
                        } else {
                            no_border = 0 as i32;
                        }
                        if no_border != 0 {
                            tb = pane.yoff;
                            bb = pane.yoff + pane.sy as i32 - 1 as i32;
                        } else {
                            tb = if pane.yoff > 0 as i32 {
                                pane.yoff - 1 as i32
                            } else {
                                0 as i32
                            };
                            bb = pane.yoff + pane.sy as i32;
                        }
                        if !(found_self == 0 || window_pane_is_visible(wp) == 0 || py < tb || py > bb) {
                            if !(window_pane_is_floating(wp) == 0 && (py == tb || py == bb)) {
                                sb_w = pane
                                    .scrollbar_style
                                    .scrollbar_width()
                                    + pane
                                        .scrollbar_style
                                        .scrollbar_pad();
                                if window_pane_scrollbar_reserve(wp) != 0 {
                                    sb_pos = window.sb_pos;
                                } else {
                                    sb_pos = 0 as i32;
                                    sb_w = sb_pos;
                                }
                                i = 0 as u32;
                                while i < (*r).used {
                                    ri = (*r)
                                        .ranges
                                        .offset(i as isize);
                                    if (*ri).nx != 0 as u32 {
                                        if no_border != 0 {
                                            lb = pane.xoff;
                                            rb = pane.xoff + pane.sx as i32 - 1 as i32;
                                        } else if sb_pos == PANE_SCROLLBARS_LEFT {
                                            if pane.xoff > sb_w {
                                                lb = pane.xoff - 1 as i32 - sb_w;
                                            } else {
                                                lb = 0 as i32;
                                            }
                                        } else if pane.xoff > 0 as i32 {
                                            lb = pane.xoff - 1 as i32;
                                        } else {
                                            lb = 0 as i32;
                                        }
                                        if no_border == 0 {
                                            if sb_pos == PANE_SCROLLBARS_LEFT {
                                                rb = pane.xoff + pane.sx as i32;
                                            } else {
                                                rb = pane.xoff + pane.sx as i32 + sb_w;
                                            }
                                        }
                                        if lb < 0 as i32 {
                                            lb = 0 as i32;
                                        }
                                        if rb >= 0 as i32 {
                                            if no_border != 0 && rb >= window.sx as i32 {
                                                // Entering this block requires `px < sx`, so `sx >= 1`.
                                                rb = (window.sx - 1) as i32;
                                            } else if no_border == 0 && rb > window.sx as i32 {
                                                rb = (window.sx - 1) as i32;
                                            }
                                            if lb <= rb {
                                                sx = (*ri).px as i32;
                                                // `nx != 0` is checked above, so `nx - 1` does not underflow.
                                                ex = (sx as u32 + (*ri).nx - 1) as i32;
                                                if lb > sx && lb <= ex && rb > ex {
                                                    (*ri).nx = (lb - sx) as u32;
                                                } else if rb >= sx && rb <= ex && lb <= sx {
                                                    (*ri).nx = (ex - rb) as u32;
                                                    (*ri).px = (rb + 1 as i32) as u32;
                                                } else if lb > sx && rb <= ex {
                                                    server_client_ensure_ranges(r, (*r).used + 1);
                                                    s = (*r).used;
                                                    while s > i {
                                                        memcpy(
                                                            (*r).ranges
                                                                .offset(s as isize)
                                                                as *mut ::core::ffi::c_void,
                                                            (*r).ranges
                                                                .offset((s - 1) as isize)
                                                                as *const ::core::ffi::c_void,
                                                            size_of::<visible_range>(),
                                                        );
                                                        s -= 1;
                                                    }
                                                    ri = (*r)
                                                        .ranges
                                                        .offset(i as isize);
                                                    let next_range = &mut *(*r)
                                                        .ranges
                                                        .offset((i + 1) as isize);
                                                    next_range.px = (rb + 1 as i32) as u32;
                                                    next_range.nx = (ex - rb) as u32;
                                                    (*ri).nx = (lb - sx) as u32;
                                                    (*r).used += 1;
                                                } else if lb <= sx && rb > ex {
                                                    (*ri).nx = 0 as u32;
                                                }
                                            }
                                        }
                                    }
                                    i += 1;
                                }
                            }
                        }
                    }
                    wp = crate::mux::window::window_pane_zprevious(w, wp);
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
            sr.ranges = xcalloc(1 as usize, size_of::<visible_range>()) as *mut visible_range;
        }
        sr.size = 1 as u32;
        sr.used = 0 as u32;
        return &raw mut sr;
    }
    (*r).used = 0 as u32;
    return r;
}

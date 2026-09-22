pub use crate::app::server_client::{client, key_event, mouse_event};
pub use crate::command::arguments::args;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::cmd_parse_and_append;
pub use crate::command::cmd_parse::{cmd_parse_input, cmd_parse_status};
use crate::command::cmd_queue::{cmdq_free_state, cmdq_new_state};
pub use crate::command::cmd_queue::{cmdq_item, cmdq_state};
pub use crate::config::options::options;
use crate::format::draw::format_draw;
use crate::format::draw::style_ranges;
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_expand, format_free};
use crate::mux::SessionId;
pub use crate::mux::session::session;
use crate::mux::session::session_find_by_id;
pub use crate::mux::window::{
    window, window_mode, window_mode_entry, window_pane, winlink, winlinks,
};
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::screen::{screen, screen_cursor_style};
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::style::style_apply;
pub use crate::ui::prompt::prompt;
use crate::ui::prompt::{
    prompt_create, prompt_draw, prompt_free, prompt_incremental_start, prompt_key, prompt_mouse,
    prompt_set_options, prompt_update,
};
pub use crate::ui::prompt::{
    prompt_create_data, prompt_draw_data, prompt_input_cb, prompt_key_result, prompt_result,
    prompt_type,
};
pub use crate::ui::sort::{sort_criteria, sort_order};
use crate::ui::sort::{sort_get_sessions, sort_get_winlinks};
use crate::ui::status::status_message_set;

pub use crate::terminal::screen_write::screen_write_citem;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_session(_: *mut cmd_find_state, _: *mut session, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_winlink(_: *mut cmd_find_state, _: *mut winlink, _: ::core::ffi::c_int);
    unsafe fn cmd_mouse_at(
        _: *mut window_pane,
        _: *mut mouse_event,
        _: *mut u_int,
        _: *mut u_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_template_replace(
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn server_unzoom_window(_: *mut window);
    unsafe fn fuzzy_match(
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: u_int,
        _: *mut u_int,
    ) -> *mut bitstr_t;
    static grid_default_cell: grid_cell;
    unsafe fn grid_get_cell(
        _: *mut crate::terminal::grid::grid,
        _: u_int,
        _: u_int,
        _: *mut grid_cell,
    );
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_clearendofline(_: *mut screen_write_ctx, _: u_int);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_clearscreen(_: *mut screen_write_ctx, _: u_int);
    unsafe fn screen_write_cell(_: *mut screen_write_ctx, _: *const grid_cell);
    unsafe fn screen_init(_: *mut screen, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_free(_: *mut screen);
    unsafe fn screen_resize(_: *mut screen, _: u_int, _: u_int, _: ::core::ffi::c_int);
    unsafe fn winlink_find_by_index(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn window_zoom(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_pane_reset_mode(_: *mut window_pane);
}
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::{key_code, key_code_type};
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{free, memset, qsort, toupper};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_switch_modedata {
    pub wp: *mut window_pane,
    pub screen: screen,
    pub zoomed: ::core::ffi::c_int,
    pub format: *mut ::core::ffi::c_char,
    pub command: *mut ::core::ffi::c_char,
    pub r#type: window_switch_type,
    pub filter: *mut ::core::ffi::c_char,
    pub prompt: *mut prompt,
    pub prompt_cx: u_int,
    pub item_list: *mut *mut window_switch_itemdata,
    pub item_size: u_int,
    pub matches: *mut *mut window_switch_itemdata,
    pub matches_size: u_int,
    pub current: u_int,
    pub offset: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_switch_itemdata {
    pub r#type: window_switch_type,
    pub session: ::core::ffi::c_int,
    pub winlink: ::core::ffi::c_int,
    pub tag: uint64_t,
    pub text: *mut ::core::ffi::c_char,
    pub r#match: *mut bitstr_t,
    pub score: u_int,
    pub order: u_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_switch_type(pub ::core::ffi::c_uint);
impl window_switch_type {
    pub const WINDOW_SWITCH_TYPE_SESSION: Self = Self(0);
    pub const WINDOW_SWITCH_TYPE_WINDOW: Self = Self(1);
}
pub const KEYC_CTRL: ::core::ffi::c_ulonglong = 0x200000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_MASK_DRAG: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_1: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PROMPT_INCREMENTAL: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_NOFORMAT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PROMPT_ISMODE: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const PROMPT_EDITARROWS: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const WINDOW_SWITCH_DEFAULT_COMMAND: [::core::ffi::c_char; 23] = unsafe {
    ::core::mem::transmute::<[u8; 23], [::core::ffi::c_char; 23]>(*b"switch-client -Zt '%%'\0")
};
pub const WINDOW_SWITCH_DEFAULT_FORMAT: [::core::ffi::c_char; 350] = unsafe {
    ::core::mem::transmute::<
        [u8; 350],
        [::core::ffi::c_char; 350],
    >(
        *b"#{?window_format,#{window_name} #[dim]#{session_name}:#{window_index}#{window_flags}#[default] #[dim]#{pane_current_command}#[default] #[dim]#{?#{!=:#{pane_title},#{host_short}},#{pane_title},}#[default],#{session_name} #[dim]#{session_windows} windows#[default] #{?session_attached,attached,#[dim]detached#[default]} #[dim]#{window_name}#[default]}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut window_switch_mode: window_mode = window_mode {
    name: b"switch-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: WINDOW_SWITCH_DEFAULT_FORMAT.as_ptr(),
    flags: 0,
    init: Some(
        window_switch_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_switch_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_switch_resize as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: None,
    style_changed: None,
    key: Some(
        window_switch_key
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut client,
                *mut session,
                *mut winlink,
                key_code,
                *mut mouse_event,
            ) -> (),
    ),
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};
unsafe extern "C" fn window_switch_free_item(mut item: *mut window_switch_itemdata) {
    free((*item).r#match as *mut ::core::ffi::c_void);
    free((*item).text as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_switch_add_item(
    mut data: *mut window_switch_modedata,
) -> *mut window_switch_itemdata {
    let mut item: *mut window_switch_itemdata = ::core::ptr::null_mut::<window_switch_itemdata>();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut window_switch_itemdata>(),
    ) as *mut *mut window_switch_itemdata;
    let c2rust_fresh3 = (*data).item_size;
    (*data).item_size = (*data).item_size.wrapping_add(1);
    let c2rust_lvalue_ptr = &raw mut *(*data).item_list.offset(c2rust_fresh3 as isize);
    *c2rust_lvalue_ptr = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_switch_itemdata>(),
    ) as *mut window_switch_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
}
unsafe extern "C" fn window_switch_add_session(
    mut data: *mut window_switch_modedata,
    mut s: *mut session,
    mut order: *mut u_int,
) {
    let mut item: *mut window_switch_itemdata = ::core::ptr::null_mut::<window_switch_itemdata>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    ft = format_create(
        (*(*data).wp)
            .model
            .expect("switch mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        s,
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    item = window_switch_add_item(data);
    (*item).r#type = window_switch_type::WINDOW_SWITCH_TYPE_SESSION;
    (*item).session = (*s).id.get() as ::core::ffi::c_int;
    (*item).winlink = -1 as ::core::ffi::c_int;
    (*item).tag = s.expose_provenance() as uint64_t;
    let c2rust_fresh4 = *order;
    *order = (*order).wrapping_add(1);
    (*item).order = c2rust_fresh4;
    (*item).text = format_expand(ft, (*data).format);
    format_free(ft);
}
unsafe extern "C" fn window_switch_add_window(
    mut data: *mut window_switch_modedata,
    mut wl: *mut winlink,
    mut order: *mut u_int,
) {
    let mut item: *mut window_switch_itemdata = ::core::ptr::null_mut::<window_switch_itemdata>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    ft = format_create(
        (*(*data).wp)
            .model
            .expect("switch mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        (*wl).session,
        wl,
        ::core::ptr::null_mut::<window_pane>(),
    );
    item = window_switch_add_item(data);
    (*item).r#type = window_switch_type::WINDOW_SWITCH_TYPE_WINDOW;
    (*item).session = (*(*wl).session).id.get() as ::core::ffi::c_int;
    (*item).winlink = (*wl).idx;
    (*item).tag = wl.expose_provenance() as uint64_t;
    let c2rust_fresh2 = *order;
    *order = (*order).wrapping_add(1);
    (*item).order = c2rust_fresh2;
    (*item).text = format_expand(ft, (*data).format);
    format_free(ft);
}
unsafe extern "C" fn window_switch_compare(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut a: *const *mut window_switch_itemdata = a0 as *const *mut window_switch_itemdata;
    let mut b: *const *mut window_switch_itemdata = b0 as *const *mut window_switch_itemdata;
    if (**a).score > (**b).score {
        return -1 as ::core::ffi::c_int;
    }
    if (**a).score < (**b).score {
        return 1 as ::core::ffi::c_int;
    }
    if (**a).order < (**b).order {
        return -1 as ::core::ffi::c_int;
    }
    if (**a).order > (**b).order {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_switch_build(mut data: *mut window_switch_modedata) {
    let mut item: *mut window_switch_itemdata = ::core::ptr::null_mut::<window_switch_itemdata>();
    let mut m: *mut *mut window_switch_itemdata =
        ::core::ptr::null_mut::<*mut window_switch_itemdata>();
    let mut f: *const ::core::ffi::c_char = (*data).filter;
    let mut ns: u_int = 0;
    let mut nw: u_int = 0;
    let mut i: u_int = 0;
    let mut n: u_int = 0 as u_int;
    let mut order: u_int = 0 as u_int;
    let mut sx: u_int = (*(*data).screen.grid).sx;
    let mut sl: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    let mut wl: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ::core::ptr::null_mut::<sort_order>(),
    };
    sort_crit.order = sort_order::SORT_NAME;
    sort_crit.reversed = 0 as ::core::ffi::c_int;
    i = 0 as u_int;
    while i < (*data).item_size {
        window_switch_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ::core::ptr::null_mut::<*mut window_switch_itemdata>();
    (*data).item_size = 0 as u_int;
    match (*data).r#type {
        window_switch_type::WINDOW_SWITCH_TYPE_SESSION => {
            sl = sort_get_sessions(&raw mut ns, &raw mut sort_crit);
            i = 0 as u_int;
            while i < ns {
                window_switch_add_session(data, *sl.offset(i as isize), &raw mut order);
                i = i.wrapping_add(1);
            }
        }
        window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => {
            wl = sort_get_winlinks(&raw mut nw, &raw mut sort_crit);
            i = 0 as u_int;
            while i < nw {
                window_switch_add_window(data, *wl.offset(i as isize), &raw mut order);
                i = i.wrapping_add(1);
            }
        }
        _ => {}
    }
    i = 0 as u_int;
    while i < (*data).item_size {
        item = *(*data).item_list.offset(i as isize);
        if *f as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            m = xreallocarray(
                m as *mut ::core::ffi::c_void,
                n.wrapping_add(1 as u_int) as size_t,
                ::core::mem::size_of::<*mut window_switch_itemdata>(),
            ) as *mut *mut window_switch_itemdata;
            let c2rust_fresh0 = n;
            n = n.wrapping_add(1);
            *m.offset(c2rust_fresh0 as isize) = item;
        } else {
            (*item).r#match = fuzzy_match(f, (*item).text, sx, &raw mut (*item).score);
            if !(*item).r#match.is_null() {
                m = xreallocarray(
                    m as *mut ::core::ffi::c_void,
                    n.wrapping_add(1 as u_int) as size_t,
                    ::core::mem::size_of::<*mut window_switch_itemdata>(),
                ) as *mut *mut window_switch_itemdata;
                let c2rust_fresh1 = n;
                n = n.wrapping_add(1);
                *m.offset(c2rust_fresh1 as isize) = item;
            }
        }
        i = i.wrapping_add(1);
    }
    if n > 1 as u_int {
        qsort(
            m as *mut ::core::ffi::c_void,
            n as size_t,
            ::core::mem::size_of::<*mut window_switch_itemdata>(),
            Some(
                window_switch_compare
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_void,
                        *const ::core::ffi::c_void,
                    ) -> ::core::ffi::c_int,
            ),
        );
    }
    free((*data).matches as *mut ::core::ffi::c_void);
    (*data).matches = m;
    (*data).matches_size = n;
}
unsafe extern "C" fn window_switch_visible(mut data: *mut window_switch_modedata) -> u_int {
    let mut sy: u_int = (*(*data).screen.grid).sy;
    if sy <= 1 as u_int {
        return 0 as u_int;
    }
    return sy.wrapping_sub(1 as u_int);
}
unsafe extern "C" fn window_switch_set_current(
    mut data: *mut window_switch_modedata,
    mut current: u_int,
) {
    let mut visible: u_int = window_switch_visible(data);
    if (*data).matches_size == 0 as u_int {
        (*data).current = 0 as u_int;
        (*data).offset = 0 as u_int;
        return;
    }
    if current > (*data).matches_size.wrapping_sub(1 as u_int) {
        current = (*data).matches_size.wrapping_sub(1 as u_int);
    }
    (*data).current = current;
    if (*data).current < (*data).offset {
        (*data).offset = (*data).current;
    } else if visible != 0 as u_int && (*data).current >= (*data).offset.wrapping_add(visible) {
        (*data).offset = (*data)
            .current
            .wrapping_sub(visible)
            .wrapping_add(1 as u_int);
    }
}
unsafe extern "C" fn window_switch_draw_screen(mut wme: *mut window_mode_entry) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_switch_modedata = (*wme).data as *mut window_switch_modedata;
    let mut oo: *mut options = (*wp).options;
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
    let mut s: *mut screen = &raw mut (*data).screen;
    let mut sx: u_int = (*(*s).grid).sx;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut sy: u_int = (*(*s).grid).sy;
    let mut visible: u_int = 0;
    let mut idx: u_int = 0;
    let mut item: *mut window_switch_itemdata = ::core::ptr::null_mut::<window_switch_itemdata>();
    let mut mgc: grid_cell = grid_cell {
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
    let mut sgc: grid_cell = grid_cell {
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
    let mut dgc: *const grid_cell = &raw const grid_default_cell;
    let mut pdd: prompt_draw_data = prompt_draw_data {
        ctx: ::core::ptr::null_mut::<screen_write_ctx>(),
        cursor_x: ::core::ptr::null_mut::<u_int>(),
        area_x: 0,
        area_width: 0,
        prompt_line: 0,
    };
    screen_write_start(&raw mut ctx, s);
    screen_write_clearscreen(&raw mut ctx, 8 as u_int);
    if sy <= 1 as u_int {
        screen_write_stop(&raw mut ctx);
        return;
    }
    style_apply(
        &raw mut mgc,
        oo,
        b"switch-mode-match-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    style_apply(
        &raw mut sgc,
        oo,
        b"mode-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    visible = window_switch_visible(data);
    i = 0 as u_int;
    while i < visible {
        idx = (*data).offset.wrapping_add(i);
        if idx >= (*data).matches_size {
            break;
        }
        item = *(*data).matches.offset(idx as isize);
        screen_write_cursormove(
            &raw mut ctx,
            0 as ::core::ffi::c_int,
            i as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        if idx != (*data).current {
            format_draw(
                &raw mut ctx,
                dgc,
                sx,
                (*item).text,
                ::core::ptr::null_mut::<style_ranges>(),
                0 as ::core::ffi::c_int,
            );
        } else {
            screen_write_clearendofline(&raw mut ctx, sgc.bg as u_int);
            format_draw(
                &raw mut ctx,
                &raw mut sgc,
                sx,
                (*item).text,
                ::core::ptr::null_mut::<style_ranges>(),
                0 as ::core::ffi::c_int,
            );
        }
        if !(*item).r#match.is_null() {
            j = 0 as u_int;
            while j < sx {
                if *(*item)
                    .r#match
                    .offset((j >> 3 as ::core::ffi::c_int) as isize)
                    as ::core::ffi::c_int
                    & (1 as ::core::ffi::c_int) << (j & 0x7 as u_int)
                    != 0
                {
                    grid_get_cell((*s).grid, j, i, &raw mut gc);
                    gc.attr = mgc.attr;
                    gc.fg = mgc.fg;
                    gc.bg = mgc.bg;
                    screen_write_cursormove(
                        &raw mut ctx,
                        j as ::core::ffi::c_int,
                        i as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                    screen_write_cell(&raw mut ctx, &raw mut gc);
                }
                j = j.wrapping_add(1);
            }
        }
        i = i.wrapping_add(1);
    }
    if !(*data).prompt.is_null() {
        pdd.ctx = &raw mut ctx;
        pdd.cursor_x = &raw mut (*data).prompt_cx;
        pdd.area_x = 0 as u_int;
        pdd.area_width = sx;
        pdd.prompt_line = sy.wrapping_sub(1 as u_int);
        (*s).mode |= MODE_CURSOR;
        prompt_draw((*data).prompt, &raw mut pdd);
        screen_write_cursormove(
            &raw mut ctx,
            (*data).prompt_cx as ::core::ffi::c_int,
            sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
    }
    screen_write_stop(&raw mut ctx);
}
unsafe extern "C" fn window_switch_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *mut cmd_find_state,
    mut args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_switch_modedata = ::core::ptr::null_mut::<window_switch_modedata>();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    let mut pd: prompt_create_data = prompt_create_data {
        core: (*wp).model.expect("switch mode pane has no core owner"),
        fs: ::core::ptr::null_mut::<cmd_find_state>(),
        prompt: ::core::ptr::null::<::core::ffi::c_char>(),
        input: ::core::ptr::null::<::core::ffi::c_char>(),
        r#type: prompt_type::PROMPT_TYPE_COMMAND,
        flags: 0,
        style: grid_cell {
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
        command_style: grid_cell {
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
        style_str: ::core::ptr::null::<::core::ffi::c_char>(),
        command_style_str: ::core::ptr::null::<::core::ffi::c_char>(),
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        command_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        command_ccolour: 0,
        cmode: 0,
        command_cmode: 0,
        message_format: ::core::ptr::null::<::core::ffi::c_char>(),
        keys: 0,
        word_separators: ::core::ptr::null::<::core::ffi::c_char>(),
        inputcb: None,
        freecb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
    };
    data = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_switch_modedata>(),
    ) as *mut window_switch_modedata;
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).wp = wp;
    if args_has(args, 'w' as u_char) != 0 {
        (*data).r#type = window_switch_type::WINDOW_SWITCH_TYPE_WINDOW;
    } else {
        (*data).r#type = window_switch_type::WINDOW_SWITCH_TYPE_SESSION;
    }
    (*data).filter = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    if args.is_null() || args_has(args, 'F' as u_char) == 0 {
        (*data).format = xstrdup(WINDOW_SWITCH_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u_char));
    }
    if args.is_null() || args_count(args) == 0 as u_int {
        (*data).command = xstrdup(WINDOW_SWITCH_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u_int));
    }
    memset(
        &raw mut pd as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<prompt_create_data>(),
    );
    prompt_set_options(&raw mut pd, (*fs).s);
    pd.fs = fs;
    pd.prompt = b"(search) \0".as_ptr() as *const ::core::ffi::c_char;
    pd.input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    pd.r#type = prompt_type::PROMPT_TYPE_SEARCH;
    pd.flags = PROMPT_INCREMENTAL | PROMPT_NOFORMAT | PROMPT_ISMODE | PROMPT_EDITARROWS;
    pd.inputcb = Some(
        window_switch_prompt_callback
            as unsafe extern "C" fn(
                *mut ::core::ffi::c_void,
                *const ::core::ffi::c_char,
                prompt_key_result,
            ) -> prompt_result,
    ) as prompt_input_cb;
    pd.data = data as *mut ::core::ffi::c_void;
    (*data).prompt = prompt_create(&raw mut pd);
    prompt_update(
        (*data).prompt,
        b"(search) \0".as_ptr() as *const ::core::ffi::c_char,
        (*data).filter,
    );
    s = &raw mut (*data).screen;
    screen_init(s, (*(*wp).base.grid).sx, (*(*wp).base.grid).sy, 0 as u_int);
    if args_has(args, 'Z' as u_char) == 0 {
        (*data).zoomed = -1 as ::core::ffi::c_int;
    } else {
        (*data).zoomed = (*(*wp).window).flags & WINDOW_ZOOMED;
        if (*data).zoomed == 0 && window_zoom(wp) == 0 as ::core::ffi::c_int {
            server_redraw_window((*wp).window);
        }
    }
    window_switch_build(data);
    prompt_incremental_start((*data).prompt);
    window_switch_draw_screen(wme);
    return s;
}
unsafe extern "C" fn window_switch_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_switch_modedata = (*wme).data as *mut window_switch_modedata;
    let mut i: u_int = 0;
    if (*data).zoomed == 0 as ::core::ffi::c_int {
        server_unzoom_window((*(*wme).wp).window);
    }
    i = 0 as u_int;
    while i < (*data).item_size {
        window_switch_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).matches as *mut ::core::ffi::c_void);
    free((*data).filter as *mut ::core::ffi::c_void);
    prompt_free((*data).prompt);
    free((*data).format as *mut ::core::ffi::c_void);
    free((*data).command as *mut ::core::ffi::c_void);
    screen_free(&raw mut (*data).screen);
    free(data as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_switch_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_switch_modedata = (*wme).data as *mut window_switch_modedata;
    let mut s: *mut screen = &raw mut (*data).screen;
    screen_resize(s, sx, sy, 0 as ::core::ffi::c_int);
    window_switch_build(data);
    window_switch_set_current(data, (*data).current);
    window_switch_draw_screen(wme);
}
unsafe extern "C" fn window_switch_run_command(
    mut data: *mut window_switch_modedata,
    mut c: *mut client,
) -> ::core::ffi::c_int {
    let mut item: *mut window_switch_itemdata = ::core::ptr::null_mut::<window_switch_itemdata>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut target: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    let mut command: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut status: cmd_parse_status = cmd_parse_status::CMD_PARSE_ERROR;
    if (*data).matches_size == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    item = *(*data).matches.offset((*data).current as isize);
    cmd_find_clear_state(&raw mut fs, 0 as ::core::ffi::c_int);
    match (*item).r#type {
        window_switch_type::WINDOW_SWITCH_TYPE_SESSION => {
            s = session_find_by_id(SessionId::new((*item).session as u_int));
            if !s.is_null() {
                xasprintf(
                    &raw mut target,
                    b"=%s:\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                );
                cmd_find_from_session(&raw mut fs, s, 0 as ::core::ffi::c_int);
            }
        }
        window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => {
            s = session_find_by_id(SessionId::new((*item).session as u_int));
            if !s.is_null() {
                wl = winlink_find_by_index(&raw mut (*s).windows, (*item).winlink);
                if !s.is_null() && !wl.is_null() {
                    xasprintf(
                        &raw mut target,
                        b"=%s:%u.\0".as_ptr() as *const ::core::ffi::c_char,
                        (*s).name,
                        (*wl).idx,
                    );
                    cmd_find_from_winlink(&raw mut fs, wl, 0 as ::core::ffi::c_int);
                }
            }
        }
        _ => {}
    }
    if target.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    command = cmd_template_replace((*data).command, target, 1 as ::core::ffi::c_int);
    if !command.is_null() && *command as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        state = cmdq_new_state(
            &raw mut fs,
            ::core::ptr::null_mut::<key_event>(),
            0 as ::core::ffi::c_int,
        );
        status = cmd_parse_and_append(
            command,
            ::core::ptr::null_mut::<cmd_parse_input>(),
            c,
            state,
            &raw mut error,
        );
        if status.0 == cmd_parse_status::CMD_PARSE_ERROR.0 {
            if !c.is_null() {
                *error = toupper(*error as u_char as ::core::ffi::c_int) as ::core::ffi::c_char;
                status_message_set(
                    c,
                    -1 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    |message| message.c_str(error),
                );
            }
            free(error as *mut ::core::ffi::c_void);
        }
        cmdq_free_state(state);
    }
    free(command as *mut ::core::ffi::c_void);
    free(target as *mut ::core::ffi::c_void);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_switch_prompt_callback(
    mut arg: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_switch_modedata = arg as *mut window_switch_modedata;
    if key.0 != prompt_key_result::PROMPT_KEY_HANDLED.0 {
        return prompt_result::PROMPT_CONTINUE;
    }
    if s.is_null() {
        s = b"\0".as_ptr() as *const ::core::ffi::c_char;
    } else if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        s = s.offset(1);
    }
    free((*data).filter as *mut ::core::ffi::c_void);
    (*data).filter = xstrdup(s);
    window_switch_build(data);
    (*data).current = 0 as u_int;
    (*data).offset = 0 as u_int;
    return prompt_result::PROMPT_CONTINUE;
}
unsafe extern "C" fn window_switch_key(
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    mut m: *mut mouse_event,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_switch_modedata = (*wme).data as *mut window_switch_modedata;
    let mut visible: u_int = 0;
    let mut current: u_int = (*data).current;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut size: u_int = (*data).matches_size;
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut redraw: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        if m.is_null()
            || cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
                != 0 as ::core::ffi::c_int
        {
            return;
        }
        if !(*data).prompt.is_null()
            && (*(*data).screen.grid).sy != 0 as u_int
            && y == (*(*data).screen.grid).sy.wrapping_sub(1 as u_int)
            && (*m).b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_1 as u_int
            && (*m).b & MOUSE_MASK_DRAG as u_int == 0
            && !((*m).b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int)
        {
            result = prompt_mouse(
                (*data).prompt,
                x,
                0 as u_int,
                (*(*data).screen.grid).sx,
                &raw mut redraw,
            );
            if redraw != 0 || result.0 == prompt_key_result::PROMPT_KEY_HANDLED.0 {
                window_switch_draw_screen(wme);
                (*wp).flags |= PANE_REDRAW;
            }
            return;
        }
        match key {
            38654705664 => {
                if size != 0 as u_int && current != 0 as u_int {
                    window_switch_set_current(data, current.wrapping_sub(1 as u_int));
                }
            }
            34359738368 => {
                if size != 0 as u_int && current != size.wrapping_sub(1 as u_int) {
                    window_switch_set_current(data, current.wrapping_add(1 as u_int));
                }
            }
            17179869440 | 47244640512 => {
                if y >= window_switch_visible(data) || (*data).offset.wrapping_add(y) >= size {
                    return;
                }
                window_switch_set_current(data, (*data).offset.wrapping_add(y));
                if key == key_code_special::KEYC_DOUBLECLICK1_PANE.0 as key_code {
                    if window_switch_run_command(data, c) != 0 {
                        window_pane_reset_mode(wp);
                    }
                    return;
                }
            }
            _ => return,
        }
    } else {
        match key {
            35184372088944 | 35184372088939 => {
                key = key_code_special::KEYC_UP.0 as key_code;
            }
            35184372088942 | 35184372088938 => {
                key = key_code_special::KEYC_DOWN.0 as key_code;
            }
            _ => {}
        }
        match key {
            13 => {
                if window_switch_run_command(data, c) != 0 {
                    window_pane_reset_mode(wp);
                }
                return;
            }
            27 | 35184372088923 | 35184372088931 | 35184372088935 => {
                window_pane_reset_mode(wp);
                return;
            }
            _ => {}
        }
        if !(*data).prompt.is_null() {
            result = prompt_key((*data).prompt, key, &raw mut redraw);
            if redraw != 0 {
                window_switch_draw_screen(wme);
                (*wp).flags |= PANE_REDRAW;
            }
            if result.0 == prompt_key_result::PROMPT_KEY_HANDLED.0
                || result.0 == prompt_key_result::PROMPT_KEY_NOT_HANDLED.0
            {
                return;
            }
            current = (*data).current;
            size = (*data).matches_size;
        }
        match key {
            8589934619 => {
                if size != 0 as u_int {
                    if current == 0 as u_int {
                        window_switch_set_current(data, size.wrapping_sub(1 as u_int));
                    } else {
                        window_switch_set_current(data, current.wrapping_sub(1 as u_int));
                    }
                }
            }
            8589934620 => {
                if size != 0 as u_int {
                    if current == size.wrapping_sub(1 as u_int) {
                        window_switch_set_current(data, 0 as u_int);
                    } else {
                        window_switch_set_current(data, current.wrapping_add(1 as u_int));
                    }
                }
            }
            8589934617 => {
                visible = window_switch_visible(data);
                if current >= visible {
                    window_switch_set_current(data, current.wrapping_sub(visible));
                } else {
                    window_switch_set_current(data, 0 as u_int);
                }
            }
            8589934616 => {
                visible = window_switch_visible(data);
                window_switch_set_current(data, current.wrapping_add(visible));
            }
            8589934614 => {
                window_switch_set_current(data, 0 as u_int);
            }
            8589934615 => {
                if size > 0 as u_int {
                    window_switch_set_current(data, size.wrapping_sub(1 as u_int));
                }
            }
            _ => {}
        }
    }
    window_switch_draw_screen(wme);
    (*wp).flags |= PANE_REDRAW;
}

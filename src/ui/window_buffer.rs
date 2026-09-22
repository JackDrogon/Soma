pub use crate::app::paste::paste_buffer;
pub use crate::app::server_client::{client, mouse_event};
pub use crate::command::arguments::args;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_defaults, format_defaults_paste_buffer, format_expand,
    format_free, format_true,
};
use crate::mux::PaneId;
pub use crate::mux::session::session;
pub use crate::mux::spawn::spawn_editor_state;
use crate::mux::spawn::{spawn_cancel_editor, spawn_editor, spawn_get_editor_pid};
use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{window_mode, window_mode_entry, window_pane, winlink};
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::screen::screen;
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::screen_write::screen_write_nputs;
use crate::ui::menu::box_lines;
pub use crate::ui::menu::menu_item;
use crate::ui::mode_tree::{
    mode_tree_add, mode_tree_build, mode_tree_down, mode_tree_draw, mode_tree_each_tagged,
    mode_tree_free, mode_tree_get_current, mode_tree_key, mode_tree_resize, mode_tree_run_command,
    mode_tree_start, mode_tree_up, mode_tree_zoom,
};
use crate::ui::sort::sort_get_buffers;
pub use crate::ui::sort::{sort_criteria, sort_order};

pub use crate::terminal::screen_write::screen_write_citem;

pub use crate::ui::mode_tree::mode_tree_data;

pub use crate::ui::mode_tree::mode_tree_item;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn paste_buffer_name(_: *mut paste_buffer) -> *const ::core::ffi::c_char;
    unsafe fn paste_buffer_order(_: *mut paste_buffer) -> u_int;
    unsafe fn paste_buffer_data(_: *mut paste_buffer, _: *mut size_t)
    -> *const ::core::ffi::c_char;
    unsafe fn paste_is_empty() -> ::core::ffi::c_int;
    unsafe fn paste_get_name(_: *const ::core::ffi::c_char) -> *mut paste_buffer;
    unsafe fn paste_free(_: *mut paste_buffer);
    unsafe fn paste_replace(_: *mut paste_buffer, _: *mut ::core::ffi::c_char, _: size_t);
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_find_copy_state(_: *mut cmd_find_state, _: *mut cmd_find_state);
    unsafe fn key_string_lookup_string(_: *const ::core::ffi::c_char) -> key_code;
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_box(
        _: *mut screen_write_ctx,
        _: u_int,
        _: u_int,
        _: box_lines,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn screen_write_clearcharacter(_: *mut screen_write_ctx, _: u_int, _: u_int);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn window_pane_reset_mode(_: *mut window_pane);
    unsafe fn utf8_strvis(
        _: *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: size_t,
        _: ::core::ffi::c_int,
    ) -> size_t;
}
pub use crate::config::key_string::key_code;
use crate::config::key_string::key_code_special;
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strlen, strstr, tolower};
pub use crate::platform::libc_bindings::{pid_t, size_t, ssize_t, u_char, u_int, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_buffer_modedata {
    pub wp: *mut window_pane,
    pub fs: cmd_find_state,
    pub data: *mut mode_tree_data,
    pub editor: *mut spawn_editor_state,
    pub edit: *mut window_buffer_editdata,
    pub command: *mut ::core::ffi::c_char,
    pub format: *mut ::core::ffi::c_char,
    pub key_format: *mut ::core::ffi::c_char,
    pub item_list: *mut *mut window_buffer_itemdata,
    pub item_size: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_buffer_itemdata {
    pub name: *const ::core::ffi::c_char,
    pub order: u_int,
    pub size: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_buffer_editdata {
    pub wp_id: u_int,
    pub name: *mut ::core::ffi::c_char,
    pub pb: *mut paste_buffer,
    pub editor: *mut spawn_editor_state,
}
pub type spawn_finish_edit_cb =
    Option<unsafe extern "C" fn(*mut ::core::ffi::c_char, size_t, *mut ::core::ffi::c_void) -> ()>;
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_OCTAL, VIS_TAB};
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const WINDOW_BUFFER_DEFAULT_COMMAND: [::core::ffi::c_char; 24] = unsafe {
    ::core::mem::transmute::<[u8; 24], [::core::ffi::c_char; 24]>(*b"paste-buffer -p -b '%%'\0")
};
pub const WINDOW_BUFFER_DEFAULT_FORMAT: [::core::ffi::c_char; 40] = unsafe {
    ::core::mem::transmute::<[u8; 40], [::core::ffi::c_char; 40]>(
        *b"#{t/p:buffer_created}: #{buffer_sample}\0",
    )
};
pub const WINDOW_BUFFER_DEFAULT_KEY_FORMAT: [::core::ffi::c_char; 83] = unsafe {
    ::core::mem::transmute::<[u8; 83], [::core::ffi::c_char; 83]>(
        *b"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}\0",
    )
};
static mut window_buffer_menu_items: [menu_item; 12] = [
    menu_item {
        name: b"Paste\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'p' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Paste Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'P' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Tag\0".as_ptr() as *const ::core::ffi::c_char,
        key: 't' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Tag All\0".as_ptr() as *const ::core::ffi::c_char,
        key: '\u{14}' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Tag None\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'T' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Delete\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'd' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Delete Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'D' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Cancel\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'q' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
];
#[unsafe(no_mangle)]
pub static mut window_buffer_mode: window_mode = window_mode {
    name: b"buffer-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: WINDOW_BUFFER_DEFAULT_FORMAT.as_ptr(),
    flags: 0,
    init: Some(
        window_buffer_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_buffer_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_buffer_resize as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: Some(window_buffer_update as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    style_changed: None,
    key: Some(
        window_buffer_key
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
static mut window_buffer_order_seq: [sort_order; 4] = [
    sort_order::SORT_CREATION,
    sort_order::SORT_NAME,
    sort_order::SORT_SIZE,
    sort_order::SORT_END,
];
unsafe extern "C" fn window_buffer_add_item(
    mut data: *mut window_buffer_modedata,
) -> *mut window_buffer_itemdata {
    let mut item: *mut window_buffer_itemdata = ::core::ptr::null_mut::<window_buffer_itemdata>();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut window_buffer_itemdata>(),
    ) as *mut *mut window_buffer_itemdata;
    let c2rust_fresh0 = (*data).item_size;
    (*data).item_size = (*data).item_size.wrapping_add(1);
    let c2rust_lvalue_ptr = &raw mut *(*data).item_list.offset(c2rust_fresh0 as isize);
    *c2rust_lvalue_ptr = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_buffer_itemdata>(),
    ) as *mut window_buffer_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
}
unsafe extern "C" fn window_buffer_free_item(mut item: *mut window_buffer_itemdata) {
    free((*item).name as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_buffer_build(
    mut modedata: *mut ::core::ffi::c_void,
    mut sort_crit: *mut sort_criteria,
    _tag: *mut uint64_t,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut data: *mut window_buffer_modedata = modedata as *mut window_buffer_modedata;
    let mut item: *mut window_buffer_itemdata = ::core::ptr::null_mut::<window_buffer_itemdata>();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut l: *mut *mut paste_buffer = ::core::ptr::null_mut::<*mut paste_buffer>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    i = 0 as u_int;
    while i < (*data).item_size {
        window_buffer_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ::core::ptr::null_mut::<*mut window_buffer_itemdata>();
    (*data).item_size = 0 as u_int;
    l = sort_get_buffers(&raw mut n, sort_crit);
    i = 0 as u_int;
    while i < n {
        item = window_buffer_add_item(data);
        (*item).name = xstrdup(paste_buffer_name(*l.offset(i as isize)));
        paste_buffer_data(*l.offset(i as isize), &raw mut (*item).size);
        (*item).order = paste_buffer_order(*l.offset(i as isize));
        i = i.wrapping_add(1);
    }
    if cmd_find_valid_state(&raw mut (*data).fs) != 0 {
        s = (*data).fs.s;
        wl = (*data).fs.wl;
        wp = (*data).fs.wp;
    }
    i = 0 as u_int;
    while i < (*data).item_size {
        item = *(*data).item_list.offset(i as isize);
        pb = paste_get_name((*item).name);
        's_93: {
            if !pb.is_null() {
                ft = format_create(
                    (*(*data).wp)
                        .model
                        .expect("buffer mode pane has no core owner"),
                    ::core::ptr::null_mut::<client>(),
                    ::core::ptr::null_mut::<cmdq_item>(),
                    FORMAT_NONE,
                    0 as ::core::ffi::c_int,
                );
                format_defaults(ft, ::core::ptr::null_mut::<client>(), s, wl, wp);
                format_defaults_paste_buffer(ft, pb);
                if !filter.is_null() {
                    cp = format_expand(ft, filter);
                    if format_true(cp) == 0 {
                        free(cp as *mut ::core::ffi::c_void);
                        format_free(ft);
                        break 's_93;
                    } else {
                        free(cp as *mut ::core::ffi::c_void);
                    }
                }
                text = format_expand(ft, (*data).format);
                mode_tree_add(
                    (*data).data,
                    ::core::ptr::null_mut::<mode_tree_item>(),
                    item as *mut ::core::ffi::c_void,
                    (*item).order as uint64_t,
                    (*item).name,
                    text,
                    -1 as ::core::ffi::c_int,
                );
                free(text as *mut ::core::ffi::c_void);
                format_free(ft);
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn window_buffer_draw(
    _modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut item: *mut window_buffer_itemdata = itemdata as *mut window_buffer_itemdata;
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut pdata: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut start: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut psize: size_t = 0;
    let mut i: u_int = 0;
    let mut cx: u_int = (*(*ctx).s).cx;
    let mut cy: u_int = (*(*ctx).s).cy;
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return;
    }
    end = paste_buffer_data(pb, &raw mut psize);
    pdata = end;
    i = 0 as u_int;
    while i < sy {
        start = end;
        while end != pdata.offset(psize as isize)
            && *end as ::core::ffi::c_int != '\n' as ::core::ffi::c_int
        {
            end = end.offset(1);
        }
        buf = xreallocarray(
            buf as *mut ::core::ffi::c_void,
            4 as size_t,
            (end.offset_from(start) + 1isize) as size_t,
        ) as *mut ::core::ffi::c_char;
        utf8_strvis(
            buf,
            start,
            end.offset_from(start) as size_t,
            VIS_OCTAL | VIS_CSTYLE | VIS_TAB,
        );
        if *buf as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            screen_write_cursormove(
                ctx,
                cx as ::core::ffi::c_int,
                cy.wrapping_add(i) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            screen_write_nputs(ctx, sx as ssize_t, &raw const grid_default_cell, |out| {
                out.c_str(buf)
            });
        }
        if end == pdata.offset(psize as isize) {
            break;
        }
        end = end.offset(1);
        i = i.wrapping_add(1);
    }
    free(buf as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_buffer_find(
    mut data: *const ::core::ffi::c_void,
    mut datalen: size_t,
    mut find: *const ::core::ffi::c_void,
    mut findlen: size_t,
    mut icase: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut udata: *const u_char = data as *const u_char;
    let mut ufind: *const u_char = find as *const u_char;
    let mut i: size_t = 0;
    let mut j: size_t = 0;
    if findlen == 0 as size_t || datalen < findlen {
        return 0 as ::core::ffi::c_int;
    }
    i = 0 as size_t;
    while i.wrapping_add(findlen) <= datalen {
        j = 0 as size_t;
        while j < findlen {
            if icase == 0
                && *udata.offset(i.wrapping_add(j) as isize) as ::core::ffi::c_int
                    != *ufind.offset(j as isize) as ::core::ffi::c_int
            {
                break;
            }
            if icase != 0
                && tolower(*udata.offset(i.wrapping_add(j) as isize) as ::core::ffi::c_int)
                    != tolower(*ufind.offset(j as isize) as ::core::ffi::c_int)
            {
                break;
            }
            j = j.wrapping_add(1);
        }
        if j == findlen {
            return 1 as ::core::ffi::c_int;
        }
        i = i.wrapping_add(1);
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_buffer_search(
    _modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ss: *const ::core::ffi::c_char,
    mut icase: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut item: *mut window_buffer_itemdata = itemdata as *mut window_buffer_itemdata;
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut bufdata: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bufsize: size_t = 0;
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if icase != 0 {
        if !strcasestr((*item).name, ss).is_null() {
            return 1 as ::core::ffi::c_int;
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        return window_buffer_find(
            bufdata as *const ::core::ffi::c_void,
            bufsize,
            ss as *const ::core::ffi::c_void,
            strlen(ss),
            icase,
        );
    } else {
        if !(strstr((*item).name, ss) as *const ::core::ffi::c_char).is_null() {
            return 1 as ::core::ffi::c_int;
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        return window_buffer_find(
            bufdata as *const ::core::ffi::c_void,
            bufsize,
            ss as *const ::core::ffi::c_void,
            strlen(ss),
            icase,
        );
    };
}
unsafe extern "C" fn window_buffer_menu(
    mut modedata: *mut ::core::ffi::c_void,
    mut c: *mut client,
    mut key: key_code,
) {
    let mut data: *mut window_buffer_modedata = modedata as *mut window_buffer_modedata;
    let mut wp: *mut window_pane = (*data).wp;
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    wme = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).data != modedata {
        return;
    }
    window_buffer_key(
        wme,
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        key,
        ::core::ptr::null_mut::<mouse_event>(),
    );
}
unsafe extern "C" fn window_buffer_get_key(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut line: u_int,
) -> key_code {
    let mut data: *mut window_buffer_modedata = modedata as *mut window_buffer_modedata;
    let mut item: *mut window_buffer_itemdata = itemdata as *mut window_buffer_itemdata;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: key_code = 0;
    if cmd_find_valid_state(&raw mut (*data).fs) != 0 {
        s = (*data).fs.s;
        wl = (*data).fs.wl;
        wp = (*data).fs.wp;
    }
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return key_code_special::KEYC_NONE.0 as key_code;
    }
    ft = format_create(
        (*(*data).wp)
            .model
            .expect("buffer mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    format_defaults(ft, ::core::ptr::null_mut::<client>(), s, wl, wp);
    format_defaults_paste_buffer(ft, pb);
    format_add(
        ft,
        b"line\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        line,
    );
    expanded = format_expand(ft, (*data).key_format);
    key = key_string_lookup_string(expanded);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return key;
}
unsafe extern "C" fn window_buffer_sort(mut sort_crit: *mut sort_criteria) {
    (*sort_crit).order_seq = &raw mut window_buffer_order_seq as *mut sort_order;
    if (*sort_crit).order.0 == sort_order::SORT_END.0 {
        (*sort_crit).order = *(*sort_crit).order_seq.offset(0isize);
    }
}
static mut window_buffer_help_lines: [*const ::core::ffi::c_char; 8] = [
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          p #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          P #[#{E:tree-mode-border-style},acs]x#[default] Paste tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Delete selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Delete tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 in editor\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter\0"
        .as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
unsafe extern "C" fn window_buffer_help(
    mut width: *mut u_int,
    mut item: *mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 0 as u_int;
    *item = b"buffer\0".as_ptr() as *const ::core::ffi::c_char;
    return &raw mut window_buffer_help_lines as *mut *const ::core::ffi::c_char;
}
unsafe extern "C" fn window_buffer_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *mut cmd_find_state,
    mut args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_buffer_modedata = ::core::ptr::null_mut::<window_buffer_modedata>();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    data = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_buffer_modedata>(),
    ) as *mut window_buffer_modedata;
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).wp = wp;
    cmd_find_copy_state(&raw mut (*data).fs, fs);
    if args.is_null() || args_has(args, 'F' as u_char) == 0 {
        (*data).format = xstrdup(WINDOW_BUFFER_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u_char));
    }
    if args.is_null() || args_has(args, 'K' as u_char) == 0 {
        (*data).key_format = xstrdup(WINDOW_BUFFER_DEFAULT_KEY_FORMAT.as_ptr());
    } else {
        (*data).key_format = xstrdup(args_get(args, 'K' as u_char));
    }
    if args.is_null() || args_count(args) == 0 as u_int {
        (*data).command = xstrdup(WINDOW_BUFFER_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u_int));
    }
    (*data).data = mode_tree_start(
        wp,
        args,
        Some(
            window_buffer_build
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut sort_criteria,
                    *mut uint64_t,
                    *const ::core::ffi::c_char,
                ) -> (),
        ),
        Some(
            window_buffer_draw
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut screen_write_ctx,
                    u_int,
                    u_int,
                ) -> (),
        ),
        Some(
            window_buffer_search
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    ::core::ffi::c_int,
                ) -> ::core::ffi::c_int,
        ),
        Some(
            window_buffer_menu
                as unsafe extern "C" fn(*mut ::core::ffi::c_void, *mut client, key_code) -> (),
        ),
        None,
        Some(
            window_buffer_get_key
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    u_int,
                ) -> key_code,
        ),
        None,
        Some(window_buffer_sort as unsafe extern "C" fn(*mut sort_criteria) -> ()),
        Some(
            window_buffer_help
                as unsafe extern "C" fn(
                    *mut u_int,
                    *mut *const ::core::ffi::c_char,
                ) -> *mut *const ::core::ffi::c_char,
        ),
        data as *mut ::core::ffi::c_void,
        &raw const window_buffer_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    return s;
}
unsafe extern "C" fn window_buffer_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_buffer_modedata = (*wme).data as *mut window_buffer_modedata;
    let mut i: u_int = 0;
    if data.is_null() {
        return;
    }
    if !(*data).editor.is_null() {
        spawn_cancel_editor((*data).editor);
        window_buffer_finish_edit((*data).edit);
    }
    mode_tree_free((*data).data);
    i = 0 as u_int;
    while i < (*data).item_size {
        window_buffer_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).format as *mut ::core::ffi::c_void);
    free((*data).key_format as *mut ::core::ffi::c_void);
    free((*data).command as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_buffer_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_buffer_modedata = (*wme).data as *mut window_buffer_modedata;
    mode_tree_resize((*data).data, sx, sy);
}
unsafe extern "C" fn window_buffer_update(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_buffer_modedata = (*wme).data as *mut window_buffer_modedata;
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    window_buffer_draw_waiting(data);
    (*(*data).wp).flags |= PANE_REDRAW;
}
unsafe extern "C" fn window_buffer_do_delete(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    _c: *mut client,
    _key: key_code,
) {
    let mut data: *mut window_buffer_modedata = modedata as *mut window_buffer_modedata;
    let mut item: *mut window_buffer_itemdata = itemdata as *mut window_buffer_itemdata;
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    if item == mode_tree_get_current((*data).data) as *mut window_buffer_itemdata
        && mode_tree_down((*data).data, 0 as ::core::ffi::c_int) == 0
    {
        mode_tree_up((*data).data, 0 as ::core::ffi::c_int);
    }
    pb = paste_get_name((*item).name);
    if !pb.is_null() {
        paste_free(pb);
    }
}
unsafe extern "C" fn window_buffer_do_paste(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut c: *mut client,
    _key: key_code,
) {
    let mut data: *mut window_buffer_modedata = modedata as *mut window_buffer_modedata;
    let mut item: *mut window_buffer_itemdata = itemdata as *mut window_buffer_itemdata;
    if !paste_get_name((*item).name).is_null() {
        mode_tree_run_command(
            c,
            ::core::ptr::null_mut::<cmd_find_state>(),
            (*data).command,
            (*item).name,
        );
    }
}
unsafe extern "C" fn window_buffer_finish_edit(mut ed: *mut window_buffer_editdata) {
    free((*ed).name as *mut ::core::ffi::c_void);
    free(ed as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_buffer_draw_waiting(mut data: *mut window_buffer_modedata) {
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
    let mut s: *mut screen = (*(*data).wp).screen;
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
    let mut text: [::core::ffi::c_char; 128] = [0; 128];
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut box_w: u_int = 0;
    let mut box_h: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut text_x: u_int = 0;
    let mut textlen: size_t = 0;
    let mut pid: pid_t = 0;
    if (*data).editor.is_null() {
        return;
    }
    sx = (*(*s).grid).sx;
    sy = (*(*s).grid).sy;
    if sx == 0 as u_int || sy == 0 as u_int {
        return;
    }
    pid = spawn_get_editor_pid((*data).editor);
    if pid == -1 as ::core::ffi::c_int {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR (PID %ld)\0".as_ptr() as *const ::core::ffi::c_char,
            pid as ::core::ffi::c_long,
        );
    }
    textlen = strlen(&raw mut text as *mut ::core::ffi::c_char);
    box_w = textlen.wrapping_add(4 as size_t) as u_int;
    box_h = 3 as u_int;
    if sx < box_w || sy < box_h {
        return;
    }
    x = sx.wrapping_sub(box_w).wrapping_div(2 as u_int);
    y = sy.wrapping_sub(box_h).wrapping_div(2 as u_int);
    text_x = (x as size_t).wrapping_add(
        (box_w as size_t)
            .wrapping_sub(textlen)
            .wrapping_div(2 as size_t),
    ) as u_int;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    screen_write_start(&raw mut ctx, s);
    screen_write_cursormove(
        &raw mut ctx,
        x as ::core::ffi::c_int,
        y as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_box(
        &raw mut ctx,
        box_w,
        box_h,
        box_lines::BOX_LINES_DEFAULT,
        &raw mut gc,
        ::core::ptr::null::<::core::ffi::c_char>(),
    );
    screen_write_cursormove(
        &raw mut ctx,
        x.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        y.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_clearcharacter(&raw mut ctx, box_w.wrapping_sub(2 as u_int), gc.bg as u_int);
    screen_write_cursormove(
        &raw mut ctx,
        text_x as ::core::ffi::c_int,
        y.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_nputs(
        &raw mut ctx,
        box_w.wrapping_sub(2 as u_int) as ssize_t,
        &raw mut gc,
        |out| out.c_str(&raw const text as *const ::core::ffi::c_char),
    );
    screen_write_stop(&raw mut ctx);
}
unsafe extern "C" fn window_buffer_edit_close_cb(
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut ed: *mut window_buffer_editdata = arg as *mut window_buffer_editdata;
    let mut oldlen: size_t = 0;
    let mut oldbuf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut data: *mut window_buffer_modedata = ::core::ptr::null_mut::<window_buffer_modedata>();
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    wp = window_pane_find_by_id(PaneId::new((*ed).wp_id));
    if !wp.is_null() {
        wme = (*wp).modes.tqh_first;
        if !wme.is_null()
            && (*wme).mode
                == &raw const window_buffer_mode as *const crate::mux::window::window_mode
        {
            data = (*wme).data as *mut window_buffer_modedata;
            if std::ptr::addr_eq((*data).editor, (*ed).editor) {
                (*data).editor = ::core::ptr::null_mut::<spawn_editor_state>();
                (*data).edit = ::core::ptr::null_mut::<window_buffer_editdata>();
            }
        }
    }
    if buf.is_null() || len == 0 as size_t {
        window_buffer_finish_edit(ed);
        return;
    }
    pb = paste_get_name((*ed).name);
    if pb.is_null() || pb != (*ed).pb {
        window_buffer_finish_edit(ed);
        return;
    }
    oldbuf = paste_buffer_data(pb, &raw mut oldlen);
    if oldlen != 0 as size_t
        && *oldbuf.offset(oldlen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
            != '\n' as ::core::ffi::c_int
        && *buf.offset(len.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
            == '\n' as ::core::ffi::c_int
    {
        len = len.wrapping_sub(1);
    }
    if len != 0 as size_t {
        paste_replace(pb, buf, len);
    }
    wp = window_pane_find_by_id(PaneId::new((*ed).wp_id));
    if !wp.is_null() {
        wme = (*wp).modes.tqh_first;
        if !wme.is_null()
            && (*wme).mode
                == &raw const window_buffer_mode as *const crate::mux::window::window_mode
        {
            data = (*wme).data as *mut window_buffer_modedata;
            mode_tree_build((*data).data);
            mode_tree_draw((*data).data);
            window_buffer_draw_waiting(data);
        }
        (*wp).flags |= PANE_REDRAW;
    }
    window_buffer_finish_edit(ed);
}
unsafe extern "C" fn window_buffer_start_edit(
    mut data: *mut window_buffer_modedata,
    mut item: *mut window_buffer_itemdata,
    mut c: *mut client,
) {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut buf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut ed: *mut window_buffer_editdata = ::core::ptr::null_mut::<window_buffer_editdata>();
    if !(*data).editor.is_null() {
        return;
    }
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return;
    }
    buf = paste_buffer_data(pb, &raw mut len);
    ed = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_buffer_editdata>(),
    ) as *mut window_buffer_editdata;
    (*ed).wp_id = (*(*data).wp).id.get();
    (*ed).name = xstrdup(paste_buffer_name(pb));
    (*ed).pb = pb;
    (*ed).editor = spawn_editor(
        c,
        buf,
        len,
        Some(
            window_buffer_edit_close_cb
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_char,
                    size_t,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        ed as *mut ::core::ffi::c_void,
    );
    if (*ed).editor.is_null() {
        window_buffer_finish_edit(ed);
    } else {
        (*data).editor = (*ed).editor;
        (*data).edit = ed as *mut window_buffer_editdata;
    };
}
unsafe extern "C" fn window_buffer_key(
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    mut m: *mut mouse_event,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_buffer_modedata = (*wme).data as *mut window_buffer_modedata;
    let mut mtd: *mut mode_tree_data = (*data).data;
    let mut item: *mut window_buffer_itemdata = ::core::ptr::null_mut::<window_buffer_itemdata>();
    let mut finished: ::core::ffi::c_int = 0;
    if paste_is_empty() != 0 {
        finished = 1 as ::core::ffi::c_int;
    } else if !(*data).editor.is_null() {
        if key == 'q' as key_code || key == '\u{1b}' as key_code || key == '\u{3}' as key_code {
            finished = 1 as ::core::ffi::c_int;
        } else {
            finished = 0 as ::core::ffi::c_int;
        }
    } else {
        finished = mode_tree_key(
            mtd,
            c,
            &raw mut key,
            m,
            ::core::ptr::null_mut::<u_int>(),
            ::core::ptr::null_mut::<u_int>(),
        );
        match key {
            101 => {
                item = mode_tree_get_current(mtd) as *mut window_buffer_itemdata;
                window_buffer_start_edit(data, item, c);
            }
            100 => {
                item = mode_tree_get_current(mtd) as *mut window_buffer_itemdata;
                window_buffer_do_delete(
                    data as *mut ::core::ffi::c_void,
                    item as *mut ::core::ffi::c_void,
                    c,
                    key,
                );
                mode_tree_build(mtd);
            }
            68 => {
                mode_tree_each_tagged(
                    mtd,
                    Some(
                        window_buffer_do_delete
                            as unsafe extern "C" fn(
                                *mut ::core::ffi::c_void,
                                *mut ::core::ffi::c_void,
                                *mut client,
                                key_code,
                            ) -> (),
                    ),
                    c,
                    key,
                    0 as ::core::ffi::c_int,
                );
                mode_tree_build(mtd);
            }
            80 => {
                mode_tree_each_tagged(
                    mtd,
                    Some(
                        window_buffer_do_paste
                            as unsafe extern "C" fn(
                                *mut ::core::ffi::c_void,
                                *mut ::core::ffi::c_void,
                                *mut client,
                                key_code,
                            ) -> (),
                    ),
                    c,
                    key,
                    0 as ::core::ffi::c_int,
                );
                finished = 1 as ::core::ffi::c_int;
            }
            112 | 13 => {
                item = mode_tree_get_current(mtd) as *mut window_buffer_itemdata;
                window_buffer_do_paste(
                    data as *mut ::core::ffi::c_void,
                    item as *mut ::core::ffi::c_void,
                    c,
                    key,
                );
                finished = 1 as ::core::ffi::c_int;
            }
            _ => {}
        }
    }
    if finished != 0 || paste_is_empty() != 0 {
        window_pane_reset_mode(wp);
    } else {
        mode_tree_draw(mtd);
        window_buffer_draw_waiting(data);
        (*wp).flags |= PANE_REDRAW;
    };
}

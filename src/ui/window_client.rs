pub use crate::app::server_client::{client, mouse_event};
use crate::app::server_client::{
    server_client_detach, server_client_how_many, server_client_suspend, server_client_unref,
};
pub use crate::command::arguments::args;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::format::draw::{format_draw, style_ranges};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_create_defaults, format_defaults, format_expand, format_free,
    format_single, format_true,
};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_mode, window_mode_entry, window_pane, winlink};
pub use crate::process::proc::msgtype;
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::screen::screen;
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::style::style_apply;
pub use crate::ui::menu::{box_lines, menu_item};
use crate::ui::mode_tree::{
    mode_tree_add, mode_tree_build, mode_tree_down, mode_tree_draw, mode_tree_each_tagged,
    mode_tree_free, mode_tree_get_current, mode_tree_key, mode_tree_resize, mode_tree_run_command,
    mode_tree_start, mode_tree_view_name, mode_tree_zoom,
};
use crate::ui::sort::sort_get_clients;
pub use crate::ui::sort::{sort_criteria, sort_order};
use crate::ui::status::{status_at_line, status_line_size};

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
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn key_string_lookup_string(_: *const ::core::ffi::c_char) -> key_code;
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_fast_copy(
        _: *mut screen_write_ctx,
        _: *mut screen,
        _: u_int,
        _: u_int,
        _: u_int,
        _: u_int,
    );
    unsafe fn screen_write_hline(
        _: *mut screen_write_ctx,
        _: u_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: box_lines,
        _: *const grid_cell,
    );
    unsafe fn screen_write_vline(
        _: *mut screen_write_ctx,
        _: u_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: *const grid_cell,
    );
    unsafe fn screen_write_preview(_: *mut screen_write_ctx, _: *mut screen, _: u_int, _: u_int);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn window_pane_reset_mode(_: *mut window_pane);
}
pub use crate::config::key_string::key_code;
use crate::config::key_string::key_code_special;
use crate::platform::libc_bindings::{free, memcpy};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_client_modedata {
    pub wp: *mut window_pane,
    pub data: *mut mode_tree_data,
    pub format: *mut ::core::ffi::c_char,
    pub key_format: *mut ::core::ffi::c_char,
    pub command: *mut ::core::ffi::c_char,
    pub hide_preview_this_pane: ::core::ffi::c_int,
    pub preview_is_info: ::core::ffi::c_int,
    pub item_list: *mut *mut window_client_itemdata,
    pub item_size: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_client_itemdata {
    pub c: *mut client,
    pub ttyname: *mut ::core::ffi::c_char,
}
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TERM_INVALIDMS: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const WINDOW_CLIENT_DEFAULT_COMMAND: [::core::ffi::c_char; 22] = unsafe {
    ::core::mem::transmute::<[u8; 22], [::core::ffi::c_char; 22]>(*b"detach-client -t '%%'\0")
};
pub const WINDOW_CLIENT_DEFAULT_FORMAT: [::core::ffi::c_char; 78] = unsafe {
    ::core::mem::transmute::<[u8; 78], [::core::ffi::c_char; 78]>(
        *b"#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}\0",
    )
};
pub const WINDOW_CLIENT_DEFAULT_KEY_FORMAT: [::core::ffi::c_char; 83] = unsafe {
    ::core::mem::transmute::<[u8; 83], [::core::ffi::c_char; 83]>(
        *b"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}\0",
    )
};
static mut window_client_info_lines: [*const ::core::ffi::c_char; 23] = [
    b"#[fg=themelightgrey]Client Name   #[#{E:tree-mode-border-style},acs]x#[default] #{client_name} #[fg=themelightgrey]#[fg=themelightgrey](PID #{client_pid})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Session       #[#{E:tree-mode-border-style},acs]x#[default] #{session_name}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Attach Time   #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_created} #[fg=themelightgrey](#{t/r:client_created})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_activity} #[fg=themelightgrey](#{t/r:client_activity})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Terminal Type #[#{E:tree-mode-border-style},acs]x#[default] #{?client_termtype,#{client_termtype},Unknown}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]TERM          #[#{E:tree-mode-border-style},acs]x#[default] #{client_termname}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Size          #[#{E:tree-mode-border-style},acs]x#[default] #{client_width}x#{client_height} #[fg=themelightgrey](cell #{client_cell_width}x#{client_cell_height})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Bytes Written #[#{E:tree-mode-border-style},acs]x#[default] #{client_written} #[fg=themelightgrey](#{client_discarded} discarded)#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Features      #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:256},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:256}}#[default] #{?#{I/f:RGB},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:RGB}}#[default] #{?#{I/f:bpaste},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:bpaste}}#[default] #{?#{I/f:ccolour},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ccolour}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:clipboard},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:clipboard}}#[default] #{?#{I/f:cstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:cstyle}}#[default] #{?#{I/f:extkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:extkeys}}#[default] #{?#{I/f:focus},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:focus}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:hyperlinks},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:hyperlinks}}#[default] #{?#{I/f:ignorefkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ignorefkeys}}#[default] #{?#{I/f:margins},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:margins}}#[default] #{?#{I/f:mouse},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:mouse}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:osc7},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:osc7}}#[default] #{?#{I/f:overline},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:overline}}#[default] #{?#{I/f:progressbar},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:progressbar}}#[default] #{?#{I/f:rectfill},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:rectfill}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:sixel},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sixel}}#[default] #{?#{I/f:strikethrough},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:strikethrough}}#[default] #{?#{I/f:sync},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sync}}#[default] #{?#{I/f:title},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:title}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:usstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:usstyle}}#[default] #{?#{I/f:utf8},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:utf8}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[#{E:tree-mode-border-style},acs]qqqqqqqqqqqqqqn#{R:q,#{window_width}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]prefix        #[#{E:tree-mode-border-style},acs]x#[default] #{prefix}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]mouse         #[#{E:tree-mode-border-style},acs]x#[default] #{?mouse,#{?#{I/c:kmous},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/c:kmous},,#[align=right]unavailable: [kmous] missing}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]set-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{set-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{set-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]get-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{get-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{get-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]focus-events  #[#{E:tree-mode-border-style},acs]x#[default] #{?focus-events,#{?#{I/f:focus},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/f:focus},,#[align=right]unavailable: [Enfcs] or [Dcfcs] missing}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]extended-keys #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{extended-keys},off},#{?#{I/f:extkeys},,#[fg=themered]}#{extended-keys},#[fg=themelightgrey]off} #{?#{I/f:extkeys},,#[align=right]unavailable: [Eneks] or [Dseks] missing}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]set-titles    #[#{E:tree-mode-border-style},acs]x#[default] #{?set-titles,on,#[fg=themelightgrey]off}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]escape-time   #[#{E:tree-mode-border-style},acs]x#[default] #{escape-time} ms\0"
        .as_ptr() as *const ::core::ffi::c_char,
];
static mut window_client_menu_items: [menu_item; 9] = [
    menu_item {
        name: b"Detach\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'd' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Detach Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'D' as key_code,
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
pub static mut window_client_mode: window_mode = window_mode {
    name: b"client-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: WINDOW_CLIENT_DEFAULT_FORMAT.as_ptr(),
    flags: 0,
    init: Some(
        window_client_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_client_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_client_resize as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: Some(window_client_update as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    style_changed: None,
    key: Some(
        window_client_key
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
static mut window_client_order_seq: [sort_order; 5] = [
    sort_order::SORT_NAME,
    sort_order::SORT_SIZE,
    sort_order::SORT_CREATION,
    sort_order::SORT_ACTIVITY,
    sort_order::SORT_END,
];
unsafe extern "C" fn window_client_add_item(
    mut data: *mut window_client_modedata,
) -> *mut window_client_itemdata {
    let mut item: *mut window_client_itemdata = ::core::ptr::null_mut::<window_client_itemdata>();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut window_client_itemdata>(),
    ) as *mut *mut window_client_itemdata;
    let c2rust_fresh0 = (*data).item_size;
    (*data).item_size = (*data).item_size.wrapping_add(1);
    let c2rust_lvalue_ptr = &raw mut *(*data).item_list.offset(c2rust_fresh0 as isize);
    *c2rust_lvalue_ptr = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_client_itemdata>(),
    ) as *mut window_client_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
}
unsafe extern "C" fn window_client_free_item(mut item: *mut window_client_itemdata) {
    server_client_unref((*item).c);
    free((*item).ttyname as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_client_build(
    mut modedata: *mut ::core::ffi::c_void,
    mut sort_crit: *mut sort_criteria,
    _tag: *mut uint64_t,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut data: *mut window_client_modedata = modedata as *mut window_client_modedata;
    let mut item: *mut window_client_itemdata = ::core::ptr::null_mut::<window_client_itemdata>();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut l: *mut *mut client = ::core::ptr::null_mut::<*mut client>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    i = 0 as u_int;
    while i < (*data).item_size {
        window_client_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ::core::ptr::null_mut::<*mut window_client_itemdata>();
    (*data).item_size = 0 as u_int;
    l = sort_get_clients(&raw mut n, sort_crit);
    i = 0 as u_int;
    while i < n {
        if !((**l.offset(i as isize)).session.is_null()
            || (**l.offset(i as isize)).flags & CLIENT_UNATTACHEDFLAGS as uint64_t != 0)
        {
            item = window_client_add_item(data);
            (*item).c = *l.offset(i as isize);
            (*item).ttyname = xstrdup((**l.offset(i as isize)).ttyname);
            (**l.offset(i as isize)).references += 1;
        }
        i = i.wrapping_add(1);
    }
    i = 0 as u_int;
    while i < (*data).item_size {
        item = *(*data).item_list.offset(i as isize);
        c = (*item).c;
        's_71: {
            if !filter.is_null() {
                cp = format_single(
                    (*c).core_handle.expect("client missing core handle"),
                    ::core::ptr::null_mut::<cmdq_item>(),
                    filter,
                    c,
                    ::core::ptr::null_mut::<session>(),
                    ::core::ptr::null_mut::<winlink>(),
                    ::core::ptr::null_mut::<window_pane>(),
                );
                if format_true(cp) == 0 {
                    free(cp as *mut ::core::ffi::c_void);
                    break 's_71;
                } else {
                    free(cp as *mut ::core::ffi::c_void);
                }
            }
            text = format_single(
                (*c).core_handle.expect("client missing core handle"),
                ::core::ptr::null_mut::<cmdq_item>(),
                (*data).format,
                c,
                ::core::ptr::null_mut::<session>(),
                ::core::ptr::null_mut::<winlink>(),
                ::core::ptr::null_mut::<window_pane>(),
            );
            mode_tree_add(
                (*data).data,
                ::core::ptr::null_mut::<mode_tree_item>(),
                item as *mut ::core::ffi::c_void,
                c.expose_provenance() as uint64_t,
                (*c).name,
                text,
                -1 as ::core::ffi::c_int,
            );
            free(text as *mut ::core::ffi::c_void);
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn window_client_draw_info(
    _modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut item: *mut window_client_itemdata = itemdata as *mut window_client_itemdata;
    let mut c: *mut client = (*item).c;
    let mut s: *mut screen = (*ctx).s;
    let mut w: *mut window = (*(*(*c).session).curw).window;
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
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    let mut i: u_int = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    ft = format_create_defaults(
        (*c).core_handle.expect("client missing core handle"),
        ::core::ptr::null_mut::<cmdq_item>(),
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    if (*(*c).tty.term).flags & TERM_INVALIDMS != 0 {
        format_add(
            ft,
            b"clipboard_invalid\0".as_ptr() as *const ::core::ffi::c_char,
            b"1\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        format_add(
            ft,
            b"clipboard_invalid\0".as_ptr() as *const ::core::ffi::c_char,
            b"0\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    screen_write_cursormove(
        ctx,
        cx as ::core::ffi::c_int,
        cy as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[*const ::core::ffi::c_char; 23]>()
            .wrapping_div(::core::mem::size_of::<*const ::core::ffi::c_char>())
    {
        if i == sy {
            break;
        }
        expanded = format_expand(ft, window_client_info_lines[i as usize]);
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(i) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        format_draw(
            ctx,
            &raw const grid_default_cell,
            sx,
            expanded,
            ::core::ptr::null_mut::<style_ranges>(),
            0 as ::core::ffi::c_int,
        );
        free(expanded as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    if sx > 14 as u_int && i < sy {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
        style_apply(
            &raw mut gc,
            (*w).options,
            b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::ptr::null_mut::<format_tree>(),
        );
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(14 as u_int) as ::core::ffi::c_int,
            cy.wrapping_add(i) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_vline(
            ctx,
            sy.wrapping_sub(i),
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            &raw mut gc,
        );
    }
    format_free(ft);
}
unsafe extern "C" fn window_client_draw(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_client_modedata = modedata as *mut window_client_modedata;
    let mut item: *mut window_client_itemdata = itemdata as *mut window_client_itemdata;
    let mut c: *mut client = (*item).c;
    let mut session: *mut session = (*c).session;
    let mut s: *mut screen = (*ctx).s;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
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
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    let mut lines: u_int = 0;
    let mut at: u_int = 0;
    if session.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t != 0 {
        return;
    }
    if (*data).preview_is_info != 0 {
        window_client_draw_info(modedata, itemdata, ctx, sx, sy);
        return;
    }
    w = (*(*session).curw).window;
    wp = (*w).active;
    if (*data).hide_preview_this_pane != 0 && wp == (*data).wp {
        if !(*w).last_panes.tqh_first.is_null() {
            wp = (*w).last_panes.tqh_first;
        } else {
            wp = ::core::ptr::null_mut::<window_pane>();
        }
    }
    lines = status_line_size(c);
    if lines >= sy {
        lines = 0 as u_int;
    }
    if status_at_line(c) == 0 as ::core::ffi::c_int {
        at = lines;
    } else {
        at = 0 as u_int;
    }
    screen_write_cursormove(
        ctx,
        cx as ::core::ffi::c_int,
        cy.wrapping_add(at) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if !wp.is_null() {
        screen_write_preview(
            ctx,
            &raw mut (*wp).base,
            sx,
            sy.wrapping_sub(2 as u_int).wrapping_sub(lines),
        );
    }
    if at != 0 as u_int {
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(2 as u_int) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
    } else {
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(sy)
                .wrapping_sub(1 as u_int)
                .wrapping_sub(lines) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
    }
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    style_apply(
        &raw mut gc,
        (*w).options,
        b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    screen_write_hline(
        ctx,
        sx,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
        box_lines::BOX_LINES_DEFAULT,
        &raw mut gc,
    );
    if at != 0 as u_int {
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
    } else {
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(sy).wrapping_sub(lines) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
    }
    screen_write_fast_copy(
        ctx,
        &raw mut (*c).status.screen,
        0 as u_int,
        0 as u_int,
        sx,
        lines,
    );
}
unsafe extern "C" fn window_client_menu(
    mut modedata: *mut ::core::ffi::c_void,
    mut c: *mut client,
    mut key: key_code,
) {
    let mut data: *mut window_client_modedata = modedata as *mut window_client_modedata;
    let mut wp: *mut window_pane = (*data).wp;
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    wme = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).data != modedata {
        return;
    }
    window_client_key(
        wme,
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        key,
        ::core::ptr::null_mut::<mouse_event>(),
    );
}
unsafe extern "C" fn window_client_get_key(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut line: u_int,
) -> key_code {
    let mut data: *mut window_client_modedata = modedata as *mut window_client_modedata;
    let mut item: *mut window_client_itemdata = itemdata as *mut window_client_itemdata;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: key_code = 0;
    ft = format_create(
        (*(*item).c)
            .core_handle
            .expect("client missing core handle"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        (*item).c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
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
unsafe extern "C" fn window_client_sort(mut sort_crit: *mut sort_criteria) {
    (*sort_crit).order_seq = &raw mut window_client_order_seq as *mut sort_order;
    if (*sort_crit).order.0 == sort_order::SORT_END.0 {
        (*sort_crit).order = *(*sort_crit).order_seq.offset(0isize);
    }
}
static mut window_client_help_lines: [*const ::core::ffi::c_char; 10] = [
    b"#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle info view\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          z #[#{E:tree-mode-border-style},acs]x#[default] Suspend selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          Z #[#{E:tree-mode-border-style},acs]x#[default] Suspend tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter\0"
        .as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
unsafe extern "C" fn window_client_help(
    mut width: *mut u_int,
    mut item: *mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 0 as u_int;
    *item = b"client\0".as_ptr() as *const ::core::ffi::c_char;
    return &raw mut window_client_help_lines as *mut *const ::core::ffi::c_char;
}
unsafe extern "C" fn window_client_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    mut args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_client_modedata = ::core::ptr::null_mut::<window_client_modedata>();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    data = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_client_modedata>(),
    ) as *mut window_client_modedata;
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).wp = wp;
    (*data).hide_preview_this_pane =
        (!args.is_null() && args_has(args, 'h' as u_char) != 0) as ::core::ffi::c_int;
    (*data).preview_is_info =
        (!args.is_null() && args_has(args, 'i' as u_char) != 0) as ::core::ffi::c_int;
    if args.is_null() || args_has(args, 'F' as u_char) == 0 {
        (*data).format = xstrdup(WINDOW_CLIENT_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u_char));
    }
    if args.is_null() || args_has(args, 'K' as u_char) == 0 {
        (*data).key_format = xstrdup(WINDOW_CLIENT_DEFAULT_KEY_FORMAT.as_ptr());
    } else {
        (*data).key_format = xstrdup(args_get(args, 'K' as u_char));
    }
    if args.is_null() || args_count(args) == 0 as u_int {
        (*data).command = xstrdup(WINDOW_CLIENT_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u_int));
    }
    (*data).data = mode_tree_start(
        wp,
        args,
        Some(
            window_client_build
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut sort_criteria,
                    *mut uint64_t,
                    *const ::core::ffi::c_char,
                ) -> (),
        ),
        Some(
            window_client_draw
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut screen_write_ctx,
                    u_int,
                    u_int,
                ) -> (),
        ),
        None,
        Some(
            window_client_menu
                as unsafe extern "C" fn(*mut ::core::ffi::c_void, *mut client, key_code) -> (),
        ),
        None,
        Some(
            window_client_get_key
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    u_int,
                ) -> key_code,
        ),
        None,
        Some(window_client_sort as unsafe extern "C" fn(*mut sort_criteria) -> ()),
        Some(
            window_client_help
                as unsafe extern "C" fn(
                    *mut u_int,
                    *mut *const ::core::ffi::c_char,
                ) -> *mut *const ::core::ffi::c_char,
        ),
        data as *mut ::core::ffi::c_void,
        &raw const window_client_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    if (*data).preview_is_info != 0 {
        mode_tree_view_name(
            (*data).data,
            b"info\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        mode_tree_view_name(
            (*data).data,
            b"preview\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    return s;
}
unsafe extern "C" fn window_client_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_client_modedata = (*wme).data as *mut window_client_modedata;
    let mut i: u_int = 0;
    if data.is_null() {
        return;
    }
    mode_tree_free((*data).data);
    i = 0 as u_int;
    while i < (*data).item_size {
        window_client_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).format as *mut ::core::ffi::c_void);
    free((*data).key_format as *mut ::core::ffi::c_void);
    free((*data).command as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_client_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_client_modedata = (*wme).data as *mut window_client_modedata;
    mode_tree_resize((*data).data, sx, sy);
}
unsafe extern "C" fn window_client_update(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_client_modedata = (*wme).data as *mut window_client_modedata;
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*(*data).wp).flags |= PANE_REDRAW;
}
unsafe extern "C" fn window_client_do_detach(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    _c: *mut client,
    mut key: key_code,
) {
    let mut data: *mut window_client_modedata = modedata as *mut window_client_modedata;
    let mut item: *mut window_client_itemdata = itemdata as *mut window_client_itemdata;
    if item == mode_tree_get_current((*data).data) as *mut window_client_itemdata {
        mode_tree_down((*data).data, 0 as ::core::ffi::c_int);
    }
    if key == 'd' as key_code || key == 'D' as key_code {
        server_client_detach((*item).c, msgtype::MSG_DETACH);
    } else if key == 'x' as key_code || key == 'X' as key_code {
        server_client_detach((*item).c, msgtype::MSG_DETACHKILL);
    } else if key == 'z' as key_code || key == 'Z' as key_code {
        server_client_suspend((*item).c);
    }
}
unsafe extern "C" fn window_client_key(
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    mut m: *mut mouse_event,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_client_modedata = (*wme).data as *mut window_client_modedata;
    let mut mtd: *mut mode_tree_data = (*data).data;
    let mut item: *mut window_client_itemdata = ::core::ptr::null_mut::<window_client_itemdata>();
    let mut finished: ::core::ffi::c_int = 0;
    finished = mode_tree_key(
        mtd,
        c,
        &raw mut key,
        m,
        ::core::ptr::null_mut::<u_int>(),
        ::core::ptr::null_mut::<u_int>(),
    );
    match key {
        100 | 120 | 122 => {
            item = mode_tree_get_current(mtd) as *mut window_client_itemdata;
            window_client_do_detach(
                data as *mut ::core::ffi::c_void,
                item as *mut ::core::ffi::c_void,
                c,
                key,
            );
            mode_tree_build(mtd);
        }
        68 | 88 | 90 => {
            mode_tree_each_tagged(
                mtd,
                Some(
                    window_client_do_detach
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
        105 => {
            (*data).preview_is_info = ((*data).preview_is_info == 0) as ::core::ffi::c_int;
            if (*data).preview_is_info != 0 {
                mode_tree_view_name(mtd, b"info\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                mode_tree_view_name(mtd, b"preview\0".as_ptr() as *const ::core::ffi::c_char);
            }
            mode_tree_build(mtd);
        }
        13 => {
            item = mode_tree_get_current(mtd) as *mut window_client_itemdata;
            mode_tree_run_command(
                c,
                ::core::ptr::null_mut::<cmd_find_state>(),
                (*data).command,
                (*item).ttyname,
            );
            finished = 1 as ::core::ffi::c_int;
        }
        _ => {}
    }
    if finished != 0 || server_client_how_many() == 0 as u_int {
        window_pane_reset_mode(wp);
    } else {
        mode_tree_draw(mtd);
        (*wp).flags |= PANE_REDRAW;
    };
}

pub use crate::app::server_client::client;
use crate::app::server_client::{
    server_client_detach, server_client_how_many, server_client_suspend, server_client_unref,
};
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_string};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::format::draw::format_draw;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_create_defaults, format_defaults, format_expand, format_free,
    format_single, format_true,
};
pub use crate::mux::session::session;
use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_mode_state, window_pane_last_first, window_pane_reset_mode,
};
pub use crate::mux::window::{window, window_mode_entry, window_pane, winlink};
pub use crate::process::proc::msgtype;
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cursormove, screen_write_fast_copy, screen_write_hline, screen_write_preview_rows,
    screen_write_vline,
};
use crate::terminal::style::style_apply;
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::tty_term::TermFlags;
pub use crate::ui::menu::{box_lines, menu_item};
use crate::ui::mode_tree::{
    TreeItem, TreeMode, mode_tree_add, mode_tree_build, mode_tree_down, mode_tree_draw, mode_tree_each_tagged,
    mode_tree_free, mode_tree_get_current, mode_tree_key, mode_tree_resize, mode_tree_run_command,
    mode_tree_start, mode_tree_view_name, mode_tree_zoom, unsafe_tree_callbacks,
};
use crate::ui::sort::sort_get_clients;
pub use crate::ui::sort::{sort_criteria, sort_order};
use crate::ui::status::{status_at_line, status_line_size};
use std::{mem, ptr};

pub use crate::ui::mode_tree::mode_tree_data;

use crate::platform::xmalloc::{xcalloc, xreallocarray, xstrdup};

pub use crate::config::key_string::Key;
use crate::config::key_string::parse_key;
use crate::platform::libc_bindings::{free, memcpy};
pub struct window_client_modedata {
    pub wp: *mut window_pane,
    pub data: *mut mode_tree_data,
    pub format: *mut ::core::ffi::c_char,
    pub key_format: *mut ::core::ffi::c_char,
    pub command: *mut ::core::ffi::c_char,
    pub hide_preview_this_pane: i32,
    pub preview_is_info: i32,
    pub item_list: *mut *mut window_client_itemdata,
    pub item_size: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_client_itemdata {
    pub c: *mut client,
    pub ttyname: *mut ::core::ffi::c_char,
}
pub const CLIENT_EXIT: i32 = 0x4 as i32;
pub const CLIENT_SUSPENDED: i32 = 0x40 as i32;
pub const CLIENT_DEAD: i32 = 0x200 as i32;
pub const CLIENT_UNATTACHEDFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const WINDOW_CLIENT_DEFAULT_COMMAND: [::core::ffi::c_char; 22] =
    unsafe { mem::transmute::<[u8; 22], [::core::ffi::c_char; 22]>(*b"detach-client -t '%%'\0") };
pub const WINDOW_CLIENT_DEFAULT_FORMAT: [::core::ffi::c_char; 78] = unsafe {
    mem::transmute::<[u8; 78], [::core::ffi::c_char; 78]>(
        *b"#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}\0",
    )
};
pub const WINDOW_CLIENT_DEFAULT_KEY_FORMAT: [::core::ffi::c_char; 83] = unsafe {
    mem::transmute::<[u8; 83], [::core::ffi::c_char; 83]>(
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
        key: Key::from_char('d'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Detach Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('D'),
        command: ptr::null(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    menu_item {
        name: b"Tag\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('t'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Tag All\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\u{14}'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Tag None\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('T'),
        command: ptr::null(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    menu_item {
        name: b"Cancel\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('q'),
        command: ptr::null(),
    },
    menu_item {
        name: ptr::null(),
        key: Key::NONE,
        command: ptr::null(),
    },
];
pub static window_client_mode: WindowModeDescriptor = WindowModeDescriptor::native(
    c"client-mode",
    Some(c"#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}"),
    0,
    window_client_init,
);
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
    let mut item: *mut window_client_itemdata = ptr::null_mut();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size as usize + 1,
        size_of::<*mut window_client_itemdata>(),
    ) as *mut *mut window_client_itemdata;
    let c2rust_fresh0 = (*data).item_size;
    (*data).item_size += 1;
    let c2rust_lvalue_ptr = &raw mut *(*data)
        .item_list
        .offset(c2rust_fresh0 as isize);
    *c2rust_lvalue_ptr = xcalloc(1 as usize, size_of::<window_client_itemdata>()) as *mut window_client_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
}
unsafe extern "C" fn window_client_free_item(mut item: *mut window_client_itemdata) {
    server_client_unref((*item).c);
    free((*item).ttyname as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe fn window_client_build(
    data: *mut window_client_modedata,
    mut sort_crit: *mut sort_criteria,
    _tag: *mut u64,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut item: *mut window_client_itemdata = ptr::null_mut();
    let mut i: u32 = 0;
    let mut c: *mut client = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    i = 0 as u32;
    while i < (*data).item_size {
        window_client_free_item(
            *(*data)
                .item_list
                .offset(i as isize),
        );
        i += 1;
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ptr::null_mut();
    (*data).item_size = 0 as u32;
    for client in sort_get_clients(sort_crit) {
        if !((*client)
            .session
            .is_null()
            || (*client).flags & CLIENT_UNATTACHEDFLAGS as u64 != 0)
        {
            item = window_client_add_item(data);
            (*item).c = client;
            (*item).ttyname = xstrdup((*client).ttyname);
            (*client).references += 1;
        }
    }
    i = 0 as u32;
    while i < (*data).item_size {
        item = *(*data)
            .item_list
            .offset(i as isize);
        c = (*item).c;
        's_71: {
            if !filter.is_null() {
                cp = format_single(
                    (*c).core_handle
                        .expect("client missing core handle"),
                    ptr::null_mut(),
                    filter,
                    c,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
                if format_true(cp) == 0 {
                    free(cp as *mut ::core::ffi::c_void);
                    break 's_71;
                } else {
                    free(cp as *mut ::core::ffi::c_void);
                }
            }
            text = format_single(
                (*c).core_handle
                    .expect("client missing core handle"),
                ptr::null_mut(),
                (*data).format,
                c,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            mode_tree_add(
                (*data).data,
                ptr::null_mut(),
                TreeItem::Client(item),
                c.expose_provenance() as u64,
                (*c).name,
                text,
                -1 as i32,
            );
            free(text as *mut ::core::ffi::c_void);
        }
        i += 1;
    }
}
unsafe fn window_client_draw_info(
    item: *mut window_client_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut c: *mut client = (*item).c;
    let mut s: *mut Screen = (*ctx).screen;
    let window_pointer = {
        let listed_client = &*c;
        let session = &*listed_client.session;
        let current_winlink = &*session.current();
        current_winlink.window()
    };
    let window = &*window_pointer;
    let mut gc: Cell = Cell::default();
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut i: u32 = 0;
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    ft = format_create_defaults(
        (*c).core_handle
            .expect("client missing core handle"),
        ptr::null_mut(),
        c,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
    );
    let listed_client = &*c;
    let tty = &listed_client.tty;
    let terminal = &*tty.term;
    if terminal
        .flags
        .contains(TermFlags::INVALID_MS)
    {
        format_add(ft, b"clipboard_invalid\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(ft, b"clipboard_invalid\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    screen_write_cursormove(ctx, Some(cx), Some(cy), false);
    i = 0 as u32;
    while (i as usize) < size_of::<[*const ::core::ffi::c_char; 23]>() / size_of::<*const ::core::ffi::c_char>()
    {
        if i == sy {
            break;
        }
        expanded = format_expand(ft, window_client_info_lines[i as usize]);
        screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
        format_draw(ctx, &raw const grid_default_cell, sx, expanded, ptr::null_mut(), 0 as i32);
        free(expanded as *mut ::core::ffi::c_void);
        i += 1;
    }
    if sx > 14 as u32 && i < sy {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            size_of::<Cell>(),
        );
        style_apply(
            &raw mut gc,
            window.options,
            b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
            ptr::null_mut(),
        );
        screen_write_cursormove(ctx, Some(cx + 14), Some(cy + i), false);
        screen_write_vline(ctx, sy - i, 0 as i32, 0 as i32, &raw mut gc);
    }
    format_free(ft);
}
unsafe fn window_client_draw(
    data: *mut window_client_modedata,
    item: *mut window_client_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut c: *mut client = (*item).c;
    let mut session: *mut session = (*c).session;
    let mut s: *mut Screen = (*ctx).screen;
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut lines: u32 = 0;
    let mut at: u32 = 0;
    if session.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as u64 != 0 {
        return;
    }
    if (*data).preview_is_info != 0 {
        window_client_draw_info(item, ctx, sx, sy);
        return;
    }
    let attached_session = &*session;
    let current_winlink = &*attached_session.current();
    w = current_winlink.window();
    let window = &*w;
    wp = window.active();
    if (*data).hide_preview_this_pane != 0 && wp == (*data).wp {
        wp = window_pane_last_first(w);
    }
    lines = status_line_size(c);
    if lines >= sy {
        lines = 0 as u32;
    }
    if status_at_line(c) == 0 as i32 {
        at = lines;
    } else {
        at = 0 as u32;
    }
    screen_write_cursormove(ctx, Some(cx), Some(cy + at), false);
    if !wp.is_null() {
        let preview_rows = sy.checked_sub(2 + lines);
        screen_write_preview_rows(ctx, &raw mut (*wp).base, sx, preview_rows);
    }
    if at != 0 as u32 {
        screen_write_cursormove(ctx, Some(cx), Some(cy + 2), false);
    } else {
        screen_write_cursormove(ctx, Some(cx), Some(cy + sy - 1 - lines), false);
    }
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(
        &raw mut gc,
        window.options,
        b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    screen_write_hline(ctx, sx, 0 as i32, 0 as i32, box_lines::BOX_LINES_DEFAULT, &raw mut gc);
    if at != 0 as u32 {
        screen_write_cursormove(ctx, Some(cx), Some(cy), false);
    } else {
        screen_write_cursormove(ctx, Some(cx), Some(cy + sy - lines), false);
    }
    screen_write_fast_copy(
        ctx,
        &raw mut (*c)
            .status
            .screen,
        0 as u32,
        0 as u32,
        sx,
        lines,
    );
}
unsafe fn window_client_menu(data: *mut window_client_modedata, mut c: *mut client, mut key: Key) {
    let mut wp: *mut window_pane = (*data).wp;
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    wme = (*wp).current_mode();
    if wme.is_null()
        || !ptr::eq((*wme).mode, &window_client_mode)
        || window_mode_state::<window_client_modedata>(wme) != data
    {
        return;
    }
    window_client_key(data, wme, c, ptr::null_mut(), ptr::null_mut(), key, ptr::null_mut());
}
unsafe fn window_client_get_key(
    data: *mut window_client_modedata,
    item: *mut window_client_itemdata,
    mut line: u32,
) -> Key {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut key = Key::default();
    let item = &*item;
    let client = &*item.c;
    ft = format_create(
        client
            .core_handle
            .expect("client missing core handle"),
        ptr::null_mut(),
        ptr::null_mut(),
        FORMAT_NONE,
        0 as i32,
    );
    format_defaults(ft, item.c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    format_add(ft, b"line\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{line}"));
    expanded = format_expand(ft, (*data).key_format);
    key = parse_key(::core::ffi::CStr::from_ptr(expanded).to_bytes()).unwrap_or(Key::UNKNOWN);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return key;
}
static mut window_client_help_lines: [*const ::core::ffi::c_char; 10] = [
    b"#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle info view\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          z #[#{E:tree-mode-border-style},acs]x#[default] Suspend selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          Z #[#{E:tree-mode-border-style},acs]x#[default] Suspend tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter\0".as_ptr()
        as *const ::core::ffi::c_char,
    ptr::null(),
];
unsafe fn window_client_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    _fs: *const cmd_find_state,
    mut args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut s: *mut Screen = ptr::null_mut();
    let mut state = Box::new(window_client_modedata {
        wp,
        data: ptr::null_mut(),
        format: ptr::null_mut(),
        key_format: ptr::null_mut(),
        command: ptr::null_mut(),
        hide_preview_this_pane: 0,
        preview_is_info: 0,
        item_list: ptr::null_mut(),
        item_size: 0,
    });
    let data = &raw mut *state;
    (*data).hide_preview_this_pane = (!args.is_null() && args_has(args, 'h' as u8) != 0) as i32;
    (*data).preview_is_info = (!args.is_null() && args_has(args, 'i' as u8) != 0) as i32;
    if args.is_null() || args_has(args, 'F' as u8) == 0 {
        (*data).format = xstrdup(WINDOW_CLIENT_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u8));
    }
    if args.is_null() || args_has(args, 'K' as u8) == 0 {
        (*data).key_format = xstrdup(WINDOW_CLIENT_DEFAULT_KEY_FORMAT.as_ptr());
    } else {
        (*data).key_format = xstrdup(args_get(args, 'K' as u8));
    }
    if args.is_null() || args_count(args) == 0 as u32 {
        (*data).command = xstrdup(WINDOW_CLIENT_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u32));
    }
    // Format expansion during the initial draw can dispatch into this mode.
    (*wme).state = Some(state);
    (*data).data = mode_tree_start(
        wp,
        args,
        data as *mut dyn TreeMode,
        &raw const window_client_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    if (*data).preview_is_info != 0 {
        mode_tree_view_name((*data).data, b"info\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        mode_tree_view_name((*data).data, b"preview\0".as_ptr() as *const ::core::ffi::c_char);
    }
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (
        (*wme)
            .state
            .take()
            .expect("initialized client state"),
        s,
    )
}
unsafe_tree_callbacks! { window_client_modedata {
    safe fn has_preview(&self) -> bool {
        true
    }

    fn build(&mut self, sort: *mut sort_criteria, tag: *mut u64, filter: *const i8) {
        window_client_build(self, sort, tag, filter);
    }

    fn draw(&mut self, item: TreeItem, writer: *mut ScreenWriter, width: u32, height: u32) {
        window_client_draw(self, item.client(), writer, width, height);
    }

    fn menu(&mut self, client: *mut client, key: Key) {
        window_client_menu(self, client, key);
    }

    fn key(&mut self, item: TreeItem, line: u32) -> Option<Key> {
        Some(window_client_get_key(self, item.client(), line))
    }

    fn sort(&mut self, sort: *mut sort_criteria) {
        (*sort).order_seq = &raw mut window_client_order_seq as *mut sort_order;
        if (*sort).order == sort_order::SORT_END {
            (*sort).order = *(*sort).order_seq;
        }
    }

    fn help(&mut self, width: *mut u32, item: *mut *const i8) -> Option<*mut *const i8> {
        *width = 0;
        *item = c"client".as_ptr();
        Some((&raw mut window_client_help_lines).cast())
    }
} }
impl WindowMode for window_client_modedata {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, _entry: *mut window_mode_entry) {
        mode_tree_free(self.data);
        for i in 0..self.item_size {
            window_client_free_item(
                *self
                    .item_list
                    .add(i as usize),
            );
        }
        free(
            self.item_list
                .cast(),
        );
        free(
            self.format
                .cast(),
        );
        free(
            self.key_format
                .cast(),
        );
        free(
            self.command
                .cast(),
        );
    }

    unsafe fn resize(&mut self, _entry: *mut window_mode_entry, sx: u32, sy: u32) {
        mode_tree_resize(self.data, sx, sy);
    }

    unsafe fn update(&mut self, _entry: *mut window_mode_entry) {
        mode_tree_build(self.data);
        mode_tree_draw(self.data);
        (*self.wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }

    unsafe fn key(
        &mut self,
        entry: *mut window_mode_entry,
        client: *mut client,
        _session: *mut session,
        _winlink: *mut winlink,
        key: Key,
        mouse: *mut MouseEvent,
    ) {
        window_client_key(self, entry, client, _session, _winlink, key, mouse);
    }
}

unsafe fn window_client_key(
    data: *mut window_client_modedata,
    wme: *mut window_mode_entry,
    c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: Key,
    m: *mut MouseEvent,
) {
    let wp = (*wme).wp;
    let mtd = (*data).data;
    let mut item: *mut window_client_itemdata = ptr::null_mut();
    let mut finished = mode_tree_key(mtd, c, &raw mut key, m, ptr::null_mut(), ptr::null_mut());
    match u64::from(key) {
        100 | 120 | 122 => {
            item = mode_tree_get_current(mtd).client();
            window_client_do_detach(data, item, c, key);
            mode_tree_build(mtd);
        }
        68 | 88 | 90 => {
            mode_tree_each_tagged(
                mtd,
                |item, client, key| window_client_do_detach(data, item.client(), client, key),
                c,
                key,
                0,
            );
            mode_tree_build(mtd);
        }
        105 => {
            (*data).preview_is_info = ((*data).preview_is_info == 0) as i32;
            if (*data).preview_is_info != 0 {
                mode_tree_view_name(mtd, c"info".as_ptr());
            } else {
                mode_tree_view_name(mtd, c"preview".as_ptr());
            }
            mode_tree_build(mtd);
        }
        13 => {
            item = mode_tree_get_current(mtd).client();
            mode_tree_run_command(c, ptr::null_mut(), (*data).command, (*item).ttyname);
            finished = 1;
        }
        _ => {}
    }
    if finished != 0 || server_client_how_many() == 0 {
        window_pane_reset_mode(wp);
    } else {
        mode_tree_draw(mtd);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
}
unsafe fn window_client_do_detach(
    data: *mut window_client_modedata,
    item: *mut window_client_itemdata,
    _c: *mut client,
    mut key: Key,
) {
    if item == mode_tree_get_current((*data).data).client() {
        mode_tree_down((*data).data, 0 as i32);
    }
    if key == Key::from_char('d') || key == Key::from_char('D') {
        server_client_detach((*item).c, msgtype::MSG_DETACH);
    } else if key == Key::from_char('x') || key == Key::from_char('X') {
        server_client_detach((*item).c, msgtype::MSG_DETACHKILL);
    } else if key == Key::from_char('z') || key == Key::from_char('Z') {
        server_client_suspend((*item).c);
    }
}

pub use crate::app::paste::paste_buffer;
use crate::app::paste::{
    paste_buffer_data, paste_buffer_name, paste_buffer_order, paste_free, paste_get_name, paste_is_empty,
    paste_replace,
};
pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_string};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{cmd_find_copy_state, cmd_find_valid_state};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_defaults, format_defaults_paste_buffer, format_expand, format_free,
    format_true,
};
use crate::mux::PaneId;
pub use crate::mux::session::session;
pub use crate::mux::spawn::spawn_editor_state;
use crate::mux::spawn::{spawn_cancel_editor, spawn_editor, spawn_get_editor_pid};
use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_mode_state, window_pane_find_by_id, window_pane_reset_mode,
};
pub use crate::mux::window::{window_mode_entry, window_pane, winlink};
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_cursormove, screen_write_nputs,
};
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::utf8::utf8_strvis;
use crate::ui::menu::box_lines;
pub use crate::ui::menu::menu_item;
use crate::ui::mode_tree::{
    TreeItem, TreeMode, mode_tree_add, mode_tree_build, mode_tree_down, mode_tree_draw, mode_tree_each_tagged,
    mode_tree_free, mode_tree_get_current, mode_tree_key, mode_tree_resize, mode_tree_run_command,
    mode_tree_start, mode_tree_up, mode_tree_zoom, unsafe_tree_callbacks,
};
use crate::ui::sort::sort_get_buffers;
pub use crate::ui::sort::{sort_criteria, sort_order};
use std::{mem, ptr};

pub use crate::ui::mode_tree::mode_tree_data;

use crate::platform::xmalloc::{xcalloc, xreallocarray, xsnprintf, xstrdup};

pub use crate::config::key_string::Key;
use crate::config::key_string::parse_key;
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strlen, strstr, tolower};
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
    pub item_size: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_buffer_itemdata {
    pub name: *const ::core::ffi::c_char,
    pub order: u32,
    pub size: usize,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_buffer_editdata {
    pub wp_id: u32,
    pub name: *mut ::core::ffi::c_char,
    pub pb: *mut paste_buffer,
    pub editor: *mut spawn_editor_state,
}
pub type spawn_finish_edit_cb =
    Option<unsafe extern "C" fn(*mut ::core::ffi::c_char, usize, *mut ::core::ffi::c_void) -> ()>;
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_OCTAL, VIS_TAB};
pub const FORMAT_NONE: i32 = 0 as i32;
pub const WINDOW_BUFFER_DEFAULT_COMMAND: [::core::ffi::c_char; 24] =
    unsafe { mem::transmute::<[u8; 24], [::core::ffi::c_char; 24]>(*b"paste-buffer -p -b '%%'\0") };
pub const WINDOW_BUFFER_DEFAULT_FORMAT: [::core::ffi::c_char; 40] = unsafe {
    mem::transmute::<[u8; 40], [::core::ffi::c_char; 40]>(*b"#{t/p:buffer_created}: #{buffer_sample}\0")
};
pub const WINDOW_BUFFER_DEFAULT_KEY_FORMAT: [::core::ffi::c_char; 83] = unsafe {
    mem::transmute::<[u8; 83], [::core::ffi::c_char; 83]>(
        *b"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}\0",
    )
};
static mut window_buffer_menu_items: [menu_item; 12] = [
    menu_item {
        name: b"Paste\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('p'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Paste Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('P'),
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
        name: b"Delete\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('d'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Delete Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('D'),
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
pub static window_buffer_mode: WindowModeDescriptor = WindowModeDescriptor::native(
    c"buffer-mode",
    Some(c"#{t/p:buffer_created}: #{buffer_sample}"),
    0,
    window_buffer_init,
);
static mut window_buffer_order_seq: [sort_order; 4] =
    [sort_order::SORT_CREATION, sort_order::SORT_NAME, sort_order::SORT_SIZE, sort_order::SORT_END];
unsafe extern "C" fn window_buffer_add_item(
    mut data: *mut window_buffer_modedata,
) -> *mut window_buffer_itemdata {
    let mut item: *mut window_buffer_itemdata = ptr::null_mut();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size as usize + 1,
        size_of::<*mut window_buffer_itemdata>(),
    ) as *mut *mut window_buffer_itemdata;
    let c2rust_fresh0 = (*data).item_size;
    (*data).item_size += 1;
    let c2rust_lvalue_ptr = &raw mut *(*data)
        .item_list
        .offset(c2rust_fresh0 as isize);
    *c2rust_lvalue_ptr = xcalloc(1 as usize, size_of::<window_buffer_itemdata>()) as *mut window_buffer_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
}
unsafe extern "C" fn window_buffer_free_item(mut item: *mut window_buffer_itemdata) {
    free((*item).name as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe fn window_buffer_build(
    data: *mut window_buffer_modedata,
    mut sort_crit: *mut sort_criteria,
    _tag: *mut u64,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut item: *mut window_buffer_itemdata = ptr::null_mut();
    let mut i: u32 = 0;
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    i = 0 as u32;
    while i < (*data).item_size {
        window_buffer_free_item(
            *(*data)
                .item_list
                .offset(i as isize),
        );
        i += 1;
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ptr::null_mut();
    (*data).item_size = 0 as u32;
    for buffer in sort_get_buffers(sort_crit) {
        item = window_buffer_add_item(data);
        (*item).name = xstrdup(paste_buffer_name(buffer));
        paste_buffer_data(buffer, &raw mut (*item).size);
        (*item).order = paste_buffer_order(buffer);
    }
    // SAFETY: the mode data outlives its callbacks and only mode init writes its target.
    let target = &(*data).fs;
    if cmd_find_valid_state(target) != 0 {
        s = target.session();
        wl = target.winlink();
        wp = target.pane();
    }
    i = 0 as u32;
    while i < (*data).item_size {
        item = *(*data)
            .item_list
            .offset(i as isize);
        pb = paste_get_name((*item).name);
        's_93: {
            if !pb.is_null() {
                let pane = &*(*data).wp;
                ft = format_create(
                    pane.model
                        .expect("buffer mode pane has no core owner"),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    FORMAT_NONE,
                    0 as i32,
                );
                format_defaults(ft, ptr::null_mut(), s, wl, wp);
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
                    ptr::null_mut(),
                    TreeItem::Buffer(item),
                    (*item).order as u64,
                    (*item).name,
                    text,
                    -1 as i32,
                );
                free(text as *mut ::core::ffi::c_void);
                format_free(ft);
            }
        }
        i += 1;
    }
}
unsafe fn window_buffer_draw(
    item: *mut window_buffer_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut pdata: *const ::core::ffi::c_char = ptr::null();
    let mut start: *const ::core::ffi::c_char = ptr::null();
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut psize: usize = 0;
    let mut i: u32 = 0;
    let writer = &*ctx;
    let screen = &*writer.screen;
    let mut cx: u32 = screen.cursor_x;
    let mut cy: u32 = screen.cursor_y;
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return;
    }
    end = paste_buffer_data(pb, &raw mut psize);
    pdata = end;
    i = 0 as u32;
    while i < sy {
        start = end;
        while end != pdata.offset(psize as isize) && *end as i32 != '\n' as i32 {
            end = end.offset(1);
        }
        buf = xreallocarray(
            buf as *mut ::core::ffi::c_void,
            4 as usize,
            (end.offset_from(start) + 1isize) as usize,
        ) as *mut ::core::ffi::c_char;
        utf8_strvis(buf, start, end.offset_from(start) as usize, VIS_OCTAL | VIS_CSTYLE | VIS_TAB);
        if *buf as i32 != '\0' as i32 {
            screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
            screen_write_nputs(ctx, sx as isize, &raw const grid_default_cell, |out| out.c_str(buf));
        }
        if end == pdata.offset(psize as isize) {
            break;
        }
        end = end.offset(1);
        i += 1;
    }
    free(buf as *mut ::core::ffi::c_void);
}
unsafe fn window_buffer_find(
    data: *const u8,
    mut datalen: usize,
    find: *const u8,
    mut findlen: usize,
    mut icase: i32,
) -> i32 {
    let mut udata: *const u8 = data;
    let mut ufind: *const u8 = find;
    let mut i: usize = 0;
    let mut j: usize = 0;
    if findlen == 0 as usize || datalen < findlen {
        return 0 as i32;
    }
    i = 0 as usize;
    while i <= datalen - findlen {
        j = 0 as usize;
        while j < findlen {
            if icase == 0 && *udata.offset((i + j) as isize) as i32 != *ufind.offset(j as isize) as i32 {
                break;
            }
            if icase != 0
                && tolower(*udata.offset((i + j) as isize) as i32) != tolower(*ufind.offset(j as isize) as i32)
            {
                break;
            }
            j += 1;
        }
        if j == findlen {
            return 1 as i32;
        }
        i += 1;
    }
    return 0 as i32;
}
unsafe fn window_buffer_search(
    item: *mut window_buffer_itemdata,
    mut ss: *const ::core::ffi::c_char,
    mut icase: i32,
) -> i32 {
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut bufdata: *const ::core::ffi::c_char = ptr::null();
    let mut bufsize: usize = 0;
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return 0 as i32;
    }
    if icase != 0 {
        if !strcasestr((*item).name, ss).is_null() {
            return 1 as i32;
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        return window_buffer_find(bufdata.cast(), bufsize, ss.cast(), strlen(ss), icase);
    } else {
        if !(strstr((*item).name, ss) as *const ::core::ffi::c_char).is_null() {
            return 1 as i32;
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        return window_buffer_find(bufdata.cast(), bufsize, ss.cast(), strlen(ss), icase);
    };
}
unsafe fn window_buffer_menu(data: *mut window_buffer_modedata, mut c: *mut client, mut key: Key) {
    let mut wp: *mut window_pane = (*data).wp;
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    wme = (*wp).current_mode();
    if wme.is_null()
        || !ptr::eq((*wme).mode, &window_buffer_mode)
        || window_mode_state::<window_buffer_modedata>(wme) != data
    {
        return;
    }
    window_buffer_key(data, wme, c, ptr::null_mut(), ptr::null_mut(), key, ptr::null_mut());
}
unsafe fn window_buffer_get_key(
    data: *mut window_buffer_modedata,
    item: *mut window_buffer_itemdata,
    mut line: u32,
) -> Key {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut key = Key::default();
    // SAFETY: the mode data outlives its callbacks and only mode init writes its target.
    let target = &(*data).fs;
    if cmd_find_valid_state(target) != 0 {
        s = target.session();
        wl = target.winlink();
        wp = target.pane();
    }
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return Key::NONE;
    }
    let pane = &*(*data).wp;
    ft = format_create(
        pane.model
            .expect("buffer mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        FORMAT_NONE,
        0 as i32,
    );
    format_defaults(ft, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    format_defaults(ft, ptr::null_mut(), s, wl, wp);
    format_defaults_paste_buffer(ft, pb);
    format_add(ft, b"line\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{line}"));
    expanded = format_expand(ft, (*data).key_format);
    key = parse_key(::core::ffi::CStr::from_ptr(expanded).to_bytes()).unwrap_or(Key::UNKNOWN);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return key;
}
unsafe extern "C" fn window_buffer_sort(mut sort_crit: *mut sort_criteria) {
    (*sort_crit).order_seq = &raw mut window_buffer_order_seq as *mut sort_order;
    if (*sort_crit)
        .order
        .0
        == sort_order::SORT_END.0
    {
        (*sort_crit).order = *(*sort_crit)
            .order_seq
            .offset(0isize);
    }
}
static mut window_buffer_help_lines: [*const ::core::ffi::c_char; 8] = [
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          p #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          P #[#{E:tree-mode-border-style},acs]x#[default] Paste tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Delete selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Delete tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 in editor\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter\0".as_ptr()
        as *const ::core::ffi::c_char,
    ptr::null(),
];
unsafe extern "C" fn window_buffer_help(
    mut width: *mut u32,
    mut item: *mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 0 as u32;
    *item = b"buffer\0".as_ptr() as *const ::core::ffi::c_char;
    return &raw mut window_buffer_help_lines as *mut *const ::core::ffi::c_char;
}
unsafe fn window_buffer_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *const cmd_find_state,
    mut args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut s: *mut Screen = ptr::null_mut();
    // SAFETY: choose-buffer always opens this mode with its command's target.
    let target = &*fs;
    let mut state = Box::new(window_buffer_modedata {
        wp,
        fs: cmd_find_state::default(),
        data: ptr::null_mut(),
        editor: ptr::null_mut(),
        edit: ptr::null_mut(),
        command: ptr::null_mut(),
        format: ptr::null_mut(),
        key_format: ptr::null_mut(),
        item_list: ptr::null_mut(),
        item_size: 0,
    });
    let data = &raw mut *state;
    cmd_find_copy_state(&mut (*data).fs, target);
    if args.is_null() || args_has(args, 'F' as u8) == 0 {
        (*data).format = xstrdup(WINDOW_BUFFER_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u8));
    }
    if args.is_null() || args_has(args, 'K' as u8) == 0 {
        (*data).key_format = xstrdup(WINDOW_BUFFER_DEFAULT_KEY_FORMAT.as_ptr());
    } else {
        (*data).key_format = xstrdup(args_get(args, 'K' as u8));
    }
    if args.is_null() || args_count(args) == 0 as u32 {
        (*data).command = xstrdup(WINDOW_BUFFER_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u32));
    }
    // Format expansion during the initial draw can dispatch into this mode.
    (*wme).state = Some(state);
    (*data).data = mode_tree_start(
        wp,
        args,
        data as *mut dyn TreeMode,
        &raw const window_buffer_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (
        (*wme)
            .state
            .take()
            .expect("initialized buffer state"),
        s,
    )
}
unsafe_tree_callbacks! { window_buffer_modedata {
    safe fn has_preview(&self) -> bool {
        true
    }

    fn build(&mut self, sort: *mut sort_criteria, tag: *mut u64, filter: *const i8) {
        window_buffer_build(self, sort, tag, filter);
    }

    fn draw(&mut self, item: TreeItem, writer: *mut ScreenWriter, width: u32, height: u32) {
        window_buffer_draw(item.buffer(), writer, width, height);
    }

    fn search(&mut self, item: TreeItem, text: *const i8, icase: i32) -> Option<i32> {
        Some(window_buffer_search(item.buffer(), text, icase))
    }

    fn menu(&mut self, client: *mut client, key: Key) {
        window_buffer_menu(self, client, key);
    }

    fn key(&mut self, item: TreeItem, line: u32) -> Option<Key> {
        Some(window_buffer_get_key(self, item.buffer(), line))
    }

    fn sort(&mut self, sort: *mut sort_criteria) {
        window_buffer_sort(sort);
    }

    fn help(&mut self, width: *mut u32, item: *mut *const i8) -> Option<*mut *const i8> {
        Some(window_buffer_help(width, item))
    }
} }
impl WindowMode for window_buffer_modedata {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, _entry: *mut window_mode_entry) {
        if !self
            .editor
            .is_null()
        {
            spawn_cancel_editor(self.editor);
            window_buffer_finish_edit(self.edit);
        }
        mode_tree_free(self.data);
        for i in 0..self.item_size {
            window_buffer_free_item(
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
        window_buffer_draw_waiting(self);
        (*self.wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }

    unsafe fn key(
        &mut self,
        entry: *mut window_mode_entry,
        client: *mut client,
        session: *mut session,
        winlink: *mut winlink,
        key: Key,
        mouse: *mut MouseEvent,
    ) {
        window_buffer_key(self, entry, client, session, winlink, key, mouse);
    }
}
unsafe fn window_buffer_do_delete(
    data: *mut window_buffer_modedata,
    item: *mut window_buffer_itemdata,
    _c: *mut client,
    _key: Key,
) {
    let mut pb: *mut paste_buffer = ptr::null_mut();
    if item == mode_tree_get_current((*data).data).buffer() && mode_tree_down((*data).data, 0 as i32) == 0 {
        mode_tree_up((*data).data, 0 as i32);
    }
    pb = paste_get_name((*item).name);
    if !pb.is_null() {
        paste_free(pb);
    }
}
unsafe fn window_buffer_do_paste(
    data: *mut window_buffer_modedata,
    item: *mut window_buffer_itemdata,
    mut c: *mut client,
    _key: Key,
) {
    if !paste_get_name((*item).name).is_null() {
        mode_tree_run_command(c, ptr::null_mut(), (*data).command, (*item).name);
    }
}
unsafe extern "C" fn window_buffer_finish_edit(mut ed: *mut window_buffer_editdata) {
    free((*ed).name as *mut ::core::ffi::c_void);
    free(ed as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_buffer_draw_waiting(mut data: *mut window_buffer_modedata) {
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let pane = &*(*data).wp;
    let mut s: *mut Screen = pane.screen;
    let mut gc: Cell = Cell::default();
    let mut text: [::core::ffi::c_char; 128] = [0; 128];
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut box_w: u32 = 0;
    let mut box_h: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut text_x: u32 = 0;
    let mut textlen: usize = 0;
    let mut pid: i32 = 0;
    if (*data)
        .editor
        .is_null()
    {
        return;
    }
    let screen = &*s;
    let grid = &*screen.grid;
    sx = grid.width;
    sy = grid.height;
    if sx == 0 as u32 || sy == 0 as u32 {
        return;
    }
    pid = spawn_get_editor_pid((*data).editor);
    if pid == -1 as i32 {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR (PID %ld)\0".as_ptr() as *const ::core::ffi::c_char,
            i64::from(pid),
        );
    }
    textlen = strlen(&raw mut text as *mut ::core::ffi::c_char);
    box_w = (textlen + 4) as u32;
    box_h = 3;
    // A pane smaller than the waiting box draws nothing. C's centered subtraction is then in range.
    if sx < box_w || sy < box_h {
        return;
    }
    x = (sx - box_w) / 2;
    y = (sy - box_h) / 2;
    text_x = x + ((box_w as usize - textlen) / 2) as u32;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    ctx = ScreenWriter::start(s);
    screen_write_cursormove(&raw mut ctx, Some(x), Some(y), false);
    screen_write_box(&raw mut ctx, box_w, box_h, box_lines::BOX_LINES_DEFAULT, &raw mut gc, ptr::null());
    screen_write_cursormove(&raw mut ctx, Some(x + 1), Some(y + 1), false);
    screen_write_clearcharacter(&raw mut ctx, box_w - 2, gc.background);
    screen_write_cursormove(&raw mut ctx, Some(text_x), Some(y + 1), false);
    screen_write_nputs(&raw mut ctx, (box_w - 2) as isize, &raw mut gc, |out| {
        out.c_str(&raw const text as *const ::core::ffi::c_char)
    });
    ctx.finish();
}
unsafe extern "C" fn window_buffer_edit_close_cb(
    mut buf: *mut ::core::ffi::c_char,
    mut len: usize,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut ed: *mut window_buffer_editdata = arg as *mut window_buffer_editdata;
    let mut oldlen: usize = 0;
    let mut oldbuf: *const ::core::ffi::c_char = ptr::null();
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut data: *mut window_buffer_modedata = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    wp = window_pane_find_by_id(PaneId::new((*ed).wp_id));
    if !wp.is_null() {
        wme = (*wp).current_mode();
        if !wme.is_null() && ptr::eq((*wme).mode, &window_buffer_mode) {
            data = window_mode_state::<window_buffer_modedata>(wme);
            if ptr::addr_eq((*data).editor, (*ed).editor) {
                (*data).editor = ptr::null_mut();
                (*data).edit = ptr::null_mut();
            }
        }
    }
    if buf.is_null() || len == 0 as usize {
        window_buffer_finish_edit(ed);
        return;
    }
    pb = paste_get_name((*ed).name);
    if pb.is_null() || pb != (*ed).pb {
        window_buffer_finish_edit(ed);
        return;
    }
    oldbuf = paste_buffer_data(pb, &raw mut oldlen);
    if oldlen != 0 as usize
        && i32::from(*oldbuf.offset((oldlen - 1) as isize)) != i32::from(b'\n')
        && i32::from(*buf.offset((len - 1) as isize)) == i32::from(b'\n')
    {
        len -= 1;
    }
    if len != 0 as usize {
        paste_replace(pb, buf, len);
    }
    wp = window_pane_find_by_id(PaneId::new((*ed).wp_id));
    if !wp.is_null() {
        wme = (*wp).current_mode();
        if !wme.is_null() && ptr::eq((*wme).mode, &window_buffer_mode) {
            data = window_mode_state::<window_buffer_modedata>(wme);
            mode_tree_build((*data).data);
            mode_tree_draw((*data).data);
            window_buffer_draw_waiting(data);
        }
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
    window_buffer_finish_edit(ed);
}
unsafe extern "C" fn window_buffer_start_edit(
    mut data: *mut window_buffer_modedata,
    mut item: *mut window_buffer_itemdata,
    mut c: *mut client,
) {
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut buf: *const ::core::ffi::c_char = ptr::null();
    let mut len: usize = 0;
    let mut ed: *mut window_buffer_editdata = ptr::null_mut();
    if !(*data)
        .editor
        .is_null()
    {
        return;
    }
    pb = paste_get_name((*item).name);
    if pb.is_null() {
        return;
    }
    buf = paste_buffer_data(pb, &raw mut len);
    ed = xcalloc(1 as usize, size_of::<window_buffer_editdata>()) as *mut window_buffer_editdata;
    let pane = &*(*data).wp;
    (*ed).wp_id = pane
        .id
        .get();
    (*ed).name = xstrdup(paste_buffer_name(pb));
    (*ed).pb = pb;
    (*ed).editor = spawn_editor(
        c,
        buf,
        len,
        Some(
            window_buffer_edit_close_cb
                as unsafe extern "C" fn(*mut ::core::ffi::c_char, usize, *mut ::core::ffi::c_void) -> (),
        ),
        ed as *mut ::core::ffi::c_void,
    );
    if (*ed)
        .editor
        .is_null()
    {
        window_buffer_finish_edit(ed);
    } else {
        (*data).editor = (*ed).editor;
        (*data).edit = ed as *mut window_buffer_editdata;
    };
}
unsafe fn window_buffer_key(
    data: *mut window_buffer_modedata,
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: Key,
    mut m: *mut MouseEvent,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut mtd: *mut mode_tree_data = (*data).data;
    let mut item: *mut window_buffer_itemdata = ptr::null_mut();
    let mut finished: i32 = 0;
    if paste_is_empty() != 0 {
        finished = 1 as i32;
    } else if !(*data)
        .editor
        .is_null()
    {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = 1 as i32;
        } else {
            finished = 0 as i32;
        }
    } else {
        finished = mode_tree_key(mtd, c, &raw mut key, m, ptr::null_mut(), ptr::null_mut());
        match u64::from(key) {
            101 => {
                item = mode_tree_get_current(mtd).buffer();
                window_buffer_start_edit(data, item, c);
            }
            100 => {
                item = mode_tree_get_current(mtd).buffer();
                window_buffer_do_delete(data, item, c, key);
                mode_tree_build(mtd);
            }
            68 => {
                mode_tree_each_tagged(
                    mtd,
                    |item, client, key| window_buffer_do_delete(data, item.buffer(), client, key),
                    c,
                    key,
                    0,
                );
                mode_tree_build(mtd);
            }
            80 => {
                mode_tree_each_tagged(
                    mtd,
                    |item, client, key| window_buffer_do_paste(data, item.buffer(), client, key),
                    c,
                    key,
                    0,
                );
                finished = 1 as i32;
            }
            112 | 13 => {
                item = mode_tree_get_current(mtd).buffer();
                window_buffer_do_paste(data, item, c, key);
                finished = 1 as i32;
            }
            _ => {}
        }
    }
    if finished != 0 || paste_is_empty() != 0 {
        window_pane_reset_mode(wp);
    } else {
        mode_tree_draw(mtd);
        window_buffer_draw_waiting(data);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    };
}

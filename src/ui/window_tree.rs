use crate::app::server::{server_clear_marked, server_set_marked};
pub use crate::app::server_client::client;
use crate::app::server_fn::{
    server_destroy_session, server_kill_pane, server_kill_window, server_redraw_session_group,
    server_renumber_all,
};
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_string};
use crate::command::cmd::{CmdFlow, CmdResult};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_from_winlink_pane};
use crate::command::cmd_queue::cmdq_append;
use crate::command::cmd_queue::cmdq_get_callback1;
pub use crate::command::cmd_queue::cmdq_item;
use crate::config::options::{OptionStore, options_get_string};
use crate::format::draw::{format_draw, format_trim_left, format_width};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_defaults, format_expand, format_free, format_single, format_true,
};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::{
    session_destroy, session_find_by_id, session_group, session_group_contains, session_group_synchronize_from,
    session_set_current,
};

use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_count_panes, window_has_pane, window_mode_call, window_mode_state,
    window_pane_find_by_id, window_pane_index, window_pane_reset_mode, winlink_count, winlink_find_by_index,
    winlink_swap_windows, winlinks_first, winlinks_next,
};
pub use crate::mux::window::{window_mode_entry, window_pane, winlink};
use crate::mux::{PaneId, SessionId};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_cursormove, screen_write_hline,
    screen_write_preview, screen_write_putc, screen_write_puts, screen_write_vline,
};
use crate::terminal::style::style_apply;
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::menu::{box_lines, menu_item};
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
pub use crate::ui::sort::{sort_criteria, sort_order};
use crate::ui::sort::{
    sort_get_panes_window, sort_get_sessions, sort_get_winlinks_session, sort_would_window_tree_swap,
};
use std::{mem, ptr};

pub use crate::ui::mode_tree::mode_tree_data;

use crate::platform::osdep_linux::osdep_get_name;
use crate::platform::xmalloc::{xasprintf, xcalloc, xreallocarray, xstrdup};
pub use crate::ui::mode_tree::mode_tree_item;
use crate::ui::mode_tree::{
    TreeItem, TreeMode as TreeCallbacks, mode_tree_add, mode_tree_align, mode_tree_build,
    mode_tree_count_tagged, mode_tree_draw, mode_tree_each_tagged, mode_tree_expand, mode_tree_expand_current,
    mode_tree_free, mode_tree_get_current, mode_tree_key, mode_tree_remove, mode_tree_resize,
    mode_tree_run_command, mode_tree_set_current, mode_tree_set_prompt, mode_tree_start, mode_tree_view_name,
    mode_tree_zoom, unsafe_tree_callbacks,
};

pub use crate::config::key_string::Key;
use crate::config::key_string::parse_key;
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strstr, tolower};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_tree_modedata {
    pub wp: *mut window_pane,
    pub dead: i32,
    pub references: i32,
    pub data: *mut mode_tree_data,
    pub format: *mut ::core::ffi::c_char,
    pub key_format: *mut ::core::ffi::c_char,
    pub command: *mut ::core::ffi::c_char,
    pub squash_groups: i32,
    pub hide_preview_this_pane: i32,
    pub preview_is_info: i32,
    pub prompt_flags: i32,
    pub item_list: *mut *mut window_tree_itemdata,
    pub item_size: u32,
    pub entered: *const ::core::ffi::c_char,
    pub fs: cmd_find_state,
    pub r#type: window_tree_type,
    pub offset: i32,
    pub left: i32,
    pub right: i32,
    pub start: u32,
    pub end: u32,
    pub each: u32,
}
// Prompt and command callbacks may retain mode data after the entry is freed.
// Keep its C refcounted allocation separate from the Box owned by the entry.
struct TreeMode {
    data: ptr::NonNull<window_tree_modedata>,
}
impl TreeMode {
    fn refcounted_data(&self) -> *mut window_tree_modedata {
        self.data
            .as_ptr()
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_tree_type(pub u32);
impl window_tree_type {
    pub const WINDOW_TREE_NONE: Self = Self(0);
    pub const WINDOW_TREE_SESSION: Self = Self(1);
    pub const WINDOW_TREE_WINDOW: Self = Self(2);
    pub const WINDOW_TREE_PANE: Self = Self(3);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_tree_itemdata {
    pub r#type: window_tree_type,
    pub session: i32,
    pub winlink: i32,
    pub pane: i32,
}
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_ACCEPT: i32 = 0x20 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const FORMAT_PANE: u32 = 0x80000000 as u32;
pub const FORMAT_WINDOW: u32 = 0x40000000 as u32;
pub const WINDOW_TREE_DEFAULT_COMMAND: [::core::ffi::c_char; 23] =
    unsafe { mem::transmute::<[u8; 23], [::core::ffi::c_char; 23]>(*b"switch-client -Zt '%%'\0") };
pub const WINDOW_TREE_DEFAULT_FORMAT: [::core::ffi::c_char; 582] = unsafe {
    mem::transmute::<
        [u8; 582],
        [::core::ffi::c_char; 582],
    >(
        *b"#{?pane_format,#{?pane_marked,#[fg=thememagenta],}#{?pane_floating_flag,#[underscore],}#{pane_current_command}#[fg=themelightgrey]#{pane_flags}#{?#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}},: \"#{pane_title}\",},window_format,#{?window_marked_flag,#[fg=thememagenta],}#{window_name}#[fg=themelightgrey]#{window_flags}#{?#{&&:#{==:#{window_panes},1},#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}}},: \"#{pane_title}\",},#[fg=themelightgrey]#{session_windows} windows#{?session_grouped, (group #{session_group}: #{session_group_list}),}#{?session_attached, (attached),}}\0",
    )
};
pub const WINDOW_TREE_DEFAULT_KEY_FORMAT: [::core::ffi::c_char; 83] = unsafe {
    mem::transmute::<[u8; 83], [::core::ffi::c_char; 83]>(
        *b"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}\0",
    )
};
static mut window_tree_menu_items: [menu_item; 13] = [
    menu_item {
        name: b"Select\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\r'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Expand\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::RIGHT,
        command: ptr::null(),
    },
    menu_item {
        name: b"Mark\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('m'),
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
        name: b"Kill\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('x'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Kill Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('X'),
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
pub static window_tree_mode: WindowModeDescriptor = WindowModeDescriptor::native(
    c"tree-mode",
    Some(unsafe { ::core::ffi::CStr::from_ptr(WINDOW_TREE_DEFAULT_FORMAT.as_ptr()) }),
    0,
    window_tree_init,
);
static mut window_tree_order_seq: [sort_order; 5] = [
    sort_order::SORT_INDEX,
    sort_order::SORT_NAME,
    sort_order::SORT_ACTIVITY,
    sort_order::SORT_Z,
    sort_order::SORT_END,
];
static mut window_tree_pane_info_lines: [*const ::core::ffi::c_char; 8] = [
    b"#[fg=themelightgrey]Pane          #[#{E:tree-mode-border-style},acs]x#[default] #{pane_index} #[fg=themelightgrey](#{pane_id})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Title         #[#{E:tree-mode-border-style},acs]x#[default] #{pane_title}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Command       #[#{E:tree-mode-border-style},acs]x#[default] #{pane_current_command} #[fg=themelightgrey](PID #{pane_pid})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Path          #[#{E:tree-mode-border-style},acs]x#[default] #{pane_current_path}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]TTY           #[#{E:tree-mode-border-style},acs]x#[default] #{pane_tty}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Position      #[#{E:tree-mode-border-style},acs]x#[default] #{pane_x},#{pane_y} #{pane_width}x#{pane_height}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Mode          #[#{E:tree-mode-border-style},acs]x#[default] #{?pane_in_mode,#{pane_mode},none}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Flags         #[#{E:tree-mode-border-style},acs]x#[default] #{?pane_active,#[fg=themegreen],#[fg=themelightgrey]}active#[default] #{?window_zoomed_flag,#[fg=themegreen],#[fg=themelightgrey]}zoomed#[default] #{?pane_marked,#[fg=themegreen],#[fg=themelightgrey]}marked#[default] #{?pane_synchronized,#[fg=themegreen],#[fg=themelightgrey]}sync#[default] #{?pane_dead,#[fg=themegreen],#[fg=themelightgrey]}dead#[default] #{?pane_pipe,#[fg=themegreen],#[fg=themelightgrey]}piped#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
];
static mut window_tree_window_info_lines: [*const ::core::ffi::c_char; 6] = [
    b"#[fg=themelightgrey]Window        #[#{E:tree-mode-border-style},acs]x#[default] #{window_index}: #{window_name} #[fg=themelightgrey](#{window_id})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Size          #[#{E:tree-mode-border-style},acs]x#[default] #{window_width}x#{window_height}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Panes         #[#{E:tree-mode-border-style},acs]x#[default] #{window_panes}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:window_activity} #[fg=themelightgrey](#{t/r:window_activity})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Sessions      #[#{E:tree-mode-border-style},acs]x#[default] #{s/,/ /:window_linked_sessions_list}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Flags         #[#{E:tree-mode-border-style},acs]x#[default] #{?window_active,#[fg=themegreen],#[fg=themelightgrey]}active#[default] #{?window_last_flag,#[fg=themegreen],#[fg=themelightgrey]}last#[default] #{?window_bell_flag,#[fg=themegreen],#[fg=themelightgrey]}bell#[default] #{?window_activity_flag,#[fg=themegreen],#[fg=themelightgrey]}activity#[default] #{?window_silence_flag,#[fg=themegreen],#[fg=themelightgrey]}silence#[default] #{?window_zoomed_flag,#[fg=themegreen],#[fg=themelightgrey]}zoomed#[default] #{?window_marked_flag,#[fg=themegreen],#[fg=themelightgrey]}marked#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
];
static mut window_tree_session_info_lines: [*const ::core::ffi::c_char; 9] = [
    b"#[fg=themelightgrey]Session       #[#{E:tree-mode-border-style},acs]x#[default] #{session_name} #[fg=themelightgrey](#{session_id})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Created Time  #[#{E:tree-mode-border-style},acs]x#[default] #{t:session_created} #[fg=themelightgrey](#{t/r:session_created})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:session_activity} #[fg=themelightgrey](#{t/r:session_activity})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Attached Time #[#{E:tree-mode-border-style},acs]x#[default] #{?#{t:session_last_attached},#{t:session_last_attached} #[fg=themelightgrey](#{t/r:session_last_attached})#[default],never}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Clients       #[#{E:tree-mode-border-style},acs]x#[default] #{s/,/ /:session_attached_list}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Windows       #[#{E:tree-mode-border-style},acs]x#[default] #{session_windows}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Path          #[#{E:tree-mode-border-style},acs]x#[default] #{session_path}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Group         #[#{E:tree-mode-border-style},acs]x#[default] #{?session_grouped,#{session_group} (#{session_group_size}),none}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Flags         #[#{E:tree-mode-border-style},acs]x#[default] #{?session_attached,#[fg=themegreen],#[fg=themelightgrey]}attached#[default] #{?session_grouped,#[fg=themegreen],#[fg=themelightgrey]}grouped#[default] #{?session_marked,#[fg=themegreen],#[fg=themelightgrey]}marked#[default] #{?session_bell_flag,#[fg=themegreen],#[fg=themelightgrey]}bell#[default] #{?session_activity_flag,#[fg=themegreen],#[fg=themelightgrey]}activity#[default] #{?session_silence_flag,#[fg=themegreen],#[fg=themelightgrey]}silence#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
];
unsafe extern "C" fn window_tree_pull_item(
    mut item: *mut window_tree_itemdata,
    mut sp: *mut *mut session,
    mut wlp: *mut *mut winlink,
    mut wp: *mut *mut window_pane,
) {
    let item = &*item;
    *wp = ptr::null_mut();
    *wlp = ptr::null_mut();
    *sp = session_find_by_id(SessionId::new(item.session as u32));
    if (*sp).is_null() {
        return;
    }
    let session = &mut **sp;
    let item_type = item.r#type;
    if item_type.0 == window_tree_type::WINDOW_TREE_SESSION.0 {
        *wlp = session.current();
        let winlink = &**wlp;
        let window = &*winlink.window();
        *wp = window.active();
        return;
    }
    *wlp = winlink_find_by_index(&raw mut session.windows, item.winlink);
    if (*wlp).is_null() {
        *sp = ptr::null_mut();
        return;
    }
    let winlink = &**wlp;
    if item_type.0 == window_tree_type::WINDOW_TREE_WINDOW.0 {
        let window = &*winlink.window();
        *wp = window.active();
        return;
    }
    *wp = window_pane_find_by_id(PaneId::new(item.pane as u32));
    if window_has_pane(winlink.window(), *wp) == 0 {
        *wp = ptr::null_mut();
    }
    if (*wp).is_null() {
        *sp = ptr::null_mut();
        *wlp = ptr::null_mut();
        return;
    }
}
unsafe extern "C" fn window_tree_add_item(mut data: *mut window_tree_modedata) -> *mut window_tree_itemdata {
    let mut item: *mut window_tree_itemdata = ptr::null_mut();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        ((*data).item_size + 1) as usize,
        size_of::<*mut window_tree_itemdata>(),
    ) as *mut *mut window_tree_itemdata;
    let c2rust_fresh3 = (*data).item_size;
    (*data).item_size = (*data).item_size + 1;
    let c2rust_lvalue_ptr = &raw mut *(*data)
        .item_list
        .offset(c2rust_fresh3 as isize);
    *c2rust_lvalue_ptr = xcalloc(1 as usize, size_of::<window_tree_itemdata>()) as *mut window_tree_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
}
unsafe extern "C" fn window_tree_free_item(mut item: *mut window_tree_itemdata) {
    free(item as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_tree_build_pane(
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    data: *mut window_tree_modedata,
    mut parent: *mut mode_tree_item,
) {
    let mut item: *mut window_tree_itemdata = ptr::null_mut();
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut idx: u32 = 0;
    let mut ft: *mut format_tree = ptr::null_mut();
    window_pane_index(wp, &raw mut idx);
    item = window_tree_add_item(data);
    (*item).r#type = window_tree_type::WINDOW_TREE_PANE;
    (*item).session = (*s)
        .id
        .get() as i32;
    (*item).winlink = (*wl).idx;
    (*item).pane = (*wp)
        .id
        .get() as i32;
    ft = format_create(
        (*wp)
            .model
            .expect("tree mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        (FORMAT_PANE
            | (*wp)
                .id
                .get()) as i32,
        0 as i32,
    );
    format_defaults(ft, ptr::null_mut(), s, wl, wp);
    text = format_expand(ft, (*data).format);
    xasprintf(&raw mut name, b"%u\0".as_ptr() as *const ::core::ffi::c_char, idx);
    format_free(ft);
    mti = mode_tree_add(
        (*data).data,
        parent,
        TreeItem::Tree(item),
        wp.expose_provenance() as u64,
        name,
        text,
        -1 as i32,
    ) as *mut mode_tree_item;
    free(text as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    mode_tree_align(mti, 1 as i32);
}
unsafe extern "C" fn window_tree_filter_pane(
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut filter: *const ::core::ffi::c_char,
) -> i32 {
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut result: i32 = 0;
    if filter.is_null() {
        return 1 as i32;
    }
    cp = format_single(
        (*wp)
            .model
            .expect("tree mode pane has no core owner"),
        ptr::null_mut(),
        filter,
        ptr::null_mut(),
        s,
        wl,
        wp,
    );
    result = format_true(cp);
    free(cp as *mut ::core::ffi::c_void);
    return result;
}
unsafe extern "C" fn window_tree_build_window(
    mut s: *mut session,
    mut wl: *mut winlink,
    data: *mut window_tree_modedata,
    mut sort_crit: *mut sort_criteria,
    mut parent: *mut mode_tree_item,
    mut filter: *const ::core::ffi::c_char,
) -> i32 {
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tag: u64 = FORMAT_NONE as u64;
    let item = window_tree_add_item(data);
    (*item).r#type = window_tree_type::WINDOW_TREE_WINDOW;
    (*item).session = (*s)
        .id
        .get() as i32;
    (*item).winlink = (*wl).idx;
    (*item).pane = -1 as i32;
    let winlink = &*wl;
    let window_pointer = winlink.window();
    if !window_pointer.is_null() {
        let window = &*window_pointer;
        let active_pane_pointer = window.active();
        if !active_pane_pointer.is_null() {
            let active_pane = &*active_pane_pointer;
            let pane_id = active_pane
                .id
                .get();
            tag = (FORMAT_PANE | pane_id) as u64;
        }
    }
    let mode_pane = &*(*data).wp;
    let core = mode_pane
        .model
        .expect("tree mode pane has no core owner");
    let ft = format_create(core, ptr::null_mut(), ptr::null_mut(), tag as i32, 0 as i32);
    format_defaults(ft, ptr::null_mut(), s, wl, ptr::null_mut());
    let text = format_expand(ft, (*data).format);
    xasprintf(&raw mut name, b"%u\0".as_ptr() as *const ::core::ffi::c_char, (*wl).idx);
    format_free(ft);
    let expanded = i32::from(!matches!(
        (*data).r#type,
        window_tree_type::WINDOW_TREE_SESSION | window_tree_type::WINDOW_TREE_WINDOW
    ));
    let tree_item = mode_tree_add(
        (*data).data,
        parent,
        TreeItem::Tree(item),
        wl.expose_provenance() as u64,
        name,
        text,
        expanded,
    );
    free(text as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    mode_tree_align(tree_item, 1 as i32);
    let panes = sort_get_panes_window(window_pointer, sort_crit);
    let mut found = 0;
    for pane in panes {
        if window_tree_filter_pane(s, wl, pane, filter) != 0 {
            found = found + 1;
            if !((*data).hide_preview_this_pane != 0 && pane == (*data).wp) {
                window_tree_build_pane(s, wl, pane, data, tree_item);
            }
        }
    }
    if found == 0 as u32 {
        window_tree_free_item(item);
        (*data).item_size = (*data).item_size - 1;
        mode_tree_remove((*data).data, tree_item);
        return 0 as i32;
    }
    return 1 as i32;
}
unsafe extern "C" fn window_tree_build_session(
    mut s: *mut session,
    data: *mut window_tree_modedata,
    mut sort_crit: *mut sort_criteria,
    mut filter: *const ::core::ffi::c_char,
) {
    let session = &*s;
    let wl = session.current();
    let mut tag: u64 = FORMAT_NONE as u64;
    let item = window_tree_add_item(data);
    (*item).r#type = window_tree_type::WINDOW_TREE_SESSION;
    (*item).session = (*s)
        .id
        .get() as i32;
    (*item).winlink = -1 as i32;
    (*item).pane = -1 as i32;
    if !wl.is_null() {
        let winlink = &*wl;
        let window_pointer = winlink.window();
        if !window_pointer.is_null() {
            let window = &*window_pointer;
            let active_pane_pointer = window.active();
            if !active_pane_pointer.is_null() {
                let active_pane = &*active_pane_pointer;
                let pane_id = active_pane
                    .id
                    .get();
                tag = (FORMAT_PANE | pane_id) as u64;
            }
        }
    }
    let mode_pane = &*(*data).wp;
    let core = mode_pane
        .model
        .expect("tree mode pane has no core owner");
    let ft = format_create(core, ptr::null_mut(), ptr::null_mut(), tag as i32, 0 as i32);
    format_defaults(ft, ptr::null_mut(), s, ptr::null_mut(), ptr::null_mut());
    let text = format_expand(ft, (*data).format);
    format_free(ft);
    let expanded = i32::from((*data).r#type != window_tree_type::WINDOW_TREE_SESSION);
    let tree_item = mode_tree_add(
        (*data).data,
        ptr::null_mut(),
        TreeItem::Tree(item),
        s.expose_provenance() as u64,
        (*s).name
            .as_ptr(),
        text,
        expanded,
    );
    free(text as *mut ::core::ffi::c_void);
    let winlinks = sort_get_winlinks_session(s, sort_crit);
    let n = winlinks.len();
    let mut empty = 0;
    for winlink in winlinks {
        if window_tree_build_window(s, winlink, data, sort_crit, tree_item, filter) == 0 {
            empty = empty + 1;
        }
    }
    if empty as usize == n {
        window_tree_free_item(item);
        (*data).item_size = (*data).item_size - 1;
        mode_tree_remove((*data).data, tree_item);
    }
}
unsafe fn window_tree_build(
    data: *mut window_tree_modedata,
    mut sort_crit: *mut sort_criteria,
    mut tag: *mut u64,
    mut filter: *const ::core::ffi::c_char,
) {
    let squash_groups = (*data).squash_groups;
    let mut s: *mut session = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut current: *mut session_group = ptr::null_mut();
    let mut i: u32 = 0;
    // Building the tree reads the mode's target but never changes it.
    let mode_data = &*data;
    let target = &mode_data.fs;
    let target_session = target.session();
    let target_winlink = target.winlink();
    let target_pane = target.pane();
    current = session_group_contains(target_session);
    i = 0 as u32;
    while i < (*data).item_size {
        window_tree_free_item(
            *(*data)
                .item_list
                .offset(i as isize),
        );
        i = i + 1;
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ptr::null_mut();
    (*data).item_size = 0 as u32;
    let sessions = sort_get_sessions(sort_crit);
    if sessions.is_empty() {
        return;
    }
    for session in sessions {
        s = session;
        's_50: {
            if squash_groups != 0 && {
                sg = session_group_contains(s);
                !sg.is_null()
            } {
                if sg == current && s != target_session
                    || sg != current && s != crate::mux::session::session_group_member(sg, 0)
                {
                    break 's_50;
                }
            }
            window_tree_build_session(s, data, sort_crit, filter);
        }
    }
    match (*data).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            *tag = target_session.expose_provenance() as u64;
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            *tag = target_winlink.expose_provenance() as u64;
        }
        window_tree_type::WINDOW_TREE_PANE => {
            let target_winlink_value = &*target_winlink;
            if window_count_panes(target_winlink_value.window(), 1 as i32) == 1 as u32 {
                *tag = target_winlink.expose_provenance() as u64;
            } else {
                *tag = target_pane.expose_provenance() as u64;
            }
        }
        window_tree_type::WINDOW_TREE_NONE | _ => {}
    };
}
/// One row of choose-tree preview boxes after arrow gutters are applied.
struct PreviewColumns {
    left: bool,
    right: bool,
    each: u32,
    remaining: u32,
}

/// Visible slice of preview boxes, after the signed scroll offset is applied.
struct PreviewWindow {
    start: u32,
    end: u32,
    offset: i32,
}

/// How many boxes fit, and where the signed scroll lands.
fn preview_window(sx: u32, total: u32, current: u32, offset: i32) -> PreviewWindow {
    let visible = if sx / total < 24 {
        let fit = sx / 24;
        fit.max(1)
    } else {
        total
    };
    let (start, end) = if current < visible {
        (0, visible)
    } else if current >= total - visible {
        (total - visible, total)
    } else {
        let start = current - (visible / 2);
        (start, start + visible)
    };
    let offset = offset.clamp(-(start as i32), (total - end) as i32);
    // Negative preview scroll adds as unsigned in C, wrapping back to a visible index.
    let start = start.wrapping_add(offset as u32);
    let end = end.wrapping_add(offset as u32);
    PreviewWindow {
        start,
        end,
        offset,
    }
}

/// Column width after dropping arrows whose gutters do not fit.
fn preview_columns(sx: u32, visible: u32, mut left: bool, mut right: bool) -> PreviewColumns {
    if (left && right && sx <= 6) || ((left || right) && sx <= 3) {
        left = false;
        right = false;
    }
    let gutter = if left && right {
        6
    } else if left || right {
        3
    } else {
        0
    };
    let usable = sx - gutter;
    let each = usable / visible;
    let remaining = usable - visible * each;
    PreviewColumns {
        left,
        right,
        each,
        remaining,
    }
}

unsafe extern "C" fn window_tree_draw_label(
    mut ctx: *mut ScreenWriter,
    mut px: u32,
    mut py: u32,
    mut sx: u32,
    mut sy: u32,
    mut border_gc: *const Cell,
    mut label_gc: *const Cell,
    mut label: *const ::core::ffi::c_char,
) {
    let mut width: u32 = 0;
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut new_label: *mut ::core::ffi::c_char = ptr::null_mut();
    if sx < 5 as u32 || sy < 3 as u32 {
        return;
    }
    width = format_width(label);
    let label_limit = sx - 4;
    if width > label_limit {
        new_label = format_trim_left(label, label_limit);
        label = new_label;
        width = format_width(new_label);
    }
    if width == 0 as u32 {
        return;
    }
    ox = (sx - width + 1) / 2;
    oy = (sy + 1) / 2;
    screen_write_cursormove(ctx, Some(px + ox - 2), Some(py + oy - 1), false);
    screen_write_box(ctx, width + 4, 3 as u32, box_lines::BOX_LINES_DEFAULT, border_gc, ptr::null());
    screen_write_cursormove(ctx, Some(px + ox - 1), Some(py + oy), false);
    screen_write_clearcharacter(ctx, width + 2, (*border_gc).background);
    screen_write_cursormove(ctx, Some(px + ox), Some(py + oy), false);
    format_draw(ctx, label_gc, width, label, ptr::null_mut(), 0 as i32);
    free(new_label as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_tree_border_cell(
    mut gc: *mut Cell,
    mut oo: *mut OptionStore,
    mut ft: *mut format_tree,
) {
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(gc, oo, b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
}
unsafe extern "C" fn window_tree_draw_session(
    mut data: *mut window_tree_modedata,
    mut s: *mut session,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut wl: *mut winlink = ptr::null_mut();
    let screen = &*(*ctx).screen;
    let cx: u32 = screen.cursor_x;
    let cy: u32 = screen.cursor_y;
    let mut r#loop: u32 = 0;
    let mut total: u32 = 0;
    let mut each: u32 = 0;
    let mut width: u32 = 0;
    let mut offset: u32 = 0;
    let mut current: u32 = 0;
    let mut start: u32 = 0;
    let mut end: u32 = 0;
    let mut remaining: u32 = 0;
    let mut i: u32 = 0;
    let mut gc: Cell = Cell::default();
    let mut label_gc: Cell = Cell::default();
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut label: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut format: *const ::core::ffi::c_char = ptr::null();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut oo: *mut OptionStore = ptr::null_mut();
    total = winlink_count(&raw mut (*s).windows);
    current = 0 as u32;
    wl = winlinks_first(&raw mut (*s).windows);
    let current_winlink = (&*s).current();
    while !wl.is_null() {
        if wl == current_winlink {
            break;
        }
        current += 1;
        wl = winlinks_next(wl);
    }
    let window = preview_window(sx, total, current, (*data).offset);
    (*data).offset = window.offset;
    start = window.start;
    end = window.end;
    let columns = preview_columns(sx, end - start, start != 0, end != total);
    left = columns.left as i32;
    right = columns.right as i32;
    each = columns.each;
    remaining = columns.remaining;
    let mode_pane = &*(*data).wp;
    let mode_window = &*mode_pane.window();
    window_tree_border_cell(&raw mut gc, mode_window.options, ptr::null_mut());
    if left != 0 {
        // Arrow column is a screen coordinate; C stores it in an `int`.
        (*data).left = (cx + 2) as i32;
        screen_write_cursormove(ctx, Some(cx + 2), Some(cy), false);
        screen_write_vline(ctx, sy, 0 as i32, 0 as i32, &raw mut gc);
        screen_write_cursormove(ctx, Some(cx), Some(cy + sy / 2), false);
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b"<"));
    } else {
        (*data).left = -1 as i32;
    }
    if right != 0 {
        // `right` is set only when `sx > 3`, so the gutter fits.
        (*data).right = (cx + (sx - 3)) as i32;
        screen_write_cursormove(ctx, Some(cx + (sx - 3)), Some(cy), false);
        screen_write_vline(ctx, sy, 0 as i32, 0 as i32, &raw mut gc);
        screen_write_cursormove(ctx, Some(cx + (sx - 1)), Some(cy + sy / 2), false);
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b">"));
    } else {
        (*data).right = -1 as i32;
    }
    (*data).start = start;
    (*data).end = end;
    (*data).each = each;
    r#loop = 0 as u32;
    i = r#loop;
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        if r#loop == end {
            break;
        }
        if r#loop < start {
            r#loop = r#loop + 1;
        } else {
            let winlink = &*wl;
            let window = &*winlink.window();
            oo = window.options;
            let window_id = window.id;
            let active_pane_pointer = window.active();
            ft = format_create(
                mode_pane
                    .model
                    .expect("tree mode pane has no core owner"),
                ptr::null_mut(),
                ptr::null_mut(),
                (FORMAT_WINDOW | window_id.get()) as i32,
                0 as i32,
            );
            format_defaults(ft, ptr::null_mut(), s, wl, ptr::null_mut());
            window_tree_border_cell(&raw mut gc, oo, ft);
            memcpy(
                &raw mut label_gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                size_of::<Cell>(),
            );
            style_apply(
                &raw mut label_gc,
                oo,
                b"tree-mode-preview-style\0".as_ptr() as *const ::core::ffi::c_char,
                ft,
            );
            label_gc.background = gc.background;
            if left != 0 {
                offset = 3 + i * each;
            } else {
                offset = i * each;
            }
            // `each >= 1` and `end >= 1` after `preview_columns` returns.
            if r#loop == end - 1 {
                width = each + remaining;
            } else {
                width = each - 1;
            }
            screen_write_cursormove(ctx, Some(cx + offset), Some(cy), false);
            let active_pane = &mut *active_pane_pointer;
            screen_write_preview(ctx, &raw mut active_pane.base, width, sy);
            format =
                options_get_string(oo, b"tree-mode-preview-format\0".as_ptr() as *const ::core::ffi::c_char);
            if *format as i32 != '\0' as i32 {
                label = format_expand(ft, format);
                if *label as i32 != '\0' as i32 {
                    window_tree_draw_label(
                        ctx,
                        cx + offset,
                        cy,
                        width,
                        sy,
                        &raw mut gc,
                        &raw mut label_gc,
                        label,
                    );
                }
                free(label as *mut ::core::ffi::c_void);
            }
            format_free(ft);
            if r#loop != end - 1 {
                screen_write_cursormove(ctx, Some(cx + offset + width), Some(cy), false);
                screen_write_vline(ctx, sy, 0 as i32, 0 as i32, &raw mut gc);
            }
            r#loop = r#loop + 1;
            i = i + 1;
        }
        wl = winlinks_next(wl);
    }
}
unsafe extern "C" fn window_tree_draw_window(
    mut data: *mut window_tree_modedata,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let winlink = &*wl;
    let window_pointer = winlink.window();
    let mut wp: *mut window_pane = ptr::null_mut();
    let screen = &*(*ctx).screen;
    let cx: u32 = screen.cursor_x;
    let cy: u32 = screen.cursor_y;
    let mut r#loop: u32 = 0;
    let mut total: u32 = 0;
    let mut each: u32 = 0;
    let mut width: u32 = 0;
    let mut offset: u32 = 0;
    let mut current: u32 = 0;
    let mut start: u32 = 0;
    let mut end: u32 = 0;
    let mut remaining: u32 = 0;
    let mut i: u32 = 0;
    let mut gc: Cell = Cell::default();
    let mut label_gc: Cell = Cell::default();
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut label: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut format: *const ::core::ffi::c_char = ptr::null();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut oo: *mut OptionStore = ptr::null_mut();
    total = window_count_panes(window_pointer, 1 as i32);
    let mode_pane = &*(*data).wp;
    if (*data).hide_preview_this_pane != 0 && mode_pane.window() == window_pointer {
        total -= 1;
    }
    if total == 0 as u32 {
        return;
    }
    current = 0 as u32;
    let window = &*window_pointer;
    let active_pane_pointer = window.active();
    wp = crate::mux::window::window_pane_first(window_pointer);
    while !wp.is_null() {
        if !((*data).hide_preview_this_pane != 0 && wp == (*data).wp) {
            if wp == active_pane_pointer {
                break;
            }
            current += 1;
        }
        wp = crate::mux::window::window_pane_next(window_pointer, wp);
    }
    let window = preview_window(sx, total, current, (*data).offset);
    (*data).offset = window.offset;
    start = window.start;
    end = window.end;
    let columns = preview_columns(sx, end - start, start != 0, end != total);
    left = columns.left as i32;
    right = columns.right as i32;
    each = columns.each;
    remaining = columns.remaining;
    let mode_window = &*mode_pane.window();
    window_tree_border_cell(&raw mut gc, mode_window.options, ptr::null_mut());
    if left != 0 {
        // Arrow column is a screen coordinate; C stores it in an `int`.
        (*data).left = (cx + 2) as i32;
        screen_write_cursormove(ctx, Some(cx + 2), Some(cy), false);
        screen_write_vline(ctx, sy, 0 as i32, 0 as i32, &raw mut gc);
        screen_write_cursormove(ctx, Some(cx), Some(cy + sy / 2), false);
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b"<"));
    } else {
        (*data).left = -1 as i32;
    }
    if right != 0 {
        // `right` is set only when `sx > 3`, so the gutter fits.
        (*data).right = (cx + (sx - 3)) as i32;
        screen_write_cursormove(ctx, Some(cx + (sx - 3)), Some(cy), false);
        screen_write_vline(ctx, sy, 0 as i32, 0 as i32, &raw mut gc);
        screen_write_cursormove(ctx, Some(cx + (sx - 1)), Some(cy + sy / 2), false);
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b">"));
    } else {
        (*data).right = -1 as i32;
    }
    (*data).start = start;
    (*data).end = end;
    (*data).each = each;
    r#loop = 0 as u32;
    i = r#loop;
    wp = crate::mux::window::window_pane_first(window_pointer);
    while !wp.is_null() {
        if !((*data).hide_preview_this_pane != 0 && wp == (*data).wp) {
            if r#loop == end {
                break;
            }
            if r#loop < start {
                r#loop = r#loop + 1;
            } else {
                oo = (*wp).options;
                ft = format_create(
                    mode_pane
                        .model
                        .expect("tree mode pane has no core owner"),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    (FORMAT_PANE
                        | (*wp)
                            .id
                            .get()) as i32,
                    0 as i32,
                );
                format_defaults(ft, ptr::null_mut(), s, wl, wp);
                window_tree_border_cell(&raw mut gc, oo, ft);
                memcpy(
                    &raw mut label_gc as *mut ::core::ffi::c_void,
                    &raw const grid_default_cell as *const ::core::ffi::c_void,
                    size_of::<Cell>(),
                );
                style_apply(
                    &raw mut label_gc,
                    oo,
                    b"tree-mode-preview-style\0".as_ptr() as *const ::core::ffi::c_char,
                    ft,
                );
                label_gc.background = gc.background;
                if left != 0 {
                    offset = 3 + i * each;
                } else {
                    offset = i * each;
                }
                // `each >= 1` and `end >= 1` after `preview_columns` returns.
                if r#loop == end - 1 {
                    width = each + remaining;
                } else {
                    width = each - 1;
                }
                screen_write_cursormove(ctx, Some(cx + offset), Some(cy), false);
                screen_write_preview(ctx, &raw mut (*wp).base, width, sy);
                format =
                    options_get_string(oo, b"tree-mode-preview-format\0".as_ptr() as *const ::core::ffi::c_char);
                if *format as i32 != '\0' as i32 {
                    label = format_expand(ft, format);
                    if *label as i32 != '\0' as i32 {
                        window_tree_draw_label(
                            ctx,
                            cx + offset,
                            cy,
                            width,
                            sy,
                            &raw mut gc,
                            &raw mut label_gc,
                            label,
                        );
                    }
                    free(label as *mut ::core::ffi::c_void);
                }
                format_free(ft);
                if r#loop != end - 1 {
                    screen_write_cursormove(ctx, Some(cx + offset + width), Some(cy), false);
                    screen_write_vline(ctx, sy, 0 as i32, 0 as i32, &raw mut gc);
                }
                r#loop = r#loop + 1;
                i = i + 1;
            }
        }
        wp = crate::mux::window::window_pane_next(window_pointer, wp);
    }
}
unsafe fn window_tree_draw_info(
    mut data: *mut window_tree_modedata,
    item: *mut window_tree_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut Screen = (*ctx).screen;
    let mut sp: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut k: u32 = 0;
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut lines: [*const *const ::core::ffi::c_char; 3] = [ptr::null(); 3];
    let mut count: [u32; 3] = [0; 3];
    let mut n: u32 = 0 as u32;
    window_tree_pull_item(item, &raw mut sp, &raw mut wl, &raw mut wp);
    if sp.is_null() || wp.is_null() {
        return;
    }
    if (*item)
        .r#type
        .0
        == window_tree_type::WINDOW_TREE_PANE.0
    {
        lines[n as usize] = &raw mut window_tree_pane_info_lines as *mut *const ::core::ffi::c_char;
        let c2rust_fresh0 = n;
        n = n + 1;
        count[c2rust_fresh0 as usize] =
            (size_of::<[*const ::core::ffi::c_char; 8]>() / size_of::<*const ::core::ffi::c_char>()) as u32;
    }
    if (*item)
        .r#type
        .0
        == window_tree_type::WINDOW_TREE_PANE.0
        || (*item)
            .r#type
            .0
            == window_tree_type::WINDOW_TREE_WINDOW.0
    {
        lines[n as usize] = &raw mut window_tree_window_info_lines as *mut *const ::core::ffi::c_char;
        let c2rust_fresh1 = n;
        n = n + 1;
        count[c2rust_fresh1 as usize] =
            (size_of::<[*const ::core::ffi::c_char; 6]>() / size_of::<*const ::core::ffi::c_char>()) as u32;
    }
    lines[n as usize] = &raw mut window_tree_session_info_lines as *mut *const ::core::ffi::c_char;
    let c2rust_fresh2 = n;
    n = n + 1;
    count[c2rust_fresh2 as usize] =
        (size_of::<[*const ::core::ffi::c_char; 9]>() / size_of::<*const ::core::ffi::c_char>()) as u32;
    let mode_pane = &*(*data).wp;
    let core = mode_pane
        .model
        .expect("tree mode pane has no core owner");
    let mode_window_pointer = mode_pane.window();
    let mode_window = &*mode_window_pointer;
    let options = mode_window.options;
    ft = format_create(core, ptr::null_mut(), ptr::null_mut(), FORMAT_NONE, 0 as i32);
    format_defaults(ft, ptr::null_mut(), sp, wl, wp);
    i = 0 as u32;
    j = 0 as u32;
    while j < n {
        if j != 0 as u32 {
            if i == sy {
                break;
            }
            window_tree_border_cell(&raw mut gc, options, ptr::null_mut());
            screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
            screen_write_hline(ctx, sx, 0 as i32, 0 as i32, box_lines::BOX_LINES_DEFAULT, &raw mut gc);
            if sx > 14 as u32 {
                gc.attributes
                    .insert(CellAttributes::CHARSET);
                screen_write_cursormove(ctx, Some(cx + 14), Some(cy + i), false);
                screen_write_putc(ctx, &raw mut gc, 'n' as u8);
            }
            i = i + 1;
        }
        k = 0 as u32;
        while k < count[j as usize] {
            if i == sy {
                break;
            }
            expanded = format_expand(ft, *lines[j as usize].offset(k as isize));
            screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
            format_draw(ctx, &raw const grid_default_cell, sx, expanded, ptr::null_mut(), 0 as i32);
            free(expanded as *mut ::core::ffi::c_void);
            i = i + 1;
            k = k + 1;
        }
        if i == sy {
            break;
        }
        j = j + 1;
    }
    if sx > 14 as u32 && i < sy {
        window_tree_border_cell(&raw mut gc, options, ptr::null_mut());
        screen_write_cursormove(ctx, Some(cx + 14), Some(cy + i), false);
        screen_write_vline(ctx, sy - i, 0 as i32, 0 as i32, &raw mut gc);
    }
    format_free(ft);
}
unsafe fn window_tree_draw(
    data: *mut window_tree_modedata,
    item: *mut window_tree_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut sp: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    window_tree_pull_item(item, &raw mut sp, &raw mut wl, &raw mut wp);
    if wp.is_null() {
        return;
    }
    if (*data).preview_is_info != 0 {
        window_tree_draw_info(data, item, ctx, sx, sy);
        return;
    }
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            window_tree_draw_session(data, sp, ctx, sx, sy);
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            window_tree_draw_window(data, sp, wl, ctx, sx, sy);
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if (*data).hide_preview_this_pane == 0 || wp != (*data).wp {
                screen_write_preview(ctx, &raw mut (*wp).base, sx, sy);
            }
        }
        window_tree_type::WINDOW_TREE_NONE | _ => {}
    };
}
unsafe fn window_tree_search(
    item: *mut window_tree_itemdata,
    mut ss: *const ::core::ffi::c_char,
    mut icase: i32,
) -> i32 {
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut retval: i32 = 0;
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_NONE => return 0 as i32,
        window_tree_type::WINDOW_TREE_SESSION => {
            if s.is_null() {
                return 0 as i32;
            }
            if icase != 0 {
                return !strcasestr(
                    (*s).name
                        .as_ptr(),
                    ss,
                )
                .is_null() as i32;
            }
            return !strstr(
                (*s).name
                    .as_ptr(),
                ss,
            )
            .is_null() as i32;
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            if s.is_null() || wl.is_null() {
                return 0 as i32;
            }
            let winlink = &*wl;
            let window_pointer = winlink.window();
            let window = &*window_pointer;
            if icase != 0 {
                return !strcasestr(window.name, ss).is_null() as i32;
            }
            return !strstr(window.name, ss).is_null() as i32;
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if !(s.is_null() || wl.is_null() || wp.is_null()) {
                cmd = osdep_get_name(
                    crate::mux::window::window_pane_fd(wp).unwrap_or(-1),
                    (*wp)
                        .tty
                        .as_ptr()
                        .cast_mut(),
                );
                if cmd.is_null() || *cmd as i32 == '\0' as i32 {
                    free(cmd as *mut ::core::ffi::c_void);
                    return 0 as i32;
                }
                if icase != 0 {
                    retval = !strcasestr(cmd, ss).is_null() as i32;
                } else {
                    retval = !strstr(cmd, ss).is_null() as i32;
                }
                free(cmd as *mut ::core::ffi::c_void);
                return retval;
            }
        }
        _ => {}
    }
    return 0 as i32;
}
unsafe fn window_tree_menu(data: *mut window_tree_modedata, mut c: *mut client, mut key: Key) {
    let mut wp: *mut window_pane = (*data).wp;
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    wme = (*wp).current_mode();
    if wme.is_null() || !ptr::eq((*wme).mode, &window_tree_mode) {
        return;
    }
    let state = window_mode_state::<TreeMode>(wme);
    let current_data = (*state)
        .data
        .as_ptr();
    if current_data != data {
        return;
    }
    window_mode_call(wme, |state| state.key(wme, c, ptr::null_mut(), ptr::null_mut(), key, ptr::null_mut()));
}
unsafe fn window_tree_get_key(
    data: *mut window_tree_modedata,
    item: *mut window_tree_itemdata,
    mut line: u32,
) -> Key {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut key = Key::default();
    let mode_pane = &*(*data).wp;
    ft = format_create(
        mode_pane
            .model
            .expect("tree mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        FORMAT_NONE,
        0 as i32,
    );
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    if (*item)
        .r#type
        .0
        == window_tree_type::WINDOW_TREE_SESSION.0
    {
        format_defaults(ft, ptr::null_mut(), s, ptr::null_mut(), ptr::null_mut());
    } else if (*item)
        .r#type
        .0
        == window_tree_type::WINDOW_TREE_WINDOW.0
    {
        format_defaults(ft, ptr::null_mut(), s, wl, ptr::null_mut());
    } else {
        format_defaults(ft, ptr::null_mut(), s, wl, wp);
    }
    format_add(ft, b"line\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{line}"));
    expanded = format_expand(ft, (*data).key_format);
    key = parse_key(::core::ffi::CStr::from_ptr(expanded).to_bytes()).unwrap_or(Key::UNKNOWN);
    free(expanded as *mut ::core::ffi::c_void);
    format_free(ft);
    return key;
}
unsafe fn window_tree_swap(
    cur: *mut window_tree_itemdata,
    other: *mut window_tree_itemdata,
    mut sort_crit: *mut sort_criteria,
) -> i32 {
    let mut cur_session: *mut session = ptr::null_mut();
    let mut other_session: *mut session = ptr::null_mut();
    let mut cur_winlink: *mut winlink = ptr::null_mut();
    let mut other_winlink: *mut winlink = ptr::null_mut();
    let mut cur_pane: *mut window_pane = ptr::null_mut();
    let mut other_pane: *mut window_pane = ptr::null_mut();
    if (*cur)
        .r#type
        .0
        != (*other)
            .r#type
            .0
    {
        return 0 as i32;
    }
    if (*cur)
        .r#type
        .0
        != window_tree_type::WINDOW_TREE_WINDOW.0
    {
        return 0 as i32;
    }
    window_tree_pull_item(cur, &raw mut cur_session, &raw mut cur_winlink, &raw mut cur_pane);
    window_tree_pull_item(other, &raw mut other_session, &raw mut other_winlink, &raw mut other_pane);
    if cur_session.is_null() || cur_winlink.is_null() {
        return 0 as i32;
    }
    if other_session.is_null() || other_winlink.is_null() {
        return 0 as i32;
    }
    if cur_session != other_session {
        return 0 as i32;
    }
    if sort_would_window_tree_swap(sort_crit, cur_winlink, other_winlink) != 0 {
        return 0 as i32;
    }
    winlink_swap_windows(other_winlink, cur_winlink);
    let session = &*cur_session;
    let current_winlink = session.current();
    if current_winlink == cur_winlink {
        session_set_current(cur_session, other_winlink);
    } else if current_winlink == other_winlink {
        session_set_current(cur_session, cur_winlink);
    }
    session_group_synchronize_from(cur_session);
    server_redraw_session_group(cur_session);
    recalculate_sizes();
    return 1 as i32;
}
unsafe extern "C" fn window_tree_sort(mut sort_crit: *mut sort_criteria) {
    (*sort_crit).order_seq = &raw mut window_tree_order_seq as *mut sort_order;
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
static mut window_tree_help_lines: [*const ::core::ffi::c_char; 14] = [
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected item\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]       S-Up #[#{E:tree-mode-border-style},acs]x#[default] Swap current and previous window\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]     S-Down #[#{E:tree-mode-border-style},acs]x#[default] Swap current and next window\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Kill selected item\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Kill tagged items\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          < #[#{E:tree-mode-border-style},acs]x#[default] Scroll previews left\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          > #[#{E:tree-mode-border-style},acs]x#[default] Scroll previews right\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          m #[#{E:tree-mode-border-style},acs]x#[default] Set the marked pane\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          M #[#{E:tree-mode-border-style},acs]x#[default] Clear the marked pane\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle session, window and pane information\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          : #[#{E:tree-mode-border-style},acs]x#[default] Run a command for each tagged item\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a format\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          H #[#{E:tree-mode-border-style},acs]x#[default] Jump to the starting pane\0"
        .as_ptr() as *const ::core::ffi::c_char,
    ptr::null(),
];
unsafe extern "C" fn window_tree_help(
    mut width: *mut u32,
    mut item: *mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 51 as u32;
    *item = b"item\0".as_ptr() as *const ::core::ffi::c_char;
    return &raw mut window_tree_help_lines as *mut *const ::core::ffi::c_char;
}
unsafe fn window_tree_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *const cmd_find_state,
    mut args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut s: *mut Screen = ptr::null_mut();
    let data = xcalloc(1 as usize, size_of::<window_tree_modedata>()) as *mut window_tree_modedata;
    (*data).wp = wp;
    (*data).references = 1 as i32;
    if args_has(args, 's' as u8) != 0 {
        (*data).r#type = window_tree_type::WINDOW_TREE_SESSION;
    } else if args_has(args, 'w' as u8) != 0 {
        (*data).r#type = window_tree_type::WINDOW_TREE_WINDOW;
    } else {
        (*data).r#type = window_tree_type::WINDOW_TREE_PANE;
    }
    memcpy(
        &raw mut (*data).fs as *mut ::core::ffi::c_void,
        fs as *const ::core::ffi::c_void,
        size_of::<cmd_find_state>(),
    );
    if args.is_null() || args_has(args, 'F' as u8) == 0 {
        (*data).format = xstrdup(WINDOW_TREE_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u8));
    }
    if args.is_null() || args_has(args, 'K' as u8) == 0 {
        (*data).key_format = xstrdup(WINDOW_TREE_DEFAULT_KEY_FORMAT.as_ptr());
    } else {
        (*data).key_format = xstrdup(args_get(args, 'K' as u8));
    }
    if args.is_null() || args_count(args) == 0 as u32 {
        (*data).command = xstrdup(WINDOW_TREE_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u32));
    }
    (*data).squash_groups = (args_has(args, 'G' as u8) == 0) as i32;
    (*data).hide_preview_this_pane = args_has(args, 'h' as u8);
    if args_has(args, 'y' as u8) != 0 {
        (*data).prompt_flags = PROMPT_ACCEPT;
    }
    // Building the tree can query this entry's formats before init returns.
    (*wme).state = Some(Box::new(TreeMode {
        data: ptr::NonNull::new_unchecked(data),
    }));
    (*data).data = mode_tree_start(
        wp,
        args,
        window_mode_state::<TreeMode>(wme) as *mut dyn TreeCallbacks,
        &raw const window_tree_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    mode_tree_view_name((*data).data, b"preview\0".as_ptr() as *const ::core::ffi::c_char);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*data).r#type = window_tree_type::WINDOW_TREE_NONE;
    let state = (*wme)
        .state
        .take()
        .expect("initialized tree state");
    (state, s)
}
unsafe extern "C" fn window_tree_destroy(mut data: *mut window_tree_modedata) {
    (*data).references -= 1;
    if (*data).references != 0 as i32 {
        return;
    }
    for i in 0..(*data).item_size {
        let item = *(*data)
            .item_list
            .add(i as usize);
        window_tree_free_item(item);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).format as *mut ::core::ffi::c_void);
    free((*data).key_format as *mut ::core::ffi::c_void);
    free((*data).command as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
}
unsafe_tree_callbacks! { TreeMode {
    safe fn has_preview(&self) -> bool {
        true
    }

    safe fn has_swap(&self) -> bool {
        true
    }

    fn build(&mut self, sort: *mut sort_criteria, tag: *mut u64, filter: *const i8) {
        window_tree_build(self.refcounted_data(), sort, tag, filter);
    }

    fn draw(&mut self, item: TreeItem, writer: *mut ScreenWriter, width: u32, height: u32) {
        window_tree_draw(self.refcounted_data(), item.tree(), writer, width, height);
    }

    fn search(&mut self, item: TreeItem, text: *const i8, icase: i32) -> Option<i32> {
        Some(window_tree_search(item.tree(), text, icase))
    }

    fn menu(&mut self, client: *mut client, key: Key) {
        window_tree_menu(self.refcounted_data(), client, key);
    }

    fn key(&mut self, item: TreeItem, line: u32) -> Option<Key> {
        Some(window_tree_get_key(self.refcounted_data(), item.tree(), line))
    }

    fn swap(&mut self, current: TreeItem, other: TreeItem, sort: *mut sort_criteria) -> Option<i32> {
        Some(window_tree_swap(current.tree(), other.tree(), sort))
    }

    fn sort(&mut self, sort: *mut sort_criteria) {
        window_tree_sort(sort);
    }

    fn help(&mut self, width: *mut u32, item: *mut *const i8) -> Option<*mut *const i8> {
        Some(window_tree_help(width, item))
    }
} }
impl WindowMode for TreeMode {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, _entry: *mut window_mode_entry) {
        let data = self.refcounted_data();
        (*data).dead = 1;
        mode_tree_free((*data).data);
        window_tree_destroy(data);
    }

    unsafe fn resize(&mut self, _entry: *mut window_mode_entry, sx: u32, sy: u32) {
        let data = self.refcounted_data();
        mode_tree_resize((*data).data, sx, sy);
    }

    unsafe fn update(&mut self, _entry: *mut window_mode_entry) {
        let data = self.refcounted_data();
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        let pane = &mut *(*data).wp;
        pane.flags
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
        let data = self.refcounted_data();
        window_tree_key(entry, data, client, key, mouse);
    }
}
unsafe extern "C" fn window_tree_get_target(
    mut item: *mut window_tree_itemdata,
    target_state: &mut cmd_find_state,
) -> *mut ::core::ffi::c_char {
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut target: *mut ::core::ffi::c_char = ptr::null_mut();
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    target = ptr::null_mut();
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            if !s.is_null() {
                xasprintf(
                    &raw mut target,
                    b"=%s:\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name
                        .as_ptr(),
                );
            }
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            if !(s.is_null() || wl.is_null()) {
                xasprintf(
                    &raw mut target,
                    b"=%s:%u.\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name
                        .as_ptr(),
                    (*wl).idx,
                );
            }
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if !(s.is_null() || wl.is_null() || wp.is_null()) {
                xasprintf(
                    &raw mut target,
                    b"=%s:%u.%%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name
                        .as_ptr(),
                    (*wl).idx,
                    (*wp)
                        .id
                        .get(),
                );
            }
        }
        window_tree_type::WINDOW_TREE_NONE | _ => {}
    }
    if target.is_null() {
        cmd_find_clear_state(target_state, FindFlags::empty());
    } else {
        cmd_find_from_winlink_pane(target_state, wl, wp, FindFlags::empty());
    }
    return target;
}
unsafe fn window_tree_command_each(
    data: *mut window_tree_modedata,
    item: *mut window_tree_itemdata,
    mut c: *mut client,
    _key: Key,
) {
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut target_state = cmd_find_state::default();
    name = window_tree_get_target(item, &mut target_state);
    if !name.is_null() {
        mode_tree_run_command(c, &target_state, (*data).entered, name);
    }
    free(name as *mut ::core::ffi::c_void);
}
unsafe fn window_tree_command_done(
    _item: *mut cmdq_item,
    data: *mut window_tree_modedata,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    if (*data).dead == 0 {
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        let pane = &mut *(*data).wp;
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
    window_tree_destroy(data);
    return Ok(CmdFlow::Normal);
}
unsafe fn window_tree_command_callback(
    mut c: *mut client,
    data: *mut window_tree_modedata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    (*data).entered = s;
    mode_tree_each_tagged(
        (*data).data,
        |item, client, key| window_tree_command_each(data, item.tree(), client, key),
        c,
        Key::NONE,
        1,
    );
    (*data).entered = ptr::null();
    (*data).references += 1;
    cmdq_append(
        c,
        cmdq_get_callback1(
            b"window_tree_command_done\0".as_ptr() as *const ::core::ffi::c_char,
            move |item, io| window_tree_command_done(item, data, io),
        ),
    );
    return prompt_result::PROMPT_CLOSE;
}
unsafe fn window_tree_command_free(data: *mut window_tree_modedata) {
    window_tree_destroy(data);
}
unsafe fn window_tree_kill_each(item: *mut window_tree_itemdata, _c: *mut client, _key: Key) {
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            if !s.is_null() {
                server_destroy_session(s);
                session_destroy(s, 1 as i32, b"window_tree_kill_each\0".as_ptr() as *const ::core::ffi::c_char);
            }
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            if !wl.is_null() {
                let winlink = &*wl;
                server_kill_window(winlink.window(), 0 as i32);
            }
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if !wp.is_null() {
                server_kill_pane(wp);
            }
        }
        window_tree_type::WINDOW_TREE_NONE | _ => {}
    };
}
unsafe fn window_tree_kill_current_callback(
    mut c: *mut client,
    data: *mut window_tree_modedata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut mtd: *mut mode_tree_data = (*data).data;
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u8 as i32) != 'y' as i32 || *s.offset(1isize) as i32 != '\0' as i32 {
        return prompt_result::PROMPT_CLOSE;
    }
    window_tree_kill_each(mode_tree_get_current(mtd).tree(), c, Key::NONE);
    server_renumber_all();
    (*data).references += 1;
    cmdq_append(
        c,
        cmdq_get_callback1(
            b"window_tree_command_done\0".as_ptr() as *const ::core::ffi::c_char,
            move |item, io| window_tree_command_done(item, data, io),
        ),
    );
    return prompt_result::PROMPT_CLOSE;
}
unsafe fn window_tree_kill_tagged_callback(
    mut c: *mut client,
    data: *mut window_tree_modedata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut mtd: *mut mode_tree_data = (*data).data;
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u8 as i32) != 'y' as i32 || *s.offset(1isize) as i32 != '\0' as i32 {
        return prompt_result::PROMPT_CLOSE;
    }
    mode_tree_each_tagged(
        mtd,
        |item, client, key| window_tree_kill_each(item.tree(), client, key),
        c,
        Key::NONE,
        1,
    );
    server_renumber_all();
    (*data).references += 1;
    cmdq_append(
        c,
        cmdq_get_callback1(
            b"window_tree_command_done\0".as_ptr() as *const ::core::ffi::c_char,
            move |item, io| window_tree_command_done(item, data, io),
        ),
    );
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_tree_mouse(
    mut data: *mut window_tree_modedata,
    mut key: Key,
    mut x: u32,
    mut item: *mut window_tree_itemdata,
) -> Key {
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut r#loop: u32 = 0;
    if key != Key::MOUSEDOWN1_PANE {
        return Key::NONE;
    }
    if (*data).left != -1 as i32 && x <= (*data).left as u32 {
        return Key::from_char('<');
    }
    if (*data).right != -1 as i32 && x >= (*data).right as u32 {
        return Key::from_char('>');
    }
    if (*data).left != -1 as i32 {
        // `left` is a column, or -1 when there is no arrow. The `<=` check above
        // already returned, so x is past the gutter.
        x -= (*data).left as u32;
    } else if x != 0 as u32 {
        x -= 1;
    }
    if x == 0 as u32 || (*data).end == 0 as u32 {
        x = 0 as u32;
    } else {
        x /= (*data).each;
        if (*data).start + x >= (*data).end {
            x = (*data).end - 1;
        }
    }
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    if (*item)
        .r#type
        .0
        == window_tree_type::WINDOW_TREE_SESSION.0
    {
        if s.is_null() {
            return Key::NONE;
        }
        mode_tree_expand_current((*data).data);
        r#loop = 0 as u32;
        wl = winlinks_first(&raw mut (*s).windows);
        while !wl.is_null() {
            if r#loop == (*data).start + x {
                break;
            }
            r#loop = r#loop + 1;
            wl = winlinks_next(wl);
        }
        if !wl.is_null() {
            mode_tree_set_current((*data).data, wl.expose_provenance() as u64);
        }
        return Key::from_char('\r');
    }
    if (*item)
        .r#type
        .0
        == window_tree_type::WINDOW_TREE_WINDOW.0
    {
        if wl.is_null() {
            return Key::NONE;
        }
        mode_tree_expand_current((*data).data);
        r#loop = 0 as u32;
        let winlink = &*wl;
        let window_pointer = winlink.window();
        wp = crate::mux::window::window_pane_first(window_pointer);
        while !wp.is_null() {
            if r#loop == (*data).start + x {
                break;
            }
            r#loop = r#loop + 1;
            wp = crate::mux::window::window_pane_next(window_pointer, wp);
        }
        if !wp.is_null() {
            mode_tree_set_current((*data).data, wp.expose_provenance() as u64);
        }
        return Key::from_char('\r');
    }
    return Key::NONE;
}
unsafe fn window_tree_key(
    mut wme: *mut window_mode_entry,
    data: *mut window_tree_modedata,
    mut c: *mut client,
    mut key: Key,
    mut m: *mut MouseEvent,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut item: *mut window_tree_itemdata = ptr::null_mut();
    let mut new_item: *mut window_tree_itemdata = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut target_state = cmd_find_state::default();
    let mut finished: i32 = 0;
    let mut tagged: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut idx: u32 = 0;
    let mut ns: *mut session = ptr::null_mut();
    let mut nwl: *mut winlink = ptr::null_mut();
    let mut nwp: *mut window_pane = ptr::null_mut();
    item = mode_tree_get_current((*data).data).tree();
    finished = mode_tree_key((*data).data, c, &raw mut key, m, &raw mut x, &raw mut y);
    loop {
        new_item = mode_tree_get_current((*data).data).tree();
        if item != new_item {
            item = new_item;
            (*data).offset = 0 as i32;
        }
        if !(key.is_mouse() && !m.is_null()) {
            break;
        }
        key = window_tree_mouse(data, key, x, item);
    }
    match u64::from(key) {
        60 => {
            (*data).offset -= 1;
        }
        62 => {
            (*data).offset += 1;
        }
        72 => {
            // SAFETY: the mode data outlives its key handler and only the mode
            // writes its target, which this arm does not.
            let mode_target = &(*data).fs;
            let session = mode_target.session();
            mode_tree_expand((*data).data, session.expose_provenance() as u64);
            let winlink = mode_target.winlink();
            mode_tree_expand((*data).data, winlink.expose_provenance() as u64);
            if mode_tree_set_current(
                (*data).data,
                (*wme)
                    .wp
                    .expose_provenance() as u64,
            ) == 0
            {
                mode_tree_set_current((*data).data, winlink.expose_provenance() as u64);
            }
        }
        109 => {
            window_tree_pull_item(item, &raw mut ns, &raw mut nwl, &raw mut nwp);
            server_set_marked(ns, nwl, nwp);
            mode_tree_build((*data).data);
        }
        77 => {
            server_clear_marked();
            mode_tree_build((*data).data);
        }
        105 => {
            (*data).preview_is_info = ((*data).preview_is_info == 0) as i32;
            if (*data).preview_is_info != 0 {
                mode_tree_view_name((*data).data, b"info\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                mode_tree_view_name((*data).data, b"preview\0".as_ptr() as *const ::core::ffi::c_char);
            }
        }
        120 => {
            window_tree_pull_item(item, &raw mut ns, &raw mut nwl, &raw mut nwp);
            match (*item).r#type {
                window_tree_type::WINDOW_TREE_SESSION => {
                    if !ns.is_null() {
                        xasprintf(
                            &raw mut prompt,
                            b"Kill session %s? \0".as_ptr() as *const ::core::ffi::c_char,
                            (*ns)
                                .name
                                .as_ptr(),
                        );
                    }
                }
                window_tree_type::WINDOW_TREE_WINDOW => {
                    if !nwl.is_null() {
                        xasprintf(
                            &raw mut prompt,
                            b"Kill window %u? \0".as_ptr() as *const ::core::ffi::c_char,
                            (*nwl).idx,
                        );
                    }
                }
                window_tree_type::WINDOW_TREE_PANE => {
                    if !(nwp.is_null() || window_pane_index(nwp, &raw mut idx) != 0 as i32) {
                        xasprintf(
                            &raw mut prompt,
                            b"Kill pane %u? \0".as_ptr() as *const ::core::ffi::c_char,
                            idx,
                        );
                    }
                }
                window_tree_type::WINDOW_TREE_NONE | _ => {}
            }
            if !prompt.is_null() {
                (*data).references += 1;
                mode_tree_set_prompt(
                    (*data).data,
                    c,
                    prompt,
                    b"\0".as_ptr() as *const ::core::ffi::c_char,
                    prompt_type::PROMPT_TYPE_COMMAND,
                    PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                    Box::new(move |c, s, key| window_tree_kill_current_callback(c, data, s, key)),
                    Some(Box::new(move || window_tree_command_free(data))),
                );
                free(prompt as *mut ::core::ffi::c_void);
            }
        }
        88 => {
            tagged = mode_tree_count_tagged((*data).data);
            if tagged != 0 as u32 {
                xasprintf(&raw mut prompt, b"Kill %u tagged? \0".as_ptr() as *const ::core::ffi::c_char, tagged);
                (*data).references += 1;
                mode_tree_set_prompt(
                    (*data).data,
                    c,
                    prompt,
                    b"\0".as_ptr() as *const ::core::ffi::c_char,
                    prompt_type::PROMPT_TYPE_COMMAND,
                    PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                    Box::new(move |c, s, key| window_tree_kill_tagged_callback(c, data, s, key)),
                    Some(Box::new(move || window_tree_command_free(data))),
                );
                free(prompt as *mut ::core::ffi::c_void);
            }
        }
        58 => {
            tagged = mode_tree_count_tagged((*data).data);
            if tagged != 0 as u32 {
                xasprintf(&raw mut prompt, b"(%u tagged) \0".as_ptr() as *const ::core::ffi::c_char, tagged);
            } else {
                xasprintf(&raw mut prompt, b"(current) \0".as_ptr() as *const ::core::ffi::c_char);
            }
            (*data).references += 1;
            mode_tree_set_prompt(
                (*data).data,
                c,
                prompt,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                prompt_type::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
                Box::new(move |c, s, key| window_tree_command_callback(c, data, s, key)),
                Some(Box::new(move || window_tree_command_free(data))),
            );
            free(prompt as *mut ::core::ffi::c_void);
        }
        13 => {
            name = window_tree_get_target(item, &mut target_state);
            if !name.is_null() {
                mode_tree_run_command(c, ptr::null_mut(), (*data).command, name);
            }
            finished = 1 as i32;
            free(name as *mut ::core::ffi::c_void);
        }
        _ => {}
    }
    if finished != 0 {
        window_pane_reset_mode(wp);
    } else {
        mode_tree_draw((*data).data);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    };
}

#[cfg(test)]
mod tests {
    use super::{preview_columns, preview_window};

    #[test]
    fn tiny_screen_drops_arrows() {
        let columns = preview_columns(1, 1, true, true);
        assert!(!columns.left);
        assert!(!columns.right);
        assert_eq!(columns.each, 1);
    }

    #[test]
    fn arrows_are_dropped_before_the_gutter_is_subtracted() {
        // sx == 5 with both arrows: C clears the arrows (sx <= 6) and divides 5, not 5 - 6.
        let columns = preview_columns(5, 1, true, true);
        assert!(!columns.left);
        assert!(!columns.right);
        assert_eq!(columns.each, 5);
        assert_eq!(columns.remaining, 0);
    }

    #[test]
    fn both_arrows_keep_a_six_column_gutter_when_it_fits() {
        let columns = preview_columns(60, 2, true, true);
        assert!(columns.left);
        assert!(columns.right);
        assert_eq!(columns.each, 27);
        assert_eq!(columns.remaining, 0);
    }

    #[test]
    fn negative_scroll_is_applied_without_wrapping() {
        // total 20, sx 200 -> visible 8. current 10 is in the middle, start 6.
        // offset -2 stays in range. C's `start += (u32)offset` wraps to the same 4.
        let window = preview_window(200, 20, 10, -2);
        assert_eq!(window.offset, -2);
        assert_eq!(window.start, 4);
        assert_eq!(window.end, 12);
    }
}

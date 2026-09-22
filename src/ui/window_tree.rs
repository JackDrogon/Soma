pub use crate::app::server_client::{client, mouse_event};
pub use crate::command::arguments::args;
pub use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_append;
use crate::command::cmd_queue::cmdq_get_callback1;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
use crate::format::draw::{format_draw, style_ranges};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_defaults, format_expand, format_free, format_single,
    format_true,
};
pub use crate::mux::session::session;
use crate::mux::session::{
    session_find_by_id, session_group, session_group_contains, session_group_synchronize_from,
};
use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{
    window, window_mode, window_mode_entry, window_pane, winlink, winlinks,
};
use crate::mux::{PaneId, SessionId};
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::screen::screen;
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::screen_write::screen_write_puts;
use crate::terminal::style::style_apply;
pub use crate::ui::menu::{box_lines, menu_item};
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
pub use crate::ui::sort::{sort_criteria, sort_order};
use crate::ui::sort::{
    sort_get_panes_window, sort_get_sessions, sort_get_winlinks_session,
    sort_would_window_tree_swap,
};

pub use crate::ui::mode_tree::mode_tree_data;

pub use crate::ui::mode_tree::mode_tree_item;
use crate::ui::mode_tree::{
    mode_tree_each_tagged, mode_tree_key, mode_tree_run_command, mode_tree_set_prompt,
    mode_tree_start,
};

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
    unsafe fn format_width(_: *const ::core::ffi::c_char) -> u_int;
    unsafe fn format_trim_left(_: *const ::core::ffi::c_char, _: u_int)
    -> *mut ::core::ffi::c_char;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_winlink_pane(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    );
    unsafe fn key_string_lookup_string(_: *const ::core::ffi::c_char) -> key_code;
    unsafe fn server_set_marked(_: *mut session, _: *mut winlink, _: *mut window_pane);
    unsafe fn server_clear_marked();
    unsafe fn server_redraw_session_group(_: *mut session);
    unsafe fn server_kill_pane(_: *mut window_pane);
    unsafe fn server_kill_window(_: *mut window, _: ::core::ffi::c_int);
    unsafe fn server_renumber_all();
    unsafe fn server_destroy_session(_: *mut session);
    unsafe fn recalculate_sizes();
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_putc(_: *mut screen_write_ctx, _: *const grid_cell, _: u_char);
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
    unsafe fn screen_write_box(
        _: *mut screen_write_ctx,
        _: u_int,
        _: u_int,
        _: box_lines,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn screen_write_preview(_: *mut screen_write_ctx, _: *mut screen, _: u_int, _: u_int);
    unsafe fn screen_write_clearcharacter(_: *mut screen_write_ctx, _: u_int, _: u_int);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn winlinks_RB_NEXT(_: *mut winlink) -> *mut winlink;
    unsafe fn winlinks_RB_MINMAX(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn winlink_find_by_index(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn winlink_count(_: *mut winlinks) -> u_int;
    unsafe fn window_has_pane(_: *mut window, _: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_pane_index(_: *mut window_pane, _: *mut u_int) -> ::core::ffi::c_int;
    unsafe fn window_count_panes(_: *mut window, _: ::core::ffi::c_int) -> u_int;
    unsafe fn window_pane_reset_mode(_: *mut window_pane);
    unsafe fn mode_tree_count_tagged(_: *mut mode_tree_data) -> u_int;
    unsafe fn mode_tree_get_current(_: *mut mode_tree_data) -> *mut ::core::ffi::c_void;
    unsafe fn mode_tree_expand_current(_: *mut mode_tree_data);
    unsafe fn mode_tree_expand(_: *mut mode_tree_data, _: uint64_t);
    unsafe fn mode_tree_set_current(_: *mut mode_tree_data, _: uint64_t) -> ::core::ffi::c_int;
    unsafe fn mode_tree_zoom(_: *mut mode_tree_data, _: *mut args);
    unsafe fn mode_tree_build(_: *mut mode_tree_data);
    unsafe fn mode_tree_free(_: *mut mode_tree_data);
    unsafe fn mode_tree_resize(_: *mut mode_tree_data, _: u_int, _: u_int);
    unsafe fn mode_tree_add(
        _: *mut mode_tree_data,
        _: *mut mode_tree_item,
        _: *mut ::core::ffi::c_void,
        _: uint64_t,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut mode_tree_item;
    unsafe fn mode_tree_view_name(_: *mut mode_tree_data, _: *const ::core::ffi::c_char);
    unsafe fn mode_tree_align(_: *mut mode_tree_item, _: ::core::ffi::c_int);
    unsafe fn mode_tree_remove(_: *mut mode_tree_data, _: *mut mode_tree_item);
    unsafe fn mode_tree_draw(_: *mut mode_tree_data);
    unsafe fn session_destroy(
        _: *mut session,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn session_set_current(_: *mut session, _: *mut winlink) -> ::core::ffi::c_int;
    unsafe fn osdep_get_name(
        _: ::core::ffi::c_int,
        _: *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
}
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::{key_code, key_code_type};
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strstr, tolower};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, u_short, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_tree_modedata {
    pub wp: *mut window_pane,
    pub dead: ::core::ffi::c_int,
    pub references: ::core::ffi::c_int,
    pub data: *mut mode_tree_data,
    pub format: *mut ::core::ffi::c_char,
    pub key_format: *mut ::core::ffi::c_char,
    pub command: *mut ::core::ffi::c_char,
    pub squash_groups: ::core::ffi::c_int,
    pub hide_preview_this_pane: ::core::ffi::c_int,
    pub preview_is_info: ::core::ffi::c_int,
    pub prompt_flags: ::core::ffi::c_int,
    pub item_list: *mut *mut window_tree_itemdata,
    pub item_size: u_int,
    pub entered: *const ::core::ffi::c_char,
    pub fs: cmd_find_state,
    pub r#type: window_tree_type,
    pub offset: ::core::ffi::c_int,
    pub left: ::core::ffi::c_int,
    pub right: ::core::ffi::c_int,
    pub start: u_int,
    pub end: u_int,
    pub each: u_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_tree_type(pub ::core::ffi::c_uint);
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
    pub session: ::core::ffi::c_int,
    pub winlink: ::core::ffi::c_int,
    pub pane: ::core::ffi::c_int,
}
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_SINGLE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_NOFORMAT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PROMPT_ACCEPT: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const FORMAT_PANE: ::core::ffi::c_uint = 0x80000000 as ::core::ffi::c_uint;
pub const FORMAT_WINDOW: ::core::ffi::c_uint = 0x40000000 as ::core::ffi::c_uint;
pub const WINDOW_TREE_DEFAULT_COMMAND: [::core::ffi::c_char; 23] = unsafe {
    ::core::mem::transmute::<[u8; 23], [::core::ffi::c_char; 23]>(*b"switch-client -Zt '%%'\0")
};
pub const WINDOW_TREE_DEFAULT_FORMAT: [::core::ffi::c_char; 582] = unsafe {
    ::core::mem::transmute::<
        [u8; 582],
        [::core::ffi::c_char; 582],
    >(
        *b"#{?pane_format,#{?pane_marked,#[fg=thememagenta],}#{?pane_floating_flag,#[underscore],}#{pane_current_command}#[fg=themelightgrey]#{pane_flags}#{?#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}},: \"#{pane_title}\",},window_format,#{?window_marked_flag,#[fg=thememagenta],}#{window_name}#[fg=themelightgrey]#{window_flags}#{?#{&&:#{==:#{window_panes},1},#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}}},: \"#{pane_title}\",},#[fg=themelightgrey]#{session_windows} windows#{?session_grouped, (group #{session_group}: #{session_group_list}),}#{?session_attached, (attached),}}\0",
    )
};
pub const WINDOW_TREE_DEFAULT_KEY_FORMAT: [::core::ffi::c_char; 83] = unsafe {
    ::core::mem::transmute::<[u8; 83], [::core::ffi::c_char; 83]>(
        *b"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}\0",
    )
};
static mut window_tree_menu_items: [menu_item; 13] = [
    menu_item {
        name: b"Select\0".as_ptr() as *const ::core::ffi::c_char,
        key: '\r' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Expand\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Mark\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'm' as key_code,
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
        name: b"Kill\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'x' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Kill Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'X' as key_code,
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
pub static mut window_tree_mode: window_mode = window_mode {
    name: b"tree-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: WINDOW_TREE_DEFAULT_FORMAT.as_ptr(),
    flags: 0,
    init: Some(
        window_tree_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_tree_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_tree_resize as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: Some(window_tree_update as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    style_changed: None,
    key: Some(
        window_tree_key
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
    *wp = ::core::ptr::null_mut::<window_pane>();
    *wlp = ::core::ptr::null_mut::<winlink>();
    *sp = session_find_by_id(SessionId::new((*item).session as u_int));
    if (*sp).is_null() {
        return;
    }
    if (*item).r#type.0 == window_tree_type::WINDOW_TREE_SESSION.0 {
        *wlp = (**sp).curw;
        *wp = (*(**wlp).window).active;
        return;
    }
    *wlp = winlink_find_by_index(&raw mut (**sp).windows, (*item).winlink);
    if (*wlp).is_null() {
        *sp = ::core::ptr::null_mut::<session>();
        return;
    }
    if (*item).r#type.0 == window_tree_type::WINDOW_TREE_WINDOW.0 {
        *wp = (*(**wlp).window).active;
        return;
    }
    *wp = window_pane_find_by_id(PaneId::new((*item).pane as u_int));
    if window_has_pane((**wlp).window, *wp) == 0 {
        *wp = ::core::ptr::null_mut::<window_pane>();
    }
    if (*wp).is_null() {
        *sp = ::core::ptr::null_mut::<session>();
        *wlp = ::core::ptr::null_mut::<winlink>();
        return;
    }
}
unsafe extern "C" fn window_tree_add_item(
    mut data: *mut window_tree_modedata,
) -> *mut window_tree_itemdata {
    let mut item: *mut window_tree_itemdata = ::core::ptr::null_mut::<window_tree_itemdata>();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut window_tree_itemdata>(),
    ) as *mut *mut window_tree_itemdata;
    let c2rust_fresh3 = (*data).item_size;
    (*data).item_size = (*data).item_size.wrapping_add(1);
    let c2rust_lvalue_ptr = &raw mut *(*data).item_list.offset(c2rust_fresh3 as isize);
    *c2rust_lvalue_ptr = xcalloc(1 as size_t, ::core::mem::size_of::<window_tree_itemdata>())
        as *mut window_tree_itemdata;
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
    mut modedata: *mut ::core::ffi::c_void,
    mut parent: *mut mode_tree_item,
) {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut item: *mut window_tree_itemdata = ::core::ptr::null_mut::<window_tree_itemdata>();
    let mut mti: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: u_int = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    window_pane_index(wp, &raw mut idx);
    item = window_tree_add_item(data);
    (*item).r#type = window_tree_type::WINDOW_TREE_PANE;
    (*item).session = (*s).id.get() as ::core::ffi::c_int;
    (*item).winlink = (*wl).idx;
    (*item).pane = (*wp).id.get() as ::core::ffi::c_int;
    ft = format_create(
        (*wp).model.expect("tree mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        (FORMAT_PANE | (*wp).id.get()) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    format_defaults(ft, ::core::ptr::null_mut::<client>(), s, wl, wp);
    text = format_expand(ft, (*data).format);
    xasprintf(
        &raw mut name,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        idx,
    );
    format_free(ft);
    mti = mode_tree_add(
        (*data).data,
        parent,
        item as *mut ::core::ffi::c_void,
        wp.expose_provenance() as uint64_t,
        name,
        text,
        -1 as ::core::ffi::c_int,
    ) as *mut mode_tree_item;
    free(text as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    mode_tree_align(mti, 1 as ::core::ffi::c_int);
}
unsafe extern "C" fn window_tree_filter_pane(
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut filter: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut result: ::core::ffi::c_int = 0;
    if filter.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    cp = format_single(
        (*wp).model.expect("tree mode pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        filter,
        ::core::ptr::null_mut::<client>(),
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
    mut modedata: *mut ::core::ffi::c_void,
    mut sort_crit: *mut sort_criteria,
    mut parent: *mut mode_tree_item,
    mut filter: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut item: *mut window_tree_itemdata = ::core::ptr::null_mut::<window_tree_itemdata>();
    let mut mti: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    let mut n: u_int = 0;
    let mut i: u_int = 0;
    let mut found: u_int = 0;
    let mut expanded: ::core::ffi::c_int = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut tag: uint64_t = FORMAT_NONE as uint64_t;
    item = window_tree_add_item(data);
    (*item).r#type = window_tree_type::WINDOW_TREE_WINDOW;
    (*item).session = (*s).id.get() as ::core::ffi::c_int;
    (*item).winlink = (*wl).idx;
    (*item).pane = -1 as ::core::ffi::c_int;
    if !(*wl).window.is_null() && !(*(*wl).window).active.is_null() {
        tag = (FORMAT_PANE | (*(*(*wl).window).active).id.get()) as uint64_t;
    }
    ft = format_create(
        (*(*data).wp)
            .model
            .expect("tree mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        tag as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        s,
        wl,
        ::core::ptr::null_mut::<window_pane>(),
    );
    text = format_expand(ft, (*data).format);
    xasprintf(
        &raw mut name,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).idx,
    );
    format_free(ft);
    if (*data).r#type.0 == window_tree_type::WINDOW_TREE_SESSION.0
        || (*data).r#type.0 == window_tree_type::WINDOW_TREE_WINDOW.0
    {
        expanded = 0 as ::core::ffi::c_int;
    } else {
        expanded = 1 as ::core::ffi::c_int;
    }
    mti = mode_tree_add(
        (*data).data,
        parent,
        item as *mut ::core::ffi::c_void,
        wl.expose_provenance() as uint64_t,
        name,
        text,
        expanded,
    ) as *mut mode_tree_item;
    free(text as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    mode_tree_align(mti, 1 as ::core::ffi::c_int);
    l = sort_get_panes_window((*wl).window, &raw mut n, sort_crit);
    found = 0 as u_int;
    i = 0 as u_int;
    while i < n {
        if window_tree_filter_pane(s, wl, *l.offset(i as isize), filter) != 0 {
            found = found.wrapping_add(1);
            if !((*data).hide_preview_this_pane != 0 && *l.offset(i as isize) == (*data).wp) {
                window_tree_build_pane(s, wl, *l.offset(i as isize), modedata, mti);
            }
        }
        i = i.wrapping_add(1);
    }
    if found == 0 as u_int {
        window_tree_free_item(item);
        (*data).item_size = (*data).item_size.wrapping_sub(1);
        mode_tree_remove((*data).data, mti);
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_tree_build_session(
    mut s: *mut session,
    mut modedata: *mut ::core::ffi::c_void,
    mut sort_crit: *mut sort_criteria,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut item: *mut window_tree_itemdata = ::core::ptr::null_mut::<window_tree_itemdata>();
    let mut mti: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut wl: *mut winlink = (*s).curw;
    let mut l: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    let mut n: u_int = 0;
    let mut i: u_int = 0;
    let mut empty: u_int = 0;
    let mut expanded: ::core::ffi::c_int = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut tag: uint64_t = FORMAT_NONE as uint64_t;
    item = window_tree_add_item(data);
    (*item).r#type = window_tree_type::WINDOW_TREE_SESSION;
    (*item).session = (*s).id.get() as ::core::ffi::c_int;
    (*item).winlink = -1 as ::core::ffi::c_int;
    (*item).pane = -1 as ::core::ffi::c_int;
    if !wl.is_null() && !(*wl).window.is_null() && !(*(*wl).window).active.is_null() {
        tag = (FORMAT_PANE | (*(*(*wl).window).active).id.get()) as uint64_t;
    }
    ft = format_create(
        (*(*data).wp)
            .model
            .expect("tree mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        tag as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        s,
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    text = format_expand(ft, (*data).format);
    format_free(ft);
    if (*data).r#type.0 == window_tree_type::WINDOW_TREE_SESSION.0 {
        expanded = 0 as ::core::ffi::c_int;
    } else {
        expanded = 1 as ::core::ffi::c_int;
    }
    mti = mode_tree_add(
        (*data).data,
        ::core::ptr::null_mut::<mode_tree_item>(),
        item as *mut ::core::ffi::c_void,
        s.expose_provenance() as uint64_t,
        (*s).name,
        text,
        expanded,
    ) as *mut mode_tree_item;
    free(text as *mut ::core::ffi::c_void);
    l = sort_get_winlinks_session(s, &raw mut n, sort_crit);
    empty = 0 as u_int;
    i = 0 as u_int;
    while i < n {
        if window_tree_build_window(s, *l.offset(i as isize), modedata, sort_crit, mti, filter) == 0
        {
            empty = empty.wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    if empty == n {
        window_tree_free_item(item);
        (*data).item_size = (*data).item_size.wrapping_sub(1);
        mode_tree_remove((*data).data, mti);
    }
}
unsafe extern "C" fn window_tree_build(
    mut modedata: *mut ::core::ffi::c_void,
    mut sort_crit: *mut sort_criteria,
    mut tag: *mut uint64_t,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut squash_groups: ::core::ffi::c_int = (*data).squash_groups;
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut l: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut current: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut n: u_int = 0;
    let mut i: u_int = 0;
    current = session_group_contains((*data).fs.s);
    i = 0 as u_int;
    while i < (*data).item_size {
        window_tree_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ::core::ptr::null_mut::<*mut window_tree_itemdata>();
    (*data).item_size = 0 as u_int;
    l = sort_get_sessions(&raw mut n, sort_crit);
    if n == 0 as u_int {
        return;
    }
    i = 0 as u_int;
    while i < n {
        s = *l.offset(i as isize);
        's_50: {
            if squash_groups != 0 && {
                sg = session_group_contains(s);
                !sg.is_null()
            } {
                if sg == current && s != (*data).fs.s
                    || sg != current && s != (*sg).sessions.tqh_first
                {
                    break 's_50;
                }
            }
            window_tree_build_session(s, modedata, sort_crit, filter);
        }
        i = i.wrapping_add(1);
    }
    match (*data).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            *tag = (*data).fs.s.expose_provenance() as uint64_t;
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            *tag = (*data).fs.wl.expose_provenance() as uint64_t;
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if window_count_panes((*(*data).fs.wl).window, 1 as ::core::ffi::c_int) == 1 as u_int {
                *tag = (*data).fs.wl.expose_provenance() as uint64_t;
            } else {
                *tag = (*data).fs.wp.expose_provenance() as uint64_t;
            }
        }
        window_tree_type::WINDOW_TREE_NONE | _ => {}
    };
}
unsafe extern "C" fn window_tree_draw_label(
    mut ctx: *mut screen_write_ctx,
    mut px: u_int,
    mut py: u_int,
    mut sx: u_int,
    mut sy: u_int,
    mut border_gc: *const grid_cell,
    mut label_gc: *const grid_cell,
    mut label: *const ::core::ffi::c_char,
) {
    let mut width: u_int = 0;
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut new_label: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if sx < 5 as u_int || sy < 3 as u_int {
        return;
    }
    width = format_width(label);
    if width > sx.wrapping_sub(4 as u_int) {
        new_label = format_trim_left(label, sx.wrapping_sub(4 as u_int));
        label = new_label;
        width = format_width(new_label);
    }
    if width == 0 as u_int {
        return;
    }
    ox = sx
        .wrapping_sub(width)
        .wrapping_add(1 as u_int)
        .wrapping_div(2 as u_int);
    oy = sy.wrapping_add(1 as u_int).wrapping_div(2 as u_int);
    screen_write_cursormove(
        ctx,
        px.wrapping_add(ox).wrapping_sub(2 as u_int) as ::core::ffi::c_int,
        py.wrapping_add(oy).wrapping_sub(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_box(
        ctx,
        width.wrapping_add(4 as u_int),
        3 as u_int,
        box_lines::BOX_LINES_DEFAULT,
        border_gc,
        ::core::ptr::null::<::core::ffi::c_char>(),
    );
    screen_write_cursormove(
        ctx,
        px.wrapping_add(ox).wrapping_sub(1 as u_int) as ::core::ffi::c_int,
        py.wrapping_add(oy) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_clearcharacter(
        ctx,
        width.wrapping_add(2 as u_int),
        (*border_gc).bg as u_int,
    );
    screen_write_cursormove(
        ctx,
        px.wrapping_add(ox) as ::core::ffi::c_int,
        py.wrapping_add(oy) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    format_draw(
        ctx,
        label_gc,
        width,
        label,
        ::core::ptr::null_mut::<style_ranges>(),
        0 as ::core::ffi::c_int,
    );
    free(new_label as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_tree_border_cell(
    mut gc: *mut grid_cell,
    mut oo: *mut options,
    mut ft: *mut format_tree,
) {
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    style_apply(
        gc,
        oo,
        b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
}
unsafe extern "C" fn window_tree_draw_session(
    mut data: *mut window_tree_modedata,
    mut s: *mut session,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut cx: u_int = (*(*ctx).s).cx;
    let mut cy: u_int = (*(*ctx).s).cy;
    let mut r#loop: u_int = 0;
    let mut total: u_int = 0;
    let mut visible: u_int = 0;
    let mut each: u_int = 0;
    let mut width: u_int = 0;
    let mut offset: u_int = 0;
    let mut current: u_int = 0;
    let mut start: u_int = 0;
    let mut end: u_int = 0;
    let mut remaining: u_int = 0;
    let mut i: u_int = 0;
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
    let mut label_gc: grid_cell = grid_cell {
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
    let mut left: ::core::ffi::c_int = 0;
    let mut right: ::core::ffi::c_int = 0;
    let mut label: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut format: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    total = winlink_count(&raw mut (*s).windows);
    if sx.wrapping_div(total) < 24 as u_int {
        visible = sx.wrapping_div(24 as u_int);
        if visible == 0 as u_int {
            visible = 1 as u_int;
        }
    } else {
        visible = total;
    }
    current = 0 as u_int;
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        if wl == (*s).curw {
            break;
        }
        current = current.wrapping_add(1);
        wl = winlinks_RB_NEXT(wl);
    }
    if current < visible {
        start = 0 as u_int;
        end = visible;
    } else if current >= total.wrapping_sub(visible) {
        start = total.wrapping_sub(visible);
        end = total;
    } else {
        start = current.wrapping_sub(visible.wrapping_div(2 as u_int));
        end = start.wrapping_add(visible);
    }
    if (*data).offset < -(start as ::core::ffi::c_int) {
        (*data).offset = -(start as ::core::ffi::c_int);
    }
    if (*data).offset > total.wrapping_sub(end) as ::core::ffi::c_int {
        (*data).offset = total.wrapping_sub(end) as ::core::ffi::c_int;
    }
    start = start.wrapping_add((*data).offset as u_int);
    end = end.wrapping_add((*data).offset as u_int);
    left = (start != 0 as u_int) as ::core::ffi::c_int;
    right = (end != total) as ::core::ffi::c_int;
    if left != 0 && right != 0 && sx <= 6 as u_int || (left != 0 || right != 0) && sx <= 3 as u_int
    {
        right = 0 as ::core::ffi::c_int;
        left = right;
    }
    if left != 0 && right != 0 {
        each = sx.wrapping_sub(6 as u_int).wrapping_div(visible);
        remaining = sx
            .wrapping_sub(6 as u_int)
            .wrapping_sub(visible.wrapping_mul(each));
    } else if left != 0 || right != 0 {
        each = sx.wrapping_sub(3 as u_int).wrapping_div(visible);
        remaining = sx
            .wrapping_sub(3 as u_int)
            .wrapping_sub(visible.wrapping_mul(each));
    } else {
        each = sx.wrapping_div(visible);
        remaining = sx.wrapping_sub(visible.wrapping_mul(each));
    }
    if each == 0 as u_int {
        return;
    }
    window_tree_border_cell(
        &raw mut gc,
        (*(*(*data).wp).window).options,
        ::core::ptr::null_mut::<format_tree>(),
    );
    if left != 0 {
        (*data).left = cx.wrapping_add(2 as u_int) as ::core::ffi::c_int;
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(2 as u_int) as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_vline(
            ctx,
            sy,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            &raw mut gc,
        );
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(sy.wrapping_div(2 as u_int)) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b"<"));
    } else {
        (*data).left = -1 as ::core::ffi::c_int;
    }
    if right != 0 {
        (*data).right = cx.wrapping_add(sx).wrapping_sub(3 as u_int) as ::core::ffi::c_int;
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(sx).wrapping_sub(3 as u_int) as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_vline(
            ctx,
            sy,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            &raw mut gc,
        );
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(sx).wrapping_sub(1 as u_int) as ::core::ffi::c_int,
            cy.wrapping_add(sy.wrapping_div(2 as u_int)) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b">"));
    } else {
        (*data).right = -1 as ::core::ffi::c_int;
    }
    (*data).start = start;
    (*data).end = end;
    (*data).each = each;
    r#loop = 0 as u_int;
    i = r#loop;
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        if r#loop == end {
            break;
        }
        if r#loop < start {
            r#loop = r#loop.wrapping_add(1);
        } else {
            w = (*wl).window;
            oo = (*w).options;
            ft = format_create(
                (*(*data).wp)
                    .model
                    .expect("tree mode pane has no core owner"),
                ::core::ptr::null_mut::<client>(),
                ::core::ptr::null_mut::<cmdq_item>(),
                (FORMAT_WINDOW | (*w).id.get()) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            format_defaults(
                ft,
                ::core::ptr::null_mut::<client>(),
                s,
                wl,
                ::core::ptr::null_mut::<window_pane>(),
            );
            window_tree_border_cell(&raw mut gc, oo, ft);
            memcpy(
                &raw mut label_gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            style_apply(
                &raw mut label_gc,
                oo,
                b"tree-mode-preview-style\0".as_ptr() as *const ::core::ffi::c_char,
                ft,
            );
            label_gc.bg = gc.bg;
            if left != 0 {
                offset = (3 as u_int).wrapping_add(i.wrapping_mul(each));
            } else {
                offset = i.wrapping_mul(each);
            }
            if r#loop == end.wrapping_sub(1 as u_int) {
                width = each.wrapping_add(remaining);
            } else {
                width = each.wrapping_sub(1 as u_int);
            }
            screen_write_cursormove(
                ctx,
                cx.wrapping_add(offset) as ::core::ffi::c_int,
                cy as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            screen_write_preview(ctx, &raw mut (*(*w).active).base, width, sy);
            format = options_get_string(
                oo,
                b"tree-mode-preview-format\0".as_ptr() as *const ::core::ffi::c_char,
            );
            if *format as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                label = format_expand(ft, format);
                if *label as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                    window_tree_draw_label(
                        ctx,
                        cx.wrapping_add(offset),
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
            if r#loop != end.wrapping_sub(1 as u_int) {
                screen_write_cursormove(
                    ctx,
                    cx.wrapping_add(offset).wrapping_add(width) as ::core::ffi::c_int,
                    cy as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                screen_write_vline(
                    ctx,
                    sy,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    &raw mut gc,
                );
            }
            r#loop = r#loop.wrapping_add(1);
            i = i.wrapping_add(1);
        }
        wl = winlinks_RB_NEXT(wl);
    }
}
unsafe extern "C" fn window_tree_draw_window(
    mut data: *mut window_tree_modedata,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut w: *mut window = (*wl).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut cx: u_int = (*(*ctx).s).cx;
    let mut cy: u_int = (*(*ctx).s).cy;
    let mut r#loop: u_int = 0;
    let mut total: u_int = 0;
    let mut visible: u_int = 0;
    let mut each: u_int = 0;
    let mut width: u_int = 0;
    let mut offset: u_int = 0;
    let mut current: u_int = 0;
    let mut start: u_int = 0;
    let mut end: u_int = 0;
    let mut remaining: u_int = 0;
    let mut i: u_int = 0;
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
    let mut label_gc: grid_cell = grid_cell {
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
    let mut left: ::core::ffi::c_int = 0;
    let mut right: ::core::ffi::c_int = 0;
    let mut label: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut format: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    total = window_count_panes(w, 1 as ::core::ffi::c_int);
    if (*data).hide_preview_this_pane != 0 && (*(*data).wp).window == w {
        total = total.wrapping_sub(1);
    }
    if total == 0 as u_int {
        return;
    }
    if sx.wrapping_div(total) < 24 as u_int {
        visible = sx.wrapping_div(24 as u_int);
        if visible == 0 as u_int {
            visible = 1 as u_int;
        }
    } else {
        visible = total;
    }
    current = 0 as u_int;
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if !((*data).hide_preview_this_pane != 0 && wp == (*data).wp) {
            if wp == (*w).active {
                break;
            }
            current = current.wrapping_add(1);
        }
        wp = (*wp).entry.tqe_next;
    }
    if current < visible {
        start = 0 as u_int;
        end = visible;
    } else if current >= total.wrapping_sub(visible) {
        start = total.wrapping_sub(visible);
        end = total;
    } else {
        start = current.wrapping_sub(visible.wrapping_div(2 as u_int));
        end = start.wrapping_add(visible);
    }
    if (*data).offset < -(start as ::core::ffi::c_int) {
        (*data).offset = -(start as ::core::ffi::c_int);
    }
    if (*data).offset > total.wrapping_sub(end) as ::core::ffi::c_int {
        (*data).offset = total.wrapping_sub(end) as ::core::ffi::c_int;
    }
    start = start.wrapping_add((*data).offset as u_int);
    end = end.wrapping_add((*data).offset as u_int);
    left = (start != 0 as u_int) as ::core::ffi::c_int;
    right = (end != total) as ::core::ffi::c_int;
    if left != 0 && right != 0 && sx <= 6 as u_int || (left != 0 || right != 0) && sx <= 3 as u_int
    {
        right = 0 as ::core::ffi::c_int;
        left = right;
    }
    if left != 0 && right != 0 {
        each = sx.wrapping_sub(6 as u_int).wrapping_div(visible);
        remaining = sx
            .wrapping_sub(6 as u_int)
            .wrapping_sub(visible.wrapping_mul(each));
    } else if left != 0 || right != 0 {
        each = sx.wrapping_sub(3 as u_int).wrapping_div(visible);
        remaining = sx
            .wrapping_sub(3 as u_int)
            .wrapping_sub(visible.wrapping_mul(each));
    } else {
        each = sx.wrapping_div(visible);
        remaining = sx.wrapping_sub(visible.wrapping_mul(each));
    }
    if each == 0 as u_int {
        return;
    }
    window_tree_border_cell(
        &raw mut gc,
        (*(*(*data).wp).window).options,
        ::core::ptr::null_mut::<format_tree>(),
    );
    if left != 0 {
        (*data).left = cx.wrapping_add(2 as u_int) as ::core::ffi::c_int;
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(2 as u_int) as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_vline(
            ctx,
            sy,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            &raw mut gc,
        );
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(sy.wrapping_div(2 as u_int)) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b"<"));
    } else {
        (*data).left = -1 as ::core::ffi::c_int;
    }
    if right != 0 {
        (*data).right = cx.wrapping_add(sx).wrapping_sub(3 as u_int) as ::core::ffi::c_int;
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(sx).wrapping_sub(3 as u_int) as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_vline(
            ctx,
            sy,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            &raw mut gc,
        );
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(sx).wrapping_sub(1 as u_int) as ::core::ffi::c_int,
            cy.wrapping_add(sy.wrapping_div(2 as u_int)) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_puts(ctx, &raw mut gc, |out| out.bytes(b">"));
    } else {
        (*data).right = -1 as ::core::ffi::c_int;
    }
    (*data).start = start;
    (*data).end = end;
    (*data).each = each;
    r#loop = 0 as u_int;
    i = r#loop;
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if !((*data).hide_preview_this_pane != 0 && wp == (*data).wp) {
            if r#loop == end {
                break;
            }
            if r#loop < start {
                r#loop = r#loop.wrapping_add(1);
            } else {
                oo = (*wp).options;
                ft = format_create(
                    (*(*data).wp)
                        .model
                        .expect("tree mode pane has no core owner"),
                    ::core::ptr::null_mut::<client>(),
                    ::core::ptr::null_mut::<cmdq_item>(),
                    (FORMAT_PANE | (*wp).id.get()) as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                format_defaults(ft, ::core::ptr::null_mut::<client>(), s, wl, wp);
                window_tree_border_cell(&raw mut gc, oo, ft);
                memcpy(
                    &raw mut label_gc as *mut ::core::ffi::c_void,
                    &raw const grid_default_cell as *const ::core::ffi::c_void,
                    ::core::mem::size_of::<grid_cell>(),
                );
                style_apply(
                    &raw mut label_gc,
                    oo,
                    b"tree-mode-preview-style\0".as_ptr() as *const ::core::ffi::c_char,
                    ft,
                );
                label_gc.bg = gc.bg;
                if left != 0 {
                    offset = (3 as u_int).wrapping_add(i.wrapping_mul(each));
                } else {
                    offset = i.wrapping_mul(each);
                }
                if r#loop == end.wrapping_sub(1 as u_int) {
                    width = each.wrapping_add(remaining);
                } else {
                    width = each.wrapping_sub(1 as u_int);
                }
                screen_write_cursormove(
                    ctx,
                    cx.wrapping_add(offset) as ::core::ffi::c_int,
                    cy as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                screen_write_preview(ctx, &raw mut (*wp).base, width, sy);
                format = options_get_string(
                    oo,
                    b"tree-mode-preview-format\0".as_ptr() as *const ::core::ffi::c_char,
                );
                if *format as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                    label = format_expand(ft, format);
                    if *label as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                        window_tree_draw_label(
                            ctx,
                            cx.wrapping_add(offset),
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
                if r#loop != end.wrapping_sub(1 as u_int) {
                    screen_write_cursormove(
                        ctx,
                        cx.wrapping_add(offset).wrapping_add(width) as ::core::ffi::c_int,
                        cy as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                    screen_write_vline(
                        ctx,
                        sy,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                        &raw mut gc,
                    );
                }
                r#loop = r#loop.wrapping_add(1);
                i = i.wrapping_add(1);
            }
        }
        wp = (*wp).entry.tqe_next;
    }
}
unsafe extern "C" fn window_tree_draw_info(
    mut data: *mut window_tree_modedata,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut item: *mut window_tree_itemdata = itemdata as *mut window_tree_itemdata;
    let mut s: *mut screen = (*ctx).s;
    let mut sp: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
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
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut k: u_int = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut lines: [*const *const ::core::ffi::c_char; 3] =
        [::core::ptr::null::<*const ::core::ffi::c_char>(); 3];
    let mut count: [u_int; 3] = [0; 3];
    let mut n: u_int = 0 as u_int;
    window_tree_pull_item(item, &raw mut sp, &raw mut wl, &raw mut wp);
    if sp.is_null() || wp.is_null() {
        return;
    }
    if (*item).r#type.0 == window_tree_type::WINDOW_TREE_PANE.0 {
        lines[n as usize] = &raw mut window_tree_pane_info_lines as *mut *const ::core::ffi::c_char;
        let c2rust_fresh0 = n;
        n = n.wrapping_add(1);
        count[c2rust_fresh0 as usize] = ::core::mem::size_of::<[*const ::core::ffi::c_char; 8]>()
            .wrapping_div(::core::mem::size_of::<*const ::core::ffi::c_char>())
            as u_int;
    }
    if (*item).r#type.0 == window_tree_type::WINDOW_TREE_PANE.0
        || (*item).r#type.0 == window_tree_type::WINDOW_TREE_WINDOW.0
    {
        lines[n as usize] =
            &raw mut window_tree_window_info_lines as *mut *const ::core::ffi::c_char;
        let c2rust_fresh1 = n;
        n = n.wrapping_add(1);
        count[c2rust_fresh1 as usize] = ::core::mem::size_of::<[*const ::core::ffi::c_char; 6]>()
            .wrapping_div(::core::mem::size_of::<*const ::core::ffi::c_char>())
            as u_int;
    }
    lines[n as usize] = &raw mut window_tree_session_info_lines as *mut *const ::core::ffi::c_char;
    let c2rust_fresh2 = n;
    n = n.wrapping_add(1);
    count[c2rust_fresh2 as usize] = ::core::mem::size_of::<[*const ::core::ffi::c_char; 9]>()
        .wrapping_div(::core::mem::size_of::<*const ::core::ffi::c_char>())
        as u_int;
    ft = format_create(
        (*(*data).wp)
            .model
            .expect("tree mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(ft, ::core::ptr::null_mut::<client>(), sp, wl, wp);
    i = 0 as u_int;
    j = 0 as u_int;
    while j < n {
        if j != 0 as u_int {
            if i == sy {
                break;
            }
            window_tree_border_cell(
                &raw mut gc,
                (*(*(*data).wp).window).options,
                ::core::ptr::null_mut::<format_tree>(),
            );
            screen_write_cursormove(
                ctx,
                cx as ::core::ffi::c_int,
                cy.wrapping_add(i) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            screen_write_hline(
                ctx,
                sx,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                box_lines::BOX_LINES_DEFAULT,
                &raw mut gc,
            );
            if sx > 14 as u_int {
                gc.attr = (gc.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
                screen_write_cursormove(
                    ctx,
                    cx.wrapping_add(14 as u_int) as ::core::ffi::c_int,
                    cy.wrapping_add(i) as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                screen_write_putc(ctx, &raw mut gc, 'n' as u_char);
            }
            i = i.wrapping_add(1);
        }
        k = 0 as u_int;
        while k < count[j as usize] {
            if i == sy {
                break;
            }
            expanded = format_expand(ft, *lines[j as usize].offset(k as isize));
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
            k = k.wrapping_add(1);
        }
        if i == sy {
            break;
        }
        j = j.wrapping_add(1);
    }
    if sx > 14 as u_int && i < sy {
        window_tree_border_cell(
            &raw mut gc,
            (*(*(*data).wp).window).options,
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
unsafe extern "C" fn window_tree_draw(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut item: *mut window_tree_itemdata = itemdata as *mut window_tree_itemdata;
    let mut sp: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    window_tree_pull_item(item, &raw mut sp, &raw mut wl, &raw mut wp);
    if wp.is_null() {
        return;
    }
    if (*data).preview_is_info != 0 {
        window_tree_draw_info(data, item as *mut ::core::ffi::c_void, ctx, sx, sy);
        return;
    }
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            window_tree_draw_session(modedata as *mut window_tree_modedata, sp, ctx, sx, sy);
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            window_tree_draw_window(modedata as *mut window_tree_modedata, sp, wl, ctx, sx, sy);
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if (*data).hide_preview_this_pane == 0 || wp != (*data).wp {
                screen_write_preview(ctx, &raw mut (*wp).base, sx, sy);
            }
        }
        window_tree_type::WINDOW_TREE_NONE | _ => {}
    };
}
unsafe extern "C" fn window_tree_search(
    _modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ss: *const ::core::ffi::c_char,
    mut icase: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut item: *mut window_tree_itemdata = itemdata as *mut window_tree_itemdata;
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut retval: ::core::ffi::c_int = 0;
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_NONE => return 0 as ::core::ffi::c_int,
        window_tree_type::WINDOW_TREE_SESSION => {
            if s.is_null() {
                return 0 as ::core::ffi::c_int;
            }
            if icase != 0 {
                return !strcasestr((*s).name, ss).is_null() as ::core::ffi::c_int;
            }
            return !strstr((*s).name, ss).is_null() as ::core::ffi::c_int;
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            if s.is_null() || wl.is_null() {
                return 0 as ::core::ffi::c_int;
            }
            if icase != 0 {
                return !strcasestr((*(*wl).window).name, ss).is_null() as ::core::ffi::c_int;
            }
            return !strstr((*(*wl).window).name, ss).is_null() as ::core::ffi::c_int;
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if !(s.is_null() || wl.is_null() || wp.is_null()) {
                cmd = osdep_get_name((*wp).fd, &raw mut (*wp).tty as *mut ::core::ffi::c_char);
                if cmd.is_null() || *cmd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                    free(cmd as *mut ::core::ffi::c_void);
                    return 0 as ::core::ffi::c_int;
                }
                if icase != 0 {
                    retval = !strcasestr(cmd, ss).is_null() as ::core::ffi::c_int;
                } else {
                    retval = !strstr(cmd, ss).is_null() as ::core::ffi::c_int;
                }
                free(cmd as *mut ::core::ffi::c_void);
                return retval;
            }
        }
        _ => {}
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_tree_menu(
    mut modedata: *mut ::core::ffi::c_void,
    mut c: *mut client,
    mut key: key_code,
) {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut wp: *mut window_pane = (*data).wp;
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    wme = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).data != modedata {
        return;
    }
    window_tree_key(
        wme,
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        key,
        ::core::ptr::null_mut::<mouse_event>(),
    );
}
unsafe extern "C" fn window_tree_get_key(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut line: u_int,
) -> key_code {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut item: *mut window_tree_itemdata = itemdata as *mut window_tree_itemdata;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: key_code = 0;
    ft = format_create(
        (*(*data).wp)
            .model
            .expect("tree mode pane has no core owner"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    if (*item).r#type.0 == window_tree_type::WINDOW_TREE_SESSION.0 {
        format_defaults(
            ft,
            ::core::ptr::null_mut::<client>(),
            s,
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
    } else if (*item).r#type.0 == window_tree_type::WINDOW_TREE_WINDOW.0 {
        format_defaults(
            ft,
            ::core::ptr::null_mut::<client>(),
            s,
            wl,
            ::core::ptr::null_mut::<window_pane>(),
        );
    } else {
        format_defaults(ft, ::core::ptr::null_mut::<client>(), s, wl, wp);
    }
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
unsafe extern "C" fn window_tree_swap(
    mut cur_itemdata: *mut ::core::ffi::c_void,
    mut other_itemdata: *mut ::core::ffi::c_void,
    mut sort_crit: *mut sort_criteria,
) -> ::core::ffi::c_int {
    let mut cur: *mut window_tree_itemdata = cur_itemdata as *mut window_tree_itemdata;
    let mut other: *mut window_tree_itemdata = other_itemdata as *mut window_tree_itemdata;
    let mut cur_session: *mut session = ::core::ptr::null_mut::<session>();
    let mut other_session: *mut session = ::core::ptr::null_mut::<session>();
    let mut cur_winlink: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut other_winlink: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut cur_window: *mut window = ::core::ptr::null_mut::<window>();
    let mut other_window: *mut window = ::core::ptr::null_mut::<window>();
    let mut cur_pane: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut other_pane: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if (*cur).r#type.0 != (*other).r#type.0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*cur).r#type.0 != window_tree_type::WINDOW_TREE_WINDOW.0 {
        return 0 as ::core::ffi::c_int;
    }
    window_tree_pull_item(
        cur,
        &raw mut cur_session,
        &raw mut cur_winlink,
        &raw mut cur_pane,
    );
    window_tree_pull_item(
        other,
        &raw mut other_session,
        &raw mut other_winlink,
        &raw mut other_pane,
    );
    if cur_session.is_null() || cur_winlink.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if other_session.is_null() || other_winlink.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if cur_session != other_session {
        return 0 as ::core::ffi::c_int;
    }
    if sort_would_window_tree_swap(sort_crit, cur_winlink, other_winlink) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    other_window = (*other_winlink).window;
    if !(*other_winlink).wentry.tqe_next.is_null() {
        (*(*other_winlink).wentry.tqe_next).wentry.tqe_prev = (*other_winlink).wentry.tqe_prev;
    } else {
        (*other_window).winlinks.tqh_last = (*other_winlink).wentry.tqe_prev as *mut *mut winlink;
    }
    *(*other_winlink).wentry.tqe_prev = (*other_winlink).wentry.tqe_next;
    cur_window = (*cur_winlink).window;
    if !(*cur_winlink).wentry.tqe_next.is_null() {
        (*(*cur_winlink).wentry.tqe_next).wentry.tqe_prev = (*cur_winlink).wentry.tqe_prev;
    } else {
        (*cur_window).winlinks.tqh_last = (*cur_winlink).wentry.tqe_prev as *mut *mut winlink;
    }
    *(*cur_winlink).wentry.tqe_prev = (*cur_winlink).wentry.tqe_next;
    (*other_winlink).window = cur_window;
    (*other_winlink).window_key = (*cur_window).key;
    (*other_winlink).wentry.tqe_next = ::core::ptr::null_mut::<winlink>();
    (*other_winlink).wentry.tqe_prev = (*cur_window).winlinks.tqh_last as *mut *mut winlink;
    *(*cur_window).winlinks.tqh_last = other_winlink as *mut winlink;
    (*cur_window).winlinks.tqh_last =
        &raw mut (*other_winlink).wentry.tqe_next as *mut *mut winlink;
    (*cur_winlink).window = other_window;
    (*cur_winlink).window_key = (*other_window).key;
    (*cur_winlink).wentry.tqe_next = ::core::ptr::null_mut::<winlink>();
    (*cur_winlink).wentry.tqe_prev = (*other_window).winlinks.tqh_last as *mut *mut winlink;
    *(*other_window).winlinks.tqh_last = cur_winlink as *mut winlink;
    (*other_window).winlinks.tqh_last =
        &raw mut (*cur_winlink).wentry.tqe_next as *mut *mut winlink;
    if (*cur_session).curw == cur_winlink {
        session_set_current(cur_session, other_winlink);
    } else if (*cur_session).curw == other_winlink {
        session_set_current(cur_session, cur_winlink);
    }
    session_group_synchronize_from(cur_session);
    server_redraw_session_group(cur_session);
    recalculate_sizes();
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_tree_sort(mut sort_crit: *mut sort_criteria) {
    (*sort_crit).order_seq = &raw mut window_tree_order_seq as *mut sort_order;
    if (*sort_crit).order.0 == sort_order::SORT_END.0 {
        (*sort_crit).order = *(*sort_crit).order_seq.offset(0isize);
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
    ::core::ptr::null::<::core::ffi::c_char>(),
];
unsafe extern "C" fn window_tree_help(
    mut width: *mut u_int,
    mut item: *mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 51 as u_int;
    *item = b"item\0".as_ptr() as *const ::core::ffi::c_char;
    return &raw mut window_tree_help_lines as *mut *const ::core::ffi::c_char;
}
unsafe extern "C" fn window_tree_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *mut cmd_find_state,
    mut args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_tree_modedata = ::core::ptr::null_mut::<window_tree_modedata>();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    data = xcalloc(1 as size_t, ::core::mem::size_of::<window_tree_modedata>())
        as *mut window_tree_modedata;
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).wp = wp;
    (*data).references = 1 as ::core::ffi::c_int;
    if args_has(args, 's' as u_char) != 0 {
        (*data).r#type = window_tree_type::WINDOW_TREE_SESSION;
    } else if args_has(args, 'w' as u_char) != 0 {
        (*data).r#type = window_tree_type::WINDOW_TREE_WINDOW;
    } else {
        (*data).r#type = window_tree_type::WINDOW_TREE_PANE;
    }
    memcpy(
        &raw mut (*data).fs as *mut ::core::ffi::c_void,
        fs as *const ::core::ffi::c_void,
        ::core::mem::size_of::<cmd_find_state>(),
    );
    if args.is_null() || args_has(args, 'F' as u_char) == 0 {
        (*data).format = xstrdup(WINDOW_TREE_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u_char));
    }
    if args.is_null() || args_has(args, 'K' as u_char) == 0 {
        (*data).key_format = xstrdup(WINDOW_TREE_DEFAULT_KEY_FORMAT.as_ptr());
    } else {
        (*data).key_format = xstrdup(args_get(args, 'K' as u_char));
    }
    if args.is_null() || args_count(args) == 0 as u_int {
        (*data).command = xstrdup(WINDOW_TREE_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u_int));
    }
    (*data).squash_groups = (args_has(args, 'G' as u_char) == 0) as ::core::ffi::c_int;
    (*data).hide_preview_this_pane = args_has(args, 'h' as u_char);
    if args_has(args, 'y' as u_char) != 0 {
        (*data).prompt_flags = PROMPT_ACCEPT;
    }
    (*data).data = mode_tree_start(
        wp,
        args,
        Some(
            window_tree_build
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut sort_criteria,
                    *mut uint64_t,
                    *const ::core::ffi::c_char,
                ) -> (),
        ),
        Some(
            window_tree_draw
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut screen_write_ctx,
                    u_int,
                    u_int,
                ) -> (),
        ),
        Some(
            window_tree_search
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    ::core::ffi::c_int,
                ) -> ::core::ffi::c_int,
        ),
        Some(
            window_tree_menu
                as unsafe extern "C" fn(*mut ::core::ffi::c_void, *mut client, key_code) -> (),
        ),
        None,
        Some(
            window_tree_get_key
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    u_int,
                ) -> key_code,
        ),
        Some(
            window_tree_swap
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut sort_criteria,
                ) -> ::core::ffi::c_int,
        ),
        Some(window_tree_sort as unsafe extern "C" fn(*mut sort_criteria) -> ()),
        Some(
            window_tree_help
                as unsafe extern "C" fn(
                    *mut u_int,
                    *mut *const ::core::ffi::c_char,
                ) -> *mut *const ::core::ffi::c_char,
        ),
        data as *mut ::core::ffi::c_void,
        &raw const window_tree_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    mode_tree_view_name(
        (*data).data,
        b"preview\0".as_ptr() as *const ::core::ffi::c_char,
    );
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*data).r#type = window_tree_type::WINDOW_TREE_NONE;
    return s;
}
unsafe extern "C" fn window_tree_destroy(mut data: *mut window_tree_modedata) {
    let mut i: u_int = 0;
    (*data).references -= 1;
    if (*data).references != 0 as ::core::ffi::c_int {
        return;
    }
    i = 0 as u_int;
    while i < (*data).item_size {
        window_tree_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).format as *mut ::core::ffi::c_void);
    free((*data).key_format as *mut ::core::ffi::c_void);
    free((*data).command as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_tree_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_tree_modedata = (*wme).data as *mut window_tree_modedata;
    if data.is_null() {
        return;
    }
    (*data).dead = 1 as ::core::ffi::c_int;
    mode_tree_free((*data).data);
    window_tree_destroy(data);
}
unsafe extern "C" fn window_tree_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_tree_modedata = (*wme).data as *mut window_tree_modedata;
    mode_tree_resize((*data).data, sx, sy);
}
unsafe extern "C" fn window_tree_update(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_tree_modedata = (*wme).data as *mut window_tree_modedata;
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*(*data).wp).flags |= PANE_REDRAW;
}
unsafe extern "C" fn window_tree_get_target(
    mut item: *mut window_tree_itemdata,
    mut fs: *mut cmd_find_state,
) -> *mut ::core::ffi::c_char {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut target: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    target = ::core::ptr::null_mut::<::core::ffi::c_char>();
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            if !s.is_null() {
                xasprintf(
                    &raw mut target,
                    b"=%s:\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                );
            }
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            if !(s.is_null() || wl.is_null()) {
                xasprintf(
                    &raw mut target,
                    b"=%s:%u.\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                    (*wl).idx,
                );
            }
        }
        window_tree_type::WINDOW_TREE_PANE => {
            if !(s.is_null() || wl.is_null() || wp.is_null()) {
                xasprintf(
                    &raw mut target,
                    b"=%s:%u.%%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                    (*wl).idx,
                    (*wp).id.get(),
                );
            }
        }
        window_tree_type::WINDOW_TREE_NONE | _ => {}
    }
    if target.is_null() {
        cmd_find_clear_state(fs, 0 as ::core::ffi::c_int);
    } else {
        cmd_find_from_winlink_pane(fs, wl, wp, 0 as ::core::ffi::c_int);
    }
    return target;
}
unsafe extern "C" fn window_tree_command_each(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut c: *mut client,
    _key: key_code,
) {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut item: *mut window_tree_itemdata = itemdata as *mut window_tree_itemdata;
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    name = window_tree_get_target(item, &raw mut fs);
    if !name.is_null() {
        mode_tree_run_command(c, &raw mut fs, (*data).entered, name);
    }
    free(name as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_tree_command_done(
    _item: *mut cmdq_item,
    mut modedata: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    if (*data).dead == 0 {
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        (*(*data).wp).flags |= PANE_REDRAW;
    }
    window_tree_destroy(data);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn window_tree_command_callback(
    mut c: *mut client,
    mut modedata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    (*data).entered = s;
    mode_tree_each_tagged(
        (*data).data,
        Some(
            window_tree_command_each
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut client,
                    key_code,
                ) -> (),
        ),
        c,
        key_code_special::KEYC_NONE.0 as key_code,
        1 as ::core::ffi::c_int,
    );
    (*data).entered = ::core::ptr::null::<::core::ffi::c_char>();
    (*data).references += 1;
    cmdq_append(
        c,
        cmdq_get_callback1(
            b"window_tree_command_done\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                window_tree_command_done
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            data as *mut ::core::ffi::c_void,
        ),
    );
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_tree_command_free(mut modedata: *mut ::core::ffi::c_void) {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    window_tree_destroy(data);
}
unsafe extern "C" fn window_tree_kill_each(
    _modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    _c: *mut client,
    _key: key_code,
) {
    let mut item: *mut window_tree_itemdata = itemdata as *mut window_tree_itemdata;
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    match (*item).r#type {
        window_tree_type::WINDOW_TREE_SESSION => {
            if !s.is_null() {
                server_destroy_session(s);
                session_destroy(
                    s,
                    1 as ::core::ffi::c_int,
                    b"window_tree_kill_each\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        window_tree_type::WINDOW_TREE_WINDOW => {
            if !wl.is_null() {
                server_kill_window((*wl).window, 0 as ::core::ffi::c_int);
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
unsafe extern "C" fn window_tree_kill_current_callback(
    mut c: *mut client,
    mut modedata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut mtd: *mut mode_tree_data = (*data).data;
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u_char as ::core::ffi::c_int) != 'y' as ::core::ffi::c_int
        || *s.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        return prompt_result::PROMPT_CLOSE;
    }
    window_tree_kill_each(
        data as *mut ::core::ffi::c_void,
        mode_tree_get_current(mtd),
        c,
        key_code_special::KEYC_NONE.0 as key_code,
    );
    server_renumber_all();
    (*data).references += 1;
    cmdq_append(
        c,
        cmdq_get_callback1(
            b"window_tree_command_done\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                window_tree_command_done
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            data as *mut ::core::ffi::c_void,
        ),
    );
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_tree_kill_tagged_callback(
    mut c: *mut client,
    mut modedata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_tree_modedata = modedata as *mut window_tree_modedata;
    let mut mtd: *mut mode_tree_data = (*data).data;
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u_char as ::core::ffi::c_int) != 'y' as ::core::ffi::c_int
        || *s.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        return prompt_result::PROMPT_CLOSE;
    }
    mode_tree_each_tagged(
        mtd,
        Some(
            window_tree_kill_each
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut client,
                    key_code,
                ) -> (),
        ),
        c,
        key_code_special::KEYC_NONE.0 as key_code,
        1 as ::core::ffi::c_int,
    );
    server_renumber_all();
    (*data).references += 1;
    cmdq_append(
        c,
        cmdq_get_callback1(
            b"window_tree_command_done\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                window_tree_command_done
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            data as *mut ::core::ffi::c_void,
        ),
    );
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_tree_mouse(
    mut data: *mut window_tree_modedata,
    mut key: key_code,
    mut x: u_int,
    mut item: *mut window_tree_itemdata,
) -> key_code {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut r#loop: u_int = 0;
    if key != key_code_special::KEYC_MOUSEDOWN1_PANE.0 as key_code {
        return key_code_special::KEYC_NONE.0 as key_code;
    }
    if (*data).left != -1 as ::core::ffi::c_int && x <= (*data).left as u_int {
        return '<' as key_code;
    }
    if (*data).right != -1 as ::core::ffi::c_int && x >= (*data).right as u_int {
        return '>' as key_code;
    }
    if (*data).left != -1 as ::core::ffi::c_int {
        x = x.wrapping_sub((*data).left as u_int);
    } else if x != 0 as u_int {
        x = x.wrapping_sub(1);
    }
    if x == 0 as u_int || (*data).end == 0 as u_int {
        x = 0 as u_int;
    } else {
        x = x.wrapping_div((*data).each);
        if (*data).start.wrapping_add(x) >= (*data).end {
            x = (*data).end.wrapping_sub(1 as u_int);
        }
    }
    window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
    if (*item).r#type.0 == window_tree_type::WINDOW_TREE_SESSION.0 {
        if s.is_null() {
            return key_code_special::KEYC_NONE.0 as key_code;
        }
        mode_tree_expand_current((*data).data);
        r#loop = 0 as u_int;
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !wl.is_null() {
            if r#loop == (*data).start.wrapping_add(x) {
                break;
            }
            r#loop = r#loop.wrapping_add(1);
            wl = winlinks_RB_NEXT(wl);
        }
        if !wl.is_null() {
            mode_tree_set_current((*data).data, wl.expose_provenance() as uint64_t);
        }
        return '\r' as key_code;
    }
    if (*item).r#type.0 == window_tree_type::WINDOW_TREE_WINDOW.0 {
        if wl.is_null() {
            return key_code_special::KEYC_NONE.0 as key_code;
        }
        mode_tree_expand_current((*data).data);
        r#loop = 0 as u_int;
        wp = (*(*wl).window).panes.tqh_first;
        while !wp.is_null() {
            if r#loop == (*data).start.wrapping_add(x) {
                break;
            }
            r#loop = r#loop.wrapping_add(1);
            wp = (*wp).entry.tqe_next;
        }
        if !wp.is_null() {
            mode_tree_set_current((*data).data, wp.expose_provenance() as uint64_t);
        }
        return '\r' as key_code;
    }
    return key_code_special::KEYC_NONE.0 as key_code;
}
unsafe extern "C" fn window_tree_key(
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    mut m: *mut mouse_event,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_tree_modedata = (*wme).data as *mut window_tree_modedata;
    let mut item: *mut window_tree_itemdata = ::core::ptr::null_mut::<window_tree_itemdata>();
    let mut new_item: *mut window_tree_itemdata = ::core::ptr::null_mut::<window_tree_itemdata>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut fsp: *mut cmd_find_state = &raw mut (*data).fs;
    let mut finished: ::core::ffi::c_int = 0;
    let mut tagged: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut idx: u_int = 0;
    let mut ns: *mut session = ::core::ptr::null_mut::<session>();
    let mut nwl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut nwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    item = mode_tree_get_current((*data).data) as *mut window_tree_itemdata;
    finished = mode_tree_key((*data).data, c, &raw mut key, m, &raw mut x, &raw mut y);
    loop {
        new_item = mode_tree_get_current((*data).data) as *mut window_tree_itemdata;
        if item != new_item {
            item = new_item;
            (*data).offset = 0 as ::core::ffi::c_int;
        }
        if !((key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
            || key & KEYC_MASK_TYPE
                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
                && key & KEYC_MASK_TYPE
                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int)
            && !m.is_null())
        {
            break;
        }
        key = window_tree_mouse(data, key, x, item);
    }
    match key {
        60 => {
            (*data).offset -= 1;
        }
        62 => {
            (*data).offset += 1;
        }
        72 => {
            mode_tree_expand((*data).data, (*fsp).s.expose_provenance() as uint64_t);
            mode_tree_expand((*data).data, (*fsp).wl.expose_provenance() as uint64_t);
            if mode_tree_set_current((*data).data, (*wme).wp.expose_provenance() as uint64_t) == 0 {
                mode_tree_set_current((*data).data, (*fsp).wl.expose_provenance() as uint64_t);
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
            (*data).preview_is_info = ((*data).preview_is_info == 0) as ::core::ffi::c_int;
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
        }
        120 => {
            window_tree_pull_item(item, &raw mut ns, &raw mut nwl, &raw mut nwp);
            match (*item).r#type {
                window_tree_type::WINDOW_TREE_SESSION => {
                    if !ns.is_null() {
                        xasprintf(
                            &raw mut prompt,
                            b"Kill session %s? \0".as_ptr() as *const ::core::ffi::c_char,
                            (*ns).name,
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
                    if !(nwp.is_null()
                        || window_pane_index(nwp, &raw mut idx) != 0 as ::core::ffi::c_int)
                    {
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
                    Some(
                        window_tree_kill_current_callback
                            as unsafe extern "C" fn(
                                *mut client,
                                *mut ::core::ffi::c_void,
                                *const ::core::ffi::c_char,
                                prompt_key_result,
                            ) -> prompt_result,
                    ),
                    Some(
                        window_tree_command_free
                            as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                    ),
                    data as *mut ::core::ffi::c_void,
                );
                free(prompt as *mut ::core::ffi::c_void);
            }
        }
        88 => {
            tagged = mode_tree_count_tagged((*data).data);
            if tagged != 0 as u_int {
                xasprintf(
                    &raw mut prompt,
                    b"Kill %u tagged? \0".as_ptr() as *const ::core::ffi::c_char,
                    tagged,
                );
                (*data).references += 1;
                mode_tree_set_prompt(
                    (*data).data,
                    c,
                    prompt,
                    b"\0".as_ptr() as *const ::core::ffi::c_char,
                    prompt_type::PROMPT_TYPE_COMMAND,
                    PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                    Some(
                        window_tree_kill_tagged_callback
                            as unsafe extern "C" fn(
                                *mut client,
                                *mut ::core::ffi::c_void,
                                *const ::core::ffi::c_char,
                                prompt_key_result,
                            ) -> prompt_result,
                    ),
                    Some(
                        window_tree_command_free
                            as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                    ),
                    data as *mut ::core::ffi::c_void,
                );
                free(prompt as *mut ::core::ffi::c_void);
            }
        }
        58 => {
            tagged = mode_tree_count_tagged((*data).data);
            if tagged != 0 as u_int {
                xasprintf(
                    &raw mut prompt,
                    b"(%u tagged) \0".as_ptr() as *const ::core::ffi::c_char,
                    tagged,
                );
            } else {
                xasprintf(
                    &raw mut prompt,
                    b"(current) \0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            (*data).references += 1;
            mode_tree_set_prompt(
                (*data).data,
                c,
                prompt,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                prompt_type::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
                Some(
                    window_tree_command_callback
                        as unsafe extern "C" fn(
                            *mut client,
                            *mut ::core::ffi::c_void,
                            *const ::core::ffi::c_char,
                            prompt_key_result,
                        ) -> prompt_result,
                ),
                Some(
                    window_tree_command_free
                        as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                ),
                data as *mut ::core::ffi::c_void,
            );
            free(prompt as *mut ::core::ffi::c_void);
        }
        13 => {
            name = window_tree_get_target(item, &raw mut fs);
            if !name.is_null() {
                mode_tree_run_command(
                    c,
                    ::core::ptr::null_mut::<cmd_find_state>(),
                    (*data).command,
                    name,
                );
            }
            finished = 1 as ::core::ffi::c_int;
            free(name as *mut ::core::ffi::c_void);
        }
        _ => {}
    }
    if finished != 0 {
        window_pane_reset_mode(wp);
    } else {
        mode_tree_draw((*data).data);
        (*wp).flags |= PANE_REDRAW;
    };
}

use crate::app::core::CoreHandle;
pub use crate::app::paste::paste_buffer;
use crate::app::paste::{paste_buffer_data, paste_get_top};
pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_valid_state};
pub use crate::command::cmd_queue::cmdq_item;
use crate::format::draw::style_ranges;
use crate::format::draw::{format_draw, format_width};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create_defaults, format_create_from_state, format_expand_time, format_free,
};
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell, utf8_char};
pub use crate::terminal::screen::{CursorStyle, Screen};
use crate::terminal::screen::{ScreenMode, screen_set_cursor_style};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_cell, screen_write_clearcharacter, screen_write_cursormove};
use crate::terminal::style::{Align, Style};
use crate::terminal::style::{style_apply, style_cursor_colour, style_parse};
use crate::ui::prompt_history::{prompt_add_history, prompt_down_history, prompt_up_history};
use core::ffi::CStr;

use crate::config::options::{
    OptionArrayItem, OptionEntry, OptionStore, options_array_first, options_array_item_string,
    options_array_next, options_get_number, options_get_only, options_get_string,
};

pub use crate::terminal::utf8::utf8_state;
use crate::terminal::utf8::{
    Utf8Char, utf8_append, utf8_copy, utf8_cstrwidth, utf8_fromcstr, utf8_open, utf8_set, utf8_strlen,
    utf8_strwidth, utf8_to_data, utf8_tocstr,
};

use crate::app::log::log_debug;
use crate::app::tmux::{global_options, global_s_options};
use crate::command::cmd::CMD_TABLE;
use crate::platform::xmalloc::{xasprintf, xcalloc, xreallocarray, xstrdup};

pub use crate::config::key_string::Key;
use crate::config::key_string::{KeyModifiers, key_to_cstring};
use crate::platform::libc_bindings::{
    free, memcpy, memmove, memset, qsort, strchr, strcmp, strlcat, strlen, strncmp,
};
pub use crate::platform::libc_bindings::{size_t, ssize_t, u_char, u_int};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt {
    pub(crate) core: CoreHandle,
    pub string: *mut ::core::ffi::c_char,
    pub buffer: *mut Utf8Char,
    pub state: cmd_find_state,
    pub last: *mut ::core::ffi::c_char,
    pub index: size_t,
    pub inputcb: prompt_input_cb,
    pub freecb: prompt_free_cb,
    pub data: *mut ::core::ffi::c_void,
    pub message_format: *mut ::core::ffi::c_char,
    pub keys: ::core::ffi::c_int,
    pub word_separators: *mut ::core::ffi::c_char,
    pub style: Cell,
    pub command_style: Cell,
    pub style_str: *mut ::core::ffi::c_char,
    pub command_style_str: *mut ::core::ffi::c_char,
    pub cstyle: CursorStyle,
    pub command_cstyle: CursorStyle,
    pub ccolour: Colour,
    pub command_ccolour: Colour,
    pub cmode: ScreenMode,
    pub command_cmode: ScreenMode,
    pub r#type: prompt_type,
    pub flags: ::core::ffi::c_int,
    pub closed: ::core::ffi::c_int,
    pub hindex: [u_int; 2],
    pub copied: *mut Utf8Char,
    pub complete_list: *mut *mut ::core::ffi::c_char,
    pub complete_size: u_int,
    pub complete_display: *mut ::core::ffi::c_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_type(pub ::core::ffi::c_uint);
impl prompt_type {
    pub const PROMPT_TYPE_COMMAND: Self = Self(0);
    pub const PROMPT_TYPE_SEARCH: Self = Self(1);
    pub const PROMPT_TYPE_INVALID: Self = Self(255);
}
pub type prompt_free_cb = Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>;
pub type prompt_input_cb = Option<
    unsafe extern "C" fn(
        *mut ::core::ffi::c_void,
        *const ::core::ffi::c_char,
        prompt_key_result,
    ) -> prompt_result,
>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_key_result(pub ::core::ffi::c_uint);
impl prompt_key_result {
    pub const PROMPT_KEY_NOT_HANDLED: Self = Self(0);
    pub const PROMPT_KEY_HANDLED: Self = Self(1);
    pub const PROMPT_KEY_CLOSE: Self = Self(2);
    pub const PROMPT_KEY_MOVE: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_result(pub ::core::ffi::c_uint);
impl prompt_result {
    pub const PROMPT_CONTINUE: Self = Self(0);
    pub const PROMPT_CLOSE: Self = Self(1);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_create_data {
    pub(crate) core: CoreHandle,
    pub fs: *mut cmd_find_state,
    pub prompt: *const ::core::ffi::c_char,
    pub input: *const ::core::ffi::c_char,
    pub r#type: prompt_type,
    pub flags: ::core::ffi::c_int,
    pub style: Cell,
    pub command_style: Cell,
    pub style_str: *const ::core::ffi::c_char,
    pub command_style_str: *const ::core::ffi::c_char,
    pub cstyle: CursorStyle,
    pub command_cstyle: CursorStyle,
    pub ccolour: Colour,
    pub command_ccolour: Colour,
    pub cmode: ScreenMode,
    pub command_cmode: ScreenMode,
    pub message_format: *const ::core::ffi::c_char,
    pub keys: ::core::ffi::c_int,
    pub word_separators: *const ::core::ffi::c_char,
    pub inputcb: prompt_input_cb,
    pub freecb: prompt_free_cb,
    pub data: *mut ::core::ffi::c_void,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_draw_data {
    pub ctx: *mut ScreenWriter,
    pub cursor_x: *mut u_int,
    pub area_x: u_int,
    pub area_width: u_int,
    pub prompt_line: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_layout {
    pub area_x: u_int,
    pub area_width: u_int,
    pub content_x: u_int,
    pub content_width: u_int,
    pub label_width: u_int,
    pub input_x: u_int,
    pub cursor_x: u_int,
    pub input_offset: u_int,
    pub input_width: u_int,
}
pub use crate::platform::libc_bindings::NULL;
pub const MODEKEY_VI: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PROMPT_NTYPES: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const PROMPT_SINGLE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_NUMERIC: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const PROMPT_INCREMENTAL: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_NOFORMAT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PROMPT_KEY: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const PROMPT_ACCEPT: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const PROMPT_QUOTENEXT: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const PROMPT_BSPACE_EXIT: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PROMPT_NOFREEZE: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PROMPT_COMMANDMODE: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PROMPT_ISPANE: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const PROMPT_ISMODE: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const PROMPT_EDITARROWS: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
unsafe extern "C" fn prompt_flags_to_string(mut flags: ::core::ffi::c_int) -> *const ::core::ffi::c_char {
    static mut tmp: [::core::ffi::c_char; 256] = [0; 256];
    *(&raw mut tmp as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if flags & PROMPT_SINGLE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"SINGLE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_NUMERIC != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"NUMERIC,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_INCREMENTAL != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"INCREMENTAL,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_NOFORMAT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"NOFORMAT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_KEY != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"KEY,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_ACCEPT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"ACCEPT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_QUOTENEXT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"QUOTENEXT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_BSPACE_EXIT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"BSPACE_EXIT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_NOFREEZE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"NOFREEZE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_COMMANDMODE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"COMMANDMODE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_ISPANE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"ISPANE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_ISMODE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"ISMODE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_EDITARROWS != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"EDITARROWS,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if *(&raw mut tmp as *mut ::core::ffi::c_char) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        tmp[strlen(&raw mut tmp as *mut ::core::ffi::c_char).wrapping_sub(1 as size_t)] =
            '\0' as ::core::ffi::c_char;
    }
    return &raw mut tmp as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_set_options(mut pd: *mut prompt_create_data, mut s: *mut session) {
    let mut oo: *mut OptionStore = ::core::ptr::null_mut::<OptionStore>();
    let mut n: u_int = 0;
    if !s.is_null() {
        oo = (*s).options;
    } else {
        oo = global_s_options;
    }
    style_apply(
        &raw mut (*pd).style,
        oo,
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    style_apply(
        &raw mut (*pd).command_style,
        oo,
        b"message-command-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    (*pd).style_str = options_get_string(oo, b"message-style\0".as_ptr() as *const ::core::ffi::c_char);
    (*pd).command_style_str =
        options_get_string(oo, b"message-command-style\0".as_ptr() as *const ::core::ffi::c_char);
    n = options_get_number(oo, b"prompt-cursor-style\0".as_ptr() as *const ::core::ffi::c_char) as u_int;
    screen_set_cursor_style(n, &mut (*pd).cstyle, &mut (*pd).cmode);
    n = options_get_number(oo, b"prompt-command-cursor-style\0".as_ptr() as *const ::core::ffi::c_char) as u_int;
    screen_set_cursor_style(n, &mut (*pd).command_cstyle, &mut (*pd).command_cmode);
    (*pd).ccolour = style_cursor_colour(oo, c"prompt-cursor-colour".as_ptr());
    (*pd).command_ccolour = style_cursor_colour(oo, c"prompt-command-cursor-colour".as_ptr());
    (*pd).message_format = options_get_string(oo, b"message-format\0".as_ptr() as *const ::core::ffi::c_char);
    (*pd).keys =
        options_get_number(oo, b"status-keys\0".as_ptr() as *const ::core::ffi::c_char) as ::core::ffi::c_int;
    (*pd).word_separators = options_get_string(oo, b"word-separators\0".as_ptr() as *const ::core::ffi::c_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_create(mut pd: *const prompt_create_data) -> *mut prompt {
    let mut pr: *mut prompt = ::core::ptr::null_mut::<prompt>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut input: *const ::core::ffi::c_char = (*pd).input;
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    pr = xcalloc(1 as size_t, ::core::mem::size_of::<prompt>()) as *mut prompt;
    (*pr).core = (*pd).core;
    if !(*pd)
        .fs
        .is_null()
    {
        ft = format_create_from_state(
            (*pd).core,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            (*pd).fs,
        );
        cmd_find_copy_state(&raw mut (*pr).state, (*pd).fs);
    } else {
        ft = format_create_defaults(
            (*pd).core,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
        cmd_find_clear_state(&raw mut (*pr).state, FindFlags::empty());
    }
    if input.is_null() {
        input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    (*pr).string = xstrdup((*pd).prompt);
    if (*pd).flags & PROMPT_NOFORMAT != 0 {
        tmp = xstrdup(input);
    } else {
        tmp = format_expand_time(ft, input);
    }
    if (*pd).flags & PROMPT_INCREMENTAL != 0 {
        (*pr).last = xstrdup(tmp);
        (*pr).buffer = utf8_fromcstr(b"\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        (*pr).last = ::core::ptr::null_mut::<::core::ffi::c_char>();
        (*pr).buffer = utf8_fromcstr(tmp);
    }
    (*pr).index = utf8_strlen((*pr).buffer);
    free(tmp as *mut ::core::ffi::c_void);
    (*pr).inputcb = (*pd).inputcb;
    (*pr).freecb = (*pd).freecb;
    (*pr).data = (*pd).data;
    (*pr).flags = (*pd).flags;
    (*pr).r#type = (*pd).r#type;
    memcpy(
        &raw mut (*pr).style as *mut ::core::ffi::c_void,
        &raw const (*pd).style as *const ::core::ffi::c_void,
        ::core::mem::size_of::<Cell>(),
    );
    memcpy(
        &raw mut (*pr).command_style as *mut ::core::ffi::c_void,
        &raw const (*pd).command_style as *const ::core::ffi::c_void,
        ::core::mem::size_of::<Cell>(),
    );
    (*pr).style_str = xstrdup((*pd).style_str);
    (*pr).command_style_str = xstrdup((*pd).command_style_str);
    (*pr).cstyle = (*pd).cstyle;
    (*pr).command_cstyle = (*pd).command_cstyle;
    (*pr).ccolour = (*pd).ccolour;
    (*pr).command_ccolour = (*pd).command_ccolour;
    (*pr).cmode = (*pd).cmode;
    (*pr).command_cmode = (*pd).command_cmode;
    (*pr).message_format = xstrdup((*pd).message_format);
    (*pr).keys = (*pd).keys;
    (*pr).word_separators = xstrdup((*pd).word_separators);
    format_free(ft);
    return pr;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_free(mut pr: *mut prompt) {
    if !pr.is_null() {
        if (*pr)
            .freecb
            .is_some()
            && !(*pr)
                .data
                .is_null()
        {
            (*pr)
                .freecb
                .expect("non-null function pointer")((*pr).data);
        }
        free((*pr).message_format as *mut ::core::ffi::c_void);
        free((*pr).style_str as *mut ::core::ffi::c_void);
        free((*pr).command_style_str as *mut ::core::ffi::c_void);
        free((*pr).word_separators as *mut ::core::ffi::c_void);
        free((*pr).last as *mut ::core::ffi::c_void);
        free((*pr).string as *mut ::core::ffi::c_void);
        free((*pr).buffer as *mut ::core::ffi::c_void);
        free((*pr).copied as *mut ::core::ffi::c_void);
        prompt_clear_complete(pr);
        free(pr as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn prompt_fire_callback(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
    mut r#type: prompt_key_result,
    mut redraw: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut result: prompt_result = prompt_result::PROMPT_CONTINUE;
    result = (*pr)
        .inputcb
        .expect("non-null function pointer")((*pr).data, s, r#type);
    if result.0 == prompt_result::PROMPT_CLOSE.0 {
        (*pr).closed = 1 as ::core::ffi::c_int;
        return 1 as ::core::ffi::c_int;
    }
    if !redraw.is_null() {
        *redraw = 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_incremental_start(mut pr: *mut prompt) {
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        tmp = utf8_tocstr((*pr).buffer);
        xasprintf(&raw mut cp, b"=%s\0".as_ptr() as *const ::core::ffi::c_char, tmp);
        prompt_fire_callback(
            pr,
            cp,
            prompt_key_result::PROMPT_KEY_HANDLED,
            ::core::ptr::null_mut::<::core::ffi::c_int>(),
        );
        free(cp as *mut ::core::ffi::c_void);
        free(tmp as *mut ::core::ffi::c_void);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_update(
    mut pr: *mut prompt,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
) {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if cmd_find_valid_state(&raw mut (*pr).state) != 0 {
        ft = format_create_from_state(
            (*pr).core,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            &raw mut (*pr).state,
        );
    } else {
        ft = format_create_defaults(
            (*pr).core,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
    }
    free((*pr).string as *mut ::core::ffi::c_void);
    (*pr).string = xstrdup(msg);
    if input.is_null() {
        input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    free((*pr).buffer as *mut ::core::ffi::c_void);
    if (*pr).flags & PROMPT_NOFORMAT != 0 {
        tmp = xstrdup(input);
    } else {
        tmp = format_expand_time(ft, input);
    }
    (*pr).buffer = utf8_fromcstr(tmp);
    (*pr).index = utf8_strlen((*pr).buffer);
    free(tmp as *mut ::core::ffi::c_void);
    memset(
        &raw mut (*pr).hindex as *mut u_int as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<[u_int; 2]>(),
    );
    (*pr).closed = 0 as ::core::ffi::c_int;
    prompt_clear_complete(pr);
    format_free(ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_closed(mut pr: *mut prompt) -> ::core::ffi::c_int {
    return (*pr).closed;
}
unsafe extern "C" fn prompt_redraw_character(
    mut ctx: *mut ScreenWriter,
    mut offset: u_int,
    mut pwidth: u_int,
    mut width: *mut u_int,
    mut gc: *mut Cell,
    mut ud: *const Utf8Char,
) -> ::core::ffi::c_int {
    let mut ch: u_char = 0;
    if *width < offset {
        *width = (*width).wrapping_add((*ud).width() as u_int);
        return 1 as ::core::ffi::c_int;
    }
    if *width >= offset.wrapping_add(pwidth) {
        return 0 as ::core::ffi::c_int;
    }
    *width = (*width).wrapping_add((*ud).width() as u_int);
    if *width > offset.wrapping_add(pwidth) {
        return 0 as ::core::ffi::c_int;
    }
    ch = (*ud).first_byte();
    if (*ud).len() as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && (ch as ::core::ffi::c_int <= 0x1f as ::core::ffi::c_int
            || ch as ::core::ffi::c_int == 0x7f as ::core::ffi::c_int)
    {
        let caret = (if ch as ::core::ffi::c_int == 0x7f as ::core::ffi::c_int {
            '?' as ::core::ffi::c_int
        } else {
            ch as ::core::ffi::c_int | 0x40 as ::core::ffi::c_int
        }) as u_char;
        (*gc)
            .character
            .set_bytes(&[b'^', caret]);
        (*gc)
            .character
            .set_width(2);
    } else {
        utf8_copy(&raw mut (*gc).character, ud);
    }
    screen_write_cell(ctx, gc);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_redraw_quote(
    mut pr: *const prompt,
    mut pcursor: u_int,
    mut input_x: u_int,
    mut ctx: *mut ScreenWriter,
    mut offset: u_int,
    mut pw: u_int,
    mut w: *mut u_int,
    mut gc: *mut Cell,
) -> ::core::ffi::c_int {
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    if (*pr).flags & PROMPT_QUOTENEXT != 0
        && pcursor >= offset
        && (*(*ctx).screen).cursor_x
            == input_x
                .wrapping_add(pcursor)
                .wrapping_sub(offset)
    {
        utf8_set(&raw mut ud, '^' as u_char);
        return prompt_redraw_character(ctx, offset, pw, w, gc, &raw mut ud);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_draw_complete(
    mut pr: *mut prompt,
    mut ctx: *mut ScreenWriter,
    mut ax: u_int,
    mut aw: u_int,
    mut cx: u_int,
    mut py: u_int,
    mut base: *const Cell,
) {
    let mut gc: Cell = Cell::default();
    let mut ud: *mut Utf8Char = ::core::ptr::null_mut::<Utf8Char>();
    let mut avail: u_int = 0;
    let mut width: u_int = 0;
    let mut i: u_int = 0;
    if (*pr)
        .complete_display
        .is_null()
    {
        return;
    }
    if (*pr).index != utf8_strlen((*pr).buffer) {
        return;
    }
    if cx < ax || cx.wrapping_sub(ax) >= aw {
        return;
    }
    avail = aw.wrapping_sub(cx.wrapping_sub(ax));
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        base as *const ::core::ffi::c_void,
        ::core::mem::size_of::<Cell>(),
    );
    gc.attributes
        .insert(CellAttributes::UNDERSCORE);
    screen_write_cursormove(ctx, cx as ::core::ffi::c_int, py as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    width = 0 as u_int;
    ud = utf8_fromcstr((*pr).complete_display);
    i = 0 as u_int;
    while (*ud.offset(i as isize)).len() as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        if width.wrapping_add((*ud.offset(i as isize)).width() as u_int) > avail {
            break;
        }
        utf8_copy(&raw mut gc.character, ud.offset(i as isize));
        screen_write_cell(ctx, &raw mut gc);
        width = width.wrapping_add((*ud.offset(i as isize)).width() as u_int);
        i = i.wrapping_add(1);
    }
    free(ud as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn prompt_format_tree(mut pr: *mut prompt) -> *mut format_tree {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if cmd_find_valid_state(&raw mut (*pr).state) != 0 {
        ft = format_create_from_state(
            (*pr).core,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            &raw mut (*pr).state,
        );
    } else {
        ft = format_create_defaults(
            (*pr).core,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
    }
    tmp = utf8_tocstr((*pr).buffer);
    format_add(ft, b"prompt_input\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(tmp));
    free(tmp as *mut ::core::ffi::c_void);
    format_add(ft, b"prompt_flags\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.c_str(prompt_flags_to_string((*pr).flags))
    });
    format_add(ft, b"prompt_type\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.c_str(prompt_type_string((*pr).r#type))
    });
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        format_add(ft, b"command_prompt\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(ft, b"command_prompt\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    return ft;
}
unsafe extern "C" fn prompt_expand1(mut pr: *mut prompt, mut ft: *mut format_tree) -> *mut ::core::ffi::c_char {
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    prompt = format_expand_time(ft, (*pr).string);
    format_add(ft, b"message\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(prompt));
    expanded = format_expand_time(ft, (*pr).message_format);
    free(prompt as *mut ::core::ffi::c_void);
    return expanded;
}
unsafe extern "C" fn prompt_effective_style(mut pr: *mut prompt, mut sy: *mut Style, mut ft: *mut format_tree) {
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut gc: *mut Cell = ::core::ptr::null_mut::<Cell>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        s = (*pr).command_style_str;
        gc = &raw mut (*pr).command_style;
    } else {
        s = (*pr).style_str;
        gc = &raw mut (*pr).style;
    }
    *sy = Style::from(*gc);
    if !s.is_null() {
        expanded = format_expand_time(ft, s);
        if style_parse(&mut *sy, grid_default_cell, CStr::from_ptr(expanded).to_bytes()).is_err() {
            *sy = Style::from(*gc);
        }
        free(expanded as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn prompt_layout(
    mut pr: *mut prompt,
    mut ax: u_int,
    mut aw: u_int,
    mut pl: *mut prompt_layout,
    mut expanded: *mut *mut ::core::ffi::c_char,
    mut sy: *mut Style,
) {
    let mut local: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut pcursor: u_int = 0;
    let mut pwidth: u_int = 0;
    let mut end: u_int = 0;
    let mut width: u_int = 0;
    let mut offset: u_int = 0;
    let mut avail: u_int = 0;
    memset(pl as *mut ::core::ffi::c_void, 0 as ::core::ffi::c_int, ::core::mem::size_of::<prompt_layout>());
    (*pl).area_x = ax;
    (*pl).area_width = aw;
    ft = prompt_format_tree(pr);
    if !sy.is_null() {
        prompt_effective_style(pr, sy, ft);
    }
    if !expanded.is_null() {
        *expanded = prompt_expand1(pr, ft);
    } else {
        local = prompt_expand1(pr, ft);
        expanded = &raw mut local;
    }
    format_free(ft);
    if aw == 0 as u_int {
        free(local as *mut ::core::ffi::c_void);
        return;
    }
    (*pl).label_width = format_width(*expanded);
    if (*pl).label_width > aw {
        (*pl).label_width = aw;
    }
    pcursor = utf8_strwidth((*pr).buffer, (*pr).index as ssize_t);
    pwidth = utf8_strwidth((*pr).buffer, -1 as ssize_t);
    if (*pr).flags & PROMPT_QUOTENEXT != 0 {
        pwidth = pwidth.wrapping_add(1);
    }
    avail = aw.wrapping_sub((*pl).label_width);
    if avail == 0 as u_int {
        (*pl).input_offset = 0 as u_int;
        (*pl).input_width = 0 as u_int;
        (*pl).cursor_x = (*pl).label_width;
    } else {
        if pcursor >= avail {
            offset = pcursor
                .wrapping_sub(avail)
                .wrapping_add(1 as u_int);
            width = avail;
        } else {
            offset = 0 as u_int;
            width = pwidth;
        }
        if width > avail {
            width = avail;
        }
        (*pl).input_offset = offset;
        (*pl).input_width = width;
        (*pl).cursor_x = (*pl)
            .label_width
            .wrapping_add(pcursor)
            .wrapping_sub(offset);
    }
    (*pl).content_width = (*pl)
        .label_width
        .wrapping_add((*pl).input_width);
    if !(*pr)
        .complete_display
        .is_null()
        && (*pr).index == utf8_strlen((*pr).buffer)
        && (*pl).cursor_x < aw
    {
        avail = aw.wrapping_sub((*pl).cursor_x);
        width = utf8_cstrwidth((*pr).complete_display);
        if width > avail {
            width = avail;
        }
        end = (*pl)
            .cursor_x
            .wrapping_add(width);
        if end > (*pl).content_width {
            (*pl).content_width = end;
        }
    }
    if (*pl).content_width > aw {
        (*pl).content_width = aw;
    }
    if !sy.is_null() {
        match (*sy).align {
            Align::Centre | Align::AbsoluteCentre => {
                (*pl).content_x = ax.wrapping_add(
                    aw.wrapping_sub((*pl).content_width)
                        .wrapping_div(2 as u_int),
                );
            }
            Align::Right => {
                (*pl).content_x = ax
                    .wrapping_add(aw)
                    .wrapping_sub((*pl).content_width);
            }
            _ => {
                (*pl).content_x = ax;
            }
        }
    } else {
        (*pl).content_x = ax;
    }
    (*pl).input_x = (*pl)
        .content_x
        .wrapping_add((*pl).label_width);
    (*pl).cursor_x = (*pl)
        .cursor_x
        .wrapping_add((*pl).content_x);
    free(local as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn prompt_mouse_complete(
    mut pr: *mut prompt,
    mut x: u_int,
    mut cx: u_int,
    mut ax: u_int,
    mut aw: u_int,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    let mut replace: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut avail: u_int = 0;
    let mut clicked: u_int = 0;
    let mut end: u_int = 0;
    let mut i: u_int = 0;
    let mut start: u_int = 0;
    let mut width: u_int = 0;
    if (*pr)
        .complete_display
        .is_null()
        || (*pr).complete_size == 0 as u_int
    {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if (*pr).index != utf8_strlen((*pr).buffer) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if cx < ax || cx.wrapping_sub(ax) >= aw || x < cx {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    avail = aw.wrapping_sub(cx.wrapping_sub(ax));
    clicked = x.wrapping_sub(cx);
    width = utf8_cstrwidth((*pr).complete_display);
    if width > avail {
        width = avail;
    }
    if clicked >= width {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    end = 0 as u_int;
    i = 0 as u_int;
    while i < (*pr).complete_size {
        start = end.wrapping_add(1 as u_int);
        end = start.wrapping_add(utf8_cstrwidth(
            *(*pr)
                .complete_list
                .offset(i as isize),
        ));
        if clicked < start || clicked >= end {
            i = i.wrapping_add(1);
        } else {
            xasprintf(
                &raw mut replace,
                b"%s \0".as_ptr() as *const ::core::ffi::c_char,
                *(*pr)
                    .complete_list
                    .offset(i as isize),
            );
            if prompt_replace_complete(pr, replace) != 0 {
                prompt_clear_complete(pr);
                if !redraw.is_null() {
                    *redraw = 1 as ::core::ffi::c_int;
                }
            }
            free(replace as *mut ::core::ffi::c_void);
            return prompt_key_result::PROMPT_KEY_HANDLED;
        }
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_draw(mut pr: *mut prompt, mut pd: *mut prompt_draw_data) {
    let mut ctx: *mut ScreenWriter = (*pd).ctx;
    let mut s: *mut Screen = (*ctx).screen;
    let mut ax: u_int = (*pd).area_x;
    let mut py: u_int = (*pd).prompt_line;
    let mut cx: *mut u_int = ::core::ptr::null_mut::<u_int>();
    let mut aw: u_int = (*pd).area_width;
    let mut gc: Cell = Cell::default();
    let mut pl: prompt_layout = prompt_layout {
        area_x: 0,
        area_width: 0,
        content_x: 0,
        content_width: 0,
        label_width: 0,
        input_x: 0,
        cursor_x: 0,
        input_offset: 0,
        input_width: 0,
    };
    let mut sy: Style = Style::default();
    let mut i: u_int = 0;
    let mut width: u_int = 0;
    let mut pcursor: u_int = 0;
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        (*s).default_cursor_style = (*pr).command_cstyle;
        (*s).default_mode = (*pr).command_cmode;
        (*s).default_cursor_colour = (*pr).command_ccolour;
    } else {
        (*s).default_cursor_style = (*pr).cstyle;
        (*s).default_mode = (*pr).cmode;
        (*s).default_cursor_colour = (*pr).ccolour;
    }
    prompt_layout(pr, ax, aw, &raw mut pl, &raw mut expanded, &raw mut sy);
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw mut sy.cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<Cell>(),
    );
    cx = (*pd).cursor_x;
    *cx = pl.cursor_x;
    screen_write_cursormove(ctx, ax as ::core::ffi::c_int, py as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    if sy.fill != Colour::Default {
        screen_write_clearcharacter(ctx, aw, sy.fill);
    }
    pcursor = utf8_strwidth((*pr).buffer, (*pr).index as ssize_t);
    if pl.content_width != 0 as u_int {
        screen_write_cursormove(
            ctx,
            pl.content_x as ::core::ffi::c_int,
            py as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        if pl.label_width != 0 as u_int {
            format_draw(
                ctx,
                &raw mut gc,
                pl.label_width,
                expanded,
                ::core::ptr::null_mut::<style_ranges>(),
                0 as ::core::ffi::c_int,
            );
        }
        screen_write_cursormove(
            ctx,
            pl.input_x as ::core::ffi::c_int,
            py as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        width = 0 as u_int;
        i = 0 as u_int;
        while (*(*pr)
            .buffer
            .offset(i as isize))
        .len() as ::core::ffi::c_int
            != 0 as ::core::ffi::c_int
        {
            if prompt_redraw_quote(
                pr,
                pcursor,
                pl.input_x,
                ctx,
                pl.input_offset,
                pl.input_width,
                &raw mut width,
                &raw mut gc,
            ) == 0
            {
                break;
            }
            if prompt_redraw_character(
                ctx,
                pl.input_offset,
                pl.input_width,
                &raw mut width,
                &raw mut gc,
                (*pr)
                    .buffer
                    .offset(i as isize),
            ) == 0
            {
                break;
            }
            i = i.wrapping_add(1);
        }
        prompt_redraw_quote(
            pr,
            pcursor,
            pl.input_x,
            ctx,
            pl.input_offset,
            pl.input_width,
            &raw mut width,
            &raw mut gc,
        );
        prompt_draw_complete(pr, ctx, pl.content_x, pl.content_width, pl.cursor_x, py, &raw mut gc);
    }
    free(expanded as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_mouse(
    mut pr: *mut prompt,
    mut x: u_int,
    mut ax: u_int,
    mut aw: u_int,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    let mut ud: *mut Utf8Char = ::core::ptr::null_mut::<Utf8Char>();
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut pl: prompt_layout = prompt_layout {
        area_x: 0,
        area_width: 0,
        content_x: 0,
        content_width: 0,
        label_width: 0,
        input_x: 0,
        cursor_x: 0,
        input_offset: 0,
        input_width: 0,
    };
    let mut sy: Style = Style::default();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut pwidth: u_int = 0;
    let mut width: u_int = 0;
    let mut target: u_int = 0;
    let mut idx: size_t = 0;
    if x < ax || x >= ax.wrapping_add(aw) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    prompt_layout(pr, ax, aw, &raw mut pl, &raw mut expanded, &raw mut sy);
    free(expanded as *mut ::core::ffi::c_void);
    if pl.input_width == 0 as u_int {
        return prompt_key_result::PROMPT_KEY_HANDLED;
    }
    pwidth = utf8_strwidth((*pr).buffer, -1 as ssize_t);
    if (*pr).flags & PROMPT_QUOTENEXT != 0 {
        pwidth = pwidth.wrapping_add(1);
    }
    result = prompt_mouse_complete(pr, x, pl.cursor_x, pl.content_x, pl.content_width, redraw);
    if result.0 != prompt_key_result::PROMPT_KEY_NOT_HANDLED.0 {
        return result;
    }
    if x <= pl.input_x {
        target = pl.input_offset;
    } else {
        target = pl
            .input_offset
            .wrapping_add(x)
            .wrapping_sub(pl.input_x);
    }
    if target > pwidth {
        target = pwidth;
    }
    width = 0 as u_int;
    idx = 0 as size_t;
    while (*(*pr)
        .buffer
        .offset(idx as isize))
    .len() as ::core::ffi::c_int
        != 0 as ::core::ffi::c_int
    {
        ud = (*pr)
            .buffer
            .offset(idx as isize);
        if width >= target {
            break;
        }
        width = width.wrapping_add((*ud).width() as u_int);
        idx = idx.wrapping_add(1);
    }
    if idx == (*pr).index {
        return prompt_key_result::PROMPT_KEY_HANDLED;
    }
    (*pr).index = idx;
    prompt_clear_complete(pr);
    if !redraw.is_null() {
        *redraw = 1 as ::core::ffi::c_int;
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
unsafe extern "C" fn prompt_in_list(
    mut ws: *const ::core::ffi::c_char,
    mut ud: *const Utf8Char,
) -> ::core::ffi::c_int {
    if (*ud).len() as ::core::ffi::c_int != 1 as ::core::ffi::c_int
        || (*ud).width() as ::core::ffi::c_int != 1 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    return !(strchr(ws, (*ud).first_byte() as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null()
        as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_space(mut ud: *const Utf8Char) -> ::core::ffi::c_int {
    if (*ud).len() as ::core::ffi::c_int != 1 as ::core::ffi::c_int
        || (*ud).width() as ::core::ffi::c_int != 1 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    return ((*ud).first_byte() as ::core::ffi::c_int == ' ' as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_keypad_key(mut key: Key) -> Key {
    if !key
        .modifiers()
        .is_empty()
    {
        return key;
    }
    match u64::from(key) {
        8589934623 => return Key::from_char('/'),
        8589934624 => return Key::from_char('*'),
        8589934625 => return Key::from_char('-'),
        8589934626 => return Key::from_char('7'),
        8589934627 => return Key::from_char('8'),
        8589934628 => return Key::from_char('9'),
        8589934629 => return Key::from_char('+'),
        8589934630 => return Key::from_char('4'),
        8589934631 => return Key::from_char('5'),
        8589934632 => return Key::from_char('6'),
        8589934633 => return Key::from_char('1'),
        8589934634 => return Key::from_char('2'),
        8589934635 => return Key::from_char('3'),
        8589934636 => return Key::from_char('\r'),
        8589934637 => return Key::from_char('0'),
        8589934638 => return Key::from_char('.'),
        _ => {}
    }
    return key;
}
unsafe extern "C" fn prompt_translate_key(
    mut pr: *mut prompt,
    mut key: Key,
    mut new_key: *mut Key,
    mut redraw: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if !(*pr).flags & PROMPT_COMMANDMODE != 0 {
        match u64::from(key) {
            35184372088929 | 35184372088931 | 35184372088933 | 35184372088935 | 35184372088936 | 9
            | 35184372088939 | 35184372088942 | 35184372088944 | 35184372088948 | 35184372088949
            | 35184372088950 | 35184372088951 | 35184372088953 | 10 | 13 | 35192962023453 | 35192962023454
            | 8589934599 | 8589934613 | 8589934620 | 8589934615 | 8589934614 | 8589934621 | 8589934622
            | 8589934619 => {
                *new_key = key;
                return 1 as ::core::ffi::c_int;
            }
            27 | 35184372088923 => {
                (*pr).flags |= PROMPT_COMMANDMODE;
                if (*pr).index != 0 as size_t {
                    (*pr).index = (*pr)
                        .index
                        .wrapping_sub(1);
                }
                *redraw = 1 as ::core::ffi::c_int;
                return 0 as ::core::ffi::c_int;
            }
            _ => {}
        }
        *new_key = key;
        return 2 as ::core::ffi::c_int;
    }
    match u64::from(key) {
        8589934599 => {
            *new_key = Key::LEFT;
            return 1 as ::core::ffi::c_int;
        }
        65 | 73 | 67 | 115 | 97 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as ::core::ffi::c_int;
        }
        83 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as ::core::ffi::c_int;
            *new_key = Key::from_char('u') | KeyModifiers::CTRL;
            return 1 as ::core::ffi::c_int;
        }
        105 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as ::core::ffi::c_int;
            return 0 as ::core::ffi::c_int;
        }
        27 | 35184372088923 => return 0 as ::core::ffi::c_int,
        _ => {}
    }
    match u64::from(key) {
        65 | 36 => {
            *new_key = Key::END;
            return 1 as ::core::ffi::c_int;
        }
        73 | 48 | 94 => {
            *new_key = Key::HOME;
            return 1 as ::core::ffi::c_int;
        }
        67 | 68 => {
            *new_key = Key::from_char('k') | KeyModifiers::CTRL;
            return 1 as ::core::ffi::c_int;
        }
        8589934599 | 88 => {
            *new_key = Key::BSPACE;
            return 1 as ::core::ffi::c_int;
        }
        98 => {
            *new_key = Key::from_char('b') | KeyModifiers::META;
            return 1 as ::core::ffi::c_int;
        }
        66 => {
            *new_key = Key::from_char('B') | KeyModifiers::VI;
            return 1 as ::core::ffi::c_int;
        }
        100 => {
            *new_key = Key::from_char('u') | KeyModifiers::CTRL;
            return 1 as ::core::ffi::c_int;
        }
        101 => {
            *new_key = Key::from_char('e') | KeyModifiers::VI;
            return 1 as ::core::ffi::c_int;
        }
        69 => {
            *new_key = Key::from_char('E') | KeyModifiers::VI;
            return 1 as ::core::ffi::c_int;
        }
        119 => {
            *new_key = Key::from_char('w') | KeyModifiers::VI;
            return 1 as ::core::ffi::c_int;
        }
        87 => {
            *new_key = Key::from_char('W') | KeyModifiers::VI;
            return 1 as ::core::ffi::c_int;
        }
        112 => {
            *new_key = Key::from_char('y') | KeyModifiers::CTRL;
            return 1 as ::core::ffi::c_int;
        }
        113 => {
            *new_key = Key::from_char('c') | KeyModifiers::CTRL;
            return 1 as ::core::ffi::c_int;
        }
        115 | 8589934613 | 120 => {
            *new_key = Key::DC;
            return 1 as ::core::ffi::c_int;
        }
        8589934620 | 106 => {
            *new_key = Key::DOWN;
            return 1 as ::core::ffi::c_int;
        }
        8589934621 | 104 => {
            *new_key = Key::LEFT;
            return 1 as ::core::ffi::c_int;
        }
        97 | 8589934622 | 108 => {
            *new_key = Key::RIGHT;
            return 1 as ::core::ffi::c_int;
        }
        8589934619 | 107 => {
            *new_key = Key::UP;
            return 1 as ::core::ffi::c_int;
        }
        35184372088936 | 35184372088931 | 10 | 13 => return 1 as ::core::ffi::c_int,
        _ => {}
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_paste(mut pr: *mut prompt) -> ::core::ffi::c_int {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut bufdata: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut size: size_t = 0;
    let mut n: size_t = 0;
    let mut bufsize: size_t = 0;
    let mut i: u_int = 0;
    let mut ud: *mut Utf8Char = ::core::ptr::null_mut::<Utf8Char>();
    let mut udp: *mut Utf8Char = ::core::ptr::null_mut::<Utf8Char>();
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    size = utf8_strlen((*pr).buffer);
    if !(*pr)
        .copied
        .is_null()
    {
        ud = (*pr).copied;
        n = utf8_strlen((*pr).copied);
    } else {
        pb = paste_get_top(::core::ptr::null_mut::<*mut ::core::ffi::c_char>());
        if pb.is_null() {
            return 0 as ::core::ffi::c_int;
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        udp = xreallocarray(NULL, bufsize.wrapping_add(1 as size_t), ::core::mem::size_of::<Utf8Char>())
            as *mut Utf8Char;
        ud = udp;
        i = 0 as u_int;
        while i as size_t != bufsize {
            more = utf8_open(udp, *bufdata.offset(i as isize) as u_char);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    i = i.wrapping_add(1);
                    if !(i as size_t != bufsize && more.0 == utf8_state::UTF8_MORE.0) {
                        break;
                    }
                    more = utf8_append(udp, *bufdata.offset(i as isize) as u_char);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    udp = udp.offset(1);
                    continue;
                } else {
                    i = i.wrapping_sub((*udp).decoded_len() as u_int);
                }
            }
            if *bufdata.offset(i as isize) as ::core::ffi::c_int <= 31 as ::core::ffi::c_int
                || *bufdata.offset(i as isize) as ::core::ffi::c_int >= 127 as ::core::ffi::c_int
            {
                break;
            }
            utf8_set(udp, *bufdata.offset(i as isize) as u_char);
            udp = udp.offset(1);
            i = i.wrapping_add(1);
        }
        *udp = Utf8Char::EMPTY;
        n = udp.offset_from(ud) as size_t;
    }
    if n != 0 as size_t {
        (*pr).buffer = xreallocarray(
            (*pr).buffer as *mut ::core::ffi::c_void,
            size.wrapping_add(n)
                .wrapping_add(1 as size_t),
            ::core::mem::size_of::<Utf8Char>(),
        ) as *mut Utf8Char;
        if (*pr).index == size {
            memcpy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize) as *mut ::core::ffi::c_void,
                ud as *const ::core::ffi::c_void,
                n.wrapping_mul(::core::mem::size_of::<Utf8Char>()),
            );
            (*pr).index = (*pr)
                .index
                .wrapping_add(n);
            *(*pr)
                .buffer
                .offset((*pr).index as isize) = Utf8Char::EMPTY;
        } else {
            memmove(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize)
                    .offset(n as isize) as *mut ::core::ffi::c_void,
                (*pr)
                    .buffer
                    .offset((*pr).index as isize) as *const ::core::ffi::c_void,
                size.wrapping_add(1 as size_t)
                    .wrapping_sub((*pr).index)
                    .wrapping_mul(::core::mem::size_of::<Utf8Char>()),
            );
            memcpy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize) as *mut ::core::ffi::c_void,
                ud as *const ::core::ffi::c_void,
                n.wrapping_mul(::core::mem::size_of::<Utf8Char>()),
            );
            (*pr).index = (*pr)
                .index
                .wrapping_add(n);
        }
    }
    if ud != (*pr).copied {
        free(ud as *mut ::core::ffi::c_void);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_replace_complete(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut word: [::core::ffi::c_char; 64] = [0; 64];
    let mut allocated: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut size: size_t = 0;
    let mut n: size_t = 0;
    let mut off: size_t = 0;
    let mut idx: size_t = 0;
    let mut used: size_t = 0;
    let mut first: *mut Utf8Char = ::core::ptr::null_mut::<Utf8Char>();
    let mut last: *mut Utf8Char = ::core::ptr::null_mut::<Utf8Char>();
    let mut ud: *mut Utf8Char = ::core::ptr::null_mut::<Utf8Char>();
    idx = (*pr).index;
    if idx != 0 as size_t {
        idx = idx.wrapping_sub(1);
    }
    size = utf8_strlen((*pr).buffer);
    first = (*pr)
        .buffer
        .offset(idx as isize);
    while first > (*pr).buffer && prompt_space(first) == 0 {
        first = first.offset(-1);
    }
    while (*first).len() as ::core::ffi::c_int != 0 as ::core::ffi::c_int && prompt_space(first) != 0 {
        first = first.offset(1);
    }
    last = (*pr)
        .buffer
        .offset(idx as isize);
    while (*last).len() as ::core::ffi::c_int != 0 as ::core::ffi::c_int && prompt_space(last) == 0 {
        last = last.offset(1);
    }
    while last > (*pr).buffer && prompt_space(last) != 0 {
        last = last.offset(-1);
    }
    if (*last).len() as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        last = last.offset(1);
    }
    if last < first {
        return 0 as ::core::ffi::c_int;
    }
    if s.is_null() {
        used = 0 as size_t;
        ud = first;
        while ud < last {
            if used.wrapping_add((*ud).len() as size_t) >= ::core::mem::size_of::<[::core::ffi::c_char; 64]>() {
                break;
            }
            memcpy(
                (&raw mut word as *mut ::core::ffi::c_char).offset(used as isize) as *mut ::core::ffi::c_void,
                (*ud).as_ptr() as *const ::core::ffi::c_void,
                (*ud).len() as size_t,
            );
            used = used.wrapping_add((*ud).len() as size_t);
            ud = ud.offset(1);
        }
        if ud != last {
            return 0 as ::core::ffi::c_int;
        }
        word[used] = '\0' as ::core::ffi::c_char;
    }
    if s.is_null() {
        allocated = prompt_complete(
            pr,
            &raw mut word as *mut ::core::ffi::c_char,
            first.offset_from((*pr).buffer) as u_int,
        );
        if allocated.is_null() {
            return 0 as ::core::ffi::c_int;
        }
        s = allocated;
    }
    n = size
        .wrapping_sub(last.offset_from((*pr).buffer) as size_t)
        .wrapping_add(1 as size_t);
    memmove(
        first as *mut ::core::ffi::c_void,
        last as *const ::core::ffi::c_void,
        n.wrapping_mul(::core::mem::size_of::<Utf8Char>()),
    );
    size = size.wrapping_sub(last.offset_from(first) as size_t);
    size = size.wrapping_add(strlen(s));
    off = first.offset_from((*pr).buffer) as size_t;
    (*pr).buffer = xreallocarray(
        (*pr).buffer as *mut ::core::ffi::c_void,
        size.wrapping_add(1 as size_t),
        ::core::mem::size_of::<Utf8Char>(),
    ) as *mut Utf8Char;
    first = (*pr)
        .buffer
        .offset(off as isize);
    memmove(
        first.offset(strlen(s) as isize) as *mut ::core::ffi::c_void,
        first as *const ::core::ffi::c_void,
        n.wrapping_mul(::core::mem::size_of::<Utf8Char>()),
    );
    idx = 0 as size_t;
    while idx < strlen(s) {
        utf8_set(first.offset(idx as isize), *s.offset(idx as isize) as u_char);
        idx = idx.wrapping_add(1);
    }
    (*pr).index = (first.offset_from((*pr).buffer) as size_t).wrapping_add(strlen(s));
    free(allocated as *mut ::core::ffi::c_void);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_forward_word(
    mut pr: *mut prompt,
    mut size: size_t,
    mut vi: ::core::ffi::c_int,
    mut separators: *const ::core::ffi::c_char,
) {
    let mut idx: size_t = (*pr).index;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    if vi == 0 {
        while idx != size
            && prompt_space(
                (*pr)
                    .buffer
                    .offset(idx as isize),
            ) != 0
        {
            idx = idx.wrapping_add(1);
        }
    }
    if idx == size {
        (*pr).index = idx;
        return;
    }
    word_is_separators = (prompt_in_list(
        separators,
        (*pr)
            .buffer
            .offset(idx as isize),
    ) != 0
        && prompt_space(
            (*pr)
                .buffer
                .offset(idx as isize),
        ) == 0) as ::core::ffi::c_int;
    loop {
        idx = idx.wrapping_add(1);
        if prompt_space(
            (*pr)
                .buffer
                .offset(idx as isize),
        ) != 0
        {
            if vi != 0 {
                while idx != size
                    && prompt_space(
                        (*pr)
                            .buffer
                            .offset(idx as isize),
                    ) != 0
                {
                    idx = idx.wrapping_add(1);
                }
            }
            break;
        } else if !(idx != size
            && word_is_separators
                == prompt_in_list(
                    separators,
                    (*pr)
                        .buffer
                        .offset(idx as isize),
                ))
        {
            break;
        }
    }
    (*pr).index = idx;
}
unsafe extern "C" fn prompt_end_word(
    mut pr: *mut prompt,
    mut size: size_t,
    mut separators: *const ::core::ffi::c_char,
) {
    let mut idx: size_t = (*pr).index;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    if idx == size {
        return;
    }
    loop {
        idx = idx.wrapping_add(1);
        if idx == size {
            (*pr).index = idx;
            return;
        }
        if prompt_space(
            (*pr)
                .buffer
                .offset(idx as isize),
        ) == 0
        {
            break;
        }
    }
    word_is_separators = prompt_in_list(
        separators,
        (*pr)
            .buffer
            .offset(idx as isize),
    );
    loop {
        idx = idx.wrapping_add(1);
        if idx == size {
            break;
        }
        if !(prompt_space(
            (*pr)
                .buffer
                .offset(idx as isize),
        ) == 0
            && word_is_separators
                == prompt_in_list(
                    separators,
                    (*pr)
                        .buffer
                        .offset(idx as isize),
                ))
        {
            break;
        }
    }
    (*pr).index = idx.wrapping_sub(1 as size_t);
}
unsafe extern "C" fn prompt_backward_word(mut pr: *mut prompt, mut separators: *const ::core::ffi::c_char) {
    let mut idx: size_t = (*pr).index;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    while idx != 0 as size_t {
        idx = idx.wrapping_sub(1);
        if prompt_space(
            (*pr)
                .buffer
                .offset(idx as isize),
        ) == 0
        {
            break;
        }
    }
    word_is_separators = prompt_in_list(
        separators,
        (*pr)
            .buffer
            .offset(idx as isize),
    );
    while idx != 0 as size_t {
        idx = idx.wrapping_sub(1);
        if !(prompt_space(
            (*pr)
                .buffer
                .offset(idx as isize),
        ) != 0
            || word_is_separators
                != prompt_in_list(
                    separators,
                    (*pr)
                        .buffer
                        .offset(idx as isize),
                ))
        {
            continue;
        }
        idx = idx.wrapping_add(1);
        break;
    }
    (*pr).index = idx;
}
unsafe extern "C" fn prompt_done(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    if prompt_fire_callback(pr, s, prompt_key_result::PROMPT_KEY_CLOSE, redraw) != 0 {
        return prompt_key_result::PROMPT_KEY_CLOSE;
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
unsafe extern "C" fn prompt_check_move(mut pr: *mut prompt, mut key: Key) -> prompt_key_result {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if !(*pr).flags & PROMPT_INCREMENTAL != 0 {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    match u64::from(key) {
        8589934619 | 8589934620 | 8589934617 | 8589934616 => {}
        8589934621 | 8589934622 => {
            if (*pr).flags & PROMPT_EDITARROWS != 0 {
                return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
            }
        }
        _ => return prompt_key_result::PROMPT_KEY_NOT_HANDLED,
    }
    s = utf8_tocstr((*pr).buffer);
    if prompt_fire_callback(
        pr,
        s,
        prompt_key_result::PROMPT_KEY_MOVE,
        ::core::ptr::null_mut::<::core::ffi::c_int>(),
    ) != 0
    {
        free(s as *mut ::core::ffi::c_void);
        return prompt_key_result::PROMPT_KEY_CLOSE;
    }
    free(s as *mut ::core::ffi::c_void);
    return prompt_key_result::PROMPT_KEY_MOVE;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_key(
    mut pr: *mut prompt,
    mut key: Key,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut prefix: ::core::ffi::c_char = '=' as ::core::ffi::c_char;
    let mut histstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut size: size_t = 0;
    let mut idx: size_t = 0;
    let mut tmp: Utf8Char = Utf8Char::EMPTY;
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_HANDLED;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    (*pr).closed = 0 as ::core::ffi::c_int;
    prompt_clear_complete(pr);
    if (*pr).flags & PROMPT_KEY != 0 {
        let ks = key_to_cstring(key, false);
        if prompt_fire_callback(
            pr,
            ks.as_ptr(),
            prompt_key_result::PROMPT_KEY_CLOSE,
            ::core::ptr::null_mut::<::core::ffi::c_int>(),
        ) == 0
        {
            (*pr).closed = 1 as ::core::ffi::c_int;
        }
        return prompt_key_result::PROMPT_KEY_CLOSE;
    }
    size = utf8_strlen((*pr).buffer);
    key = key.without_flags();
    key = prompt_keypad_key(key);
    '_changed: {
        '_append_key: {
            if (*pr).flags & PROMPT_NUMERIC != 0 {
                if !(key >= Key::from_char('0') && key <= Key::from_char('9')) {
                    s = utf8_tocstr((*pr).buffer);
                    if prompt_fire_callback(
                        pr,
                        s,
                        prompt_key_result::PROMPT_KEY_CLOSE,
                        ::core::ptr::null_mut::<::core::ffi::c_int>(),
                    ) == 0
                    {
                        (*pr).closed = 1 as ::core::ffi::c_int;
                    }
                    free(s as *mut ::core::ffi::c_void);
                    return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
                }
            } else if (*pr).flags & (PROMPT_SINGLE | PROMPT_QUOTENEXT) != 0 {
                if key.base() == Key::BSPACE {
                    key = Key::from(0x7f);
                } else if u64::from(key.base()) > 0x7f {
                    if !key.is_unicode() {
                        return prompt_key_result::PROMPT_KEY_HANDLED;
                    }
                    key = key.base();
                } else {
                    key = if key.has(KeyModifiers::CTRL) {
                        Key::from(u64::from(key) & 0x1f)
                    } else {
                        key.base()
                    };
                }
                (*pr).flags &= !PROMPT_QUOTENEXT;
            } else {
                if (*pr).keys == MODEKEY_VI {
                    match prompt_translate_key(pr, key, &raw mut key, redraw) {
                        1 => {}
                        2 => {
                            break '_append_key;
                        }
                        _ => return prompt_key_result::PROMPT_KEY_HANDLED,
                    }
                }
                result = prompt_check_move(pr, key);
                if result.0 != prompt_key_result::PROMPT_KEY_NOT_HANDLED.0 {
                    return result;
                }
                result = prompt_key_result::PROMPT_KEY_HANDLED;
                match u64::from(key) {
                    8589934621 | 35184372088930 => {
                        if (*pr).index > 0 as size_t {
                            (*pr).index = (*pr)
                                .index
                                .wrapping_sub(1);
                        }
                    }
                    8589934622 | 35184372088934 => {
                        if (*pr).index < size {
                            (*pr).index = (*pr)
                                .index
                                .wrapping_add(1);
                        }
                    }
                    8589934614 | 35184372088929 => {
                        if (*pr).index != 0 as size_t {
                            (*pr).index = 0 as size_t;
                        }
                    }
                    8589934615 | 35184372088933 => {
                        if (*pr).index != size {
                            (*pr).index = size;
                        }
                    }
                    9 => {
                        if prompt_replace_complete(pr, ::core::ptr::null::<::core::ffi::c_char>()) != 0 {
                            break '_changed;
                        }
                    }
                    8589934599 | 35184372088936 => {
                        if (*pr).flags & PROMPT_BSPACE_EXIT != 0 && size == 0 as size_t {
                            return prompt_done(pr, ::core::ptr::null::<::core::ffi::c_char>(), redraw);
                        }
                        if (*pr).index != 0 as size_t {
                            if (*pr).index == size {
                                (*pr).index = (*pr)
                                    .index
                                    .wrapping_sub(1);
                                *(*pr)
                                    .buffer
                                    .offset((*pr).index as isize) = Utf8Char::EMPTY;
                            } else {
                                memmove(
                                    (*pr)
                                        .buffer
                                        .offset((*pr).index as isize)
                                        .offset(-(1 as ::core::ffi::c_int as isize))
                                        as *mut ::core::ffi::c_void,
                                    (*pr)
                                        .buffer
                                        .offset((*pr).index as isize)
                                        as *const ::core::ffi::c_void,
                                    size.wrapping_add(1 as size_t)
                                        .wrapping_sub((*pr).index)
                                        .wrapping_mul(::core::mem::size_of::<Utf8Char>()),
                                );
                                (*pr).index = (*pr)
                                    .index
                                    .wrapping_sub(1);
                            }
                            break '_changed;
                        }
                    }
                    8589934613 | 35184372088932 => {
                        if (*pr).index != size {
                            memmove(
                                (*pr)
                                    .buffer
                                    .offset((*pr).index as isize)
                                    as *mut ::core::ffi::c_void,
                                (*pr)
                                    .buffer
                                    .offset((*pr).index as isize)
                                    .offset(1 as ::core::ffi::c_int as isize)
                                    as *const ::core::ffi::c_void,
                                size.wrapping_sub((*pr).index)
                                    .wrapping_mul(::core::mem::size_of::<Utf8Char>()),
                            );
                            break '_changed;
                        }
                    }
                    35184372088949 => {
                        *(*pr)
                            .buffer
                            .offset(0isize) = Utf8Char::EMPTY;
                        (*pr).index = 0 as size_t;
                        break '_changed;
                    }
                    35184372088939 => {
                        if (*pr).index < size {
                            *(*pr)
                                .buffer
                                .offset((*pr).index as isize) = Utf8Char::EMPTY;
                            break '_changed;
                        }
                    }
                    35184372088951 => {
                        idx = (*pr).index;
                        while idx != 0 as size_t {
                            idx = idx.wrapping_sub(1);
                            if prompt_space(
                                (*pr)
                                    .buffer
                                    .offset(idx as isize),
                            ) == 0
                            {
                                break;
                            }
                        }
                        word_is_separators = prompt_in_list(
                            (*pr).word_separators,
                            (*pr)
                                .buffer
                                .offset(idx as isize),
                        );
                        while idx != 0 as size_t {
                            idx = idx.wrapping_sub(1);
                            if !(prompt_space(
                                (*pr)
                                    .buffer
                                    .offset(idx as isize),
                            ) != 0
                                || word_is_separators
                                    != prompt_in_list(
                                        (*pr).word_separators,
                                        (*pr)
                                            .buffer
                                            .offset(idx as isize),
                                    ))
                            {
                                continue;
                            }
                            idx = idx.wrapping_add(1);
                            break;
                        }
                        free((*pr).copied as *mut ::core::ffi::c_void);
                        (*pr).copied = xcalloc(
                            ::core::mem::size_of::<Utf8Char>(),
                            (*pr)
                                .index
                                .wrapping_sub(idx)
                                .wrapping_add(1 as size_t),
                        ) as *mut Utf8Char;
                        memcpy(
                            (*pr).copied as *mut ::core::ffi::c_void,
                            (*pr)
                                .buffer
                                .offset(idx as isize) as *const ::core::ffi::c_void,
                            (*pr)
                                .index
                                .wrapping_sub(idx)
                                .wrapping_mul(::core::mem::size_of::<Utf8Char>()),
                        );
                        memmove(
                            (*pr)
                                .buffer
                                .offset(idx as isize) as *mut ::core::ffi::c_void,
                            (*pr)
                                .buffer
                                .offset((*pr).index as isize)
                                as *const ::core::ffi::c_void,
                            size.wrapping_add(1 as size_t)
                                .wrapping_sub((*pr).index)
                                .wrapping_mul(::core::mem::size_of::<Utf8Char>()),
                        );
                        memset(
                            (*pr)
                                .buffer
                                .offset(size as isize)
                                .offset(
                                    -((*pr)
                                        .index
                                        .wrapping_sub(idx) as isize),
                                ) as *mut ::core::ffi::c_void,
                            '\0' as ::core::ffi::c_int,
                            (*pr)
                                .index
                                .wrapping_sub(idx)
                                .wrapping_mul(::core::mem::size_of::<Utf8Char>()),
                        );
                        (*pr).index = idx;
                        break '_changed;
                    }
                    35192962023454 | 17592186044518 => {
                        prompt_forward_word(pr, size, 0 as ::core::ffi::c_int, (*pr).word_separators);
                        break '_changed;
                    }
                    9007199254741061 => {
                        prompt_end_word(pr, size, b"\0".as_ptr() as *const ::core::ffi::c_char);
                        break '_changed;
                    }
                    9007199254741093 => {
                        prompt_end_word(pr, size, (*pr).word_separators);
                        break '_changed;
                    }
                    9007199254741079 => {
                        prompt_forward_word(
                            pr,
                            size,
                            1 as ::core::ffi::c_int,
                            b"\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        break '_changed;
                    }
                    9007199254741111 => {
                        prompt_forward_word(pr, size, 1 as ::core::ffi::c_int, (*pr).word_separators);
                        break '_changed;
                    }
                    9007199254741058 => {
                        prompt_backward_word(pr, b"\0".as_ptr() as *const ::core::ffi::c_char);
                        break '_changed;
                    }
                    35192962023453 | 17592186044514 => {
                        prompt_backward_word(pr, (*pr).word_separators);
                        break '_changed;
                    }
                    8589934619 | 35184372088944 => {
                        histstr = prompt_up_history(
                            &raw mut (*pr).hindex as *mut u_int,
                            (*pr)
                                .r#type
                                .0,
                        );
                        if !histstr.is_null() {
                            free((*pr).buffer as *mut ::core::ffi::c_void);
                            (*pr).buffer = utf8_fromcstr(histstr);
                            (*pr).index = utf8_strlen((*pr).buffer);
                            break '_changed;
                        }
                    }
                    8589934620 | 35184372088942 => {
                        histstr = prompt_down_history(
                            &raw mut (*pr).hindex as *mut u_int,
                            (*pr)
                                .r#type
                                .0,
                        );
                        if !histstr.is_null() {
                            free((*pr).buffer as *mut ::core::ffi::c_void);
                            (*pr).buffer = utf8_fromcstr(histstr);
                            (*pr).index = utf8_strlen((*pr).buffer);
                            break '_changed;
                        }
                    }
                    35184372088953 => {
                        if prompt_paste(pr) != 0 {
                            break '_changed;
                        }
                    }
                    35184372088948 => {
                        idx = (*pr).index;
                        if idx < size {
                            idx = idx.wrapping_add(1);
                        }
                        if idx >= 2 as size_t {
                            utf8_copy(
                                &raw mut tmp,
                                (*pr)
                                    .buffer
                                    .offset(idx.wrapping_sub(2 as size_t) as isize),
                            );
                            utf8_copy(
                                (*pr)
                                    .buffer
                                    .offset(idx.wrapping_sub(2 as size_t) as isize),
                                (*pr)
                                    .buffer
                                    .offset(idx.wrapping_sub(1 as size_t) as isize),
                            );
                            utf8_copy(
                                (*pr)
                                    .buffer
                                    .offset(idx.wrapping_sub(1 as size_t) as isize),
                                &raw mut tmp,
                            );
                            (*pr).index = idx;
                            break '_changed;
                        }
                    }
                    13 | 10 => {
                        s = utf8_tocstr((*pr).buffer);
                        if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                            prompt_add_history(
                                s,
                                (*pr)
                                    .r#type
                                    .0,
                            );
                        }
                        result = prompt_done(pr, s, redraw);
                        free(s as *mut ::core::ffi::c_void);
                        return result;
                    }
                    27 | 35184372088923 | 35184372088931 | 35184372088935 => {
                        return prompt_done(pr, ::core::ptr::null::<::core::ffi::c_char>(), redraw);
                    }
                    35184372088946 => {
                        if !(*pr).flags & PROMPT_INCREMENTAL == 0 {
                            if (*(*pr)
                                .buffer
                                .offset(0isize))
                            .len() as ::core::ffi::c_int
                                == 0 as ::core::ffi::c_int
                            {
                                prefix = '=' as ::core::ffi::c_char;
                                free((*pr).buffer as *mut ::core::ffi::c_void);
                                (*pr).buffer = utf8_fromcstr((*pr).last);
                                (*pr).index = utf8_strlen((*pr).buffer);
                            } else {
                                prefix = '-' as ::core::ffi::c_char;
                            }
                            break '_changed;
                        }
                    }
                    35184372088947 => {
                        if !(*pr).flags & PROMPT_INCREMENTAL == 0 {
                            if (*(*pr)
                                .buffer
                                .offset(0isize))
                            .len() as ::core::ffi::c_int
                                == 0 as ::core::ffi::c_int
                            {
                                prefix = '=' as ::core::ffi::c_char;
                                free((*pr).buffer as *mut ::core::ffi::c_void);
                                (*pr).buffer = utf8_fromcstr((*pr).last);
                                (*pr).index = utf8_strlen((*pr).buffer);
                            } else {
                                prefix = '+' as ::core::ffi::c_char;
                            }
                            break '_changed;
                        }
                    }
                    35184372088950 => {
                        (*pr).flags |= PROMPT_QUOTENEXT;
                    }
                    _ => {
                        break '_append_key;
                    }
                }
                *redraw = 1 as ::core::ffi::c_int;
                return prompt_key_result::PROMPT_KEY_HANDLED;
            }
        }
        let key_bits = u64::from(key);
        if key_bits <= 0x7f {
            utf8_set(&raw mut tmp, key_bits as u_char);
            if key_bits <= 0x1f || key_bits == 0x7f {
                tmp.set_width(2 as u_char);
            }
        } else if key.is_unicode() {
            utf8_to_data(key_bits as utf8_char, &raw mut tmp);
            if tmp.len() as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
                return prompt_key_result::PROMPT_KEY_HANDLED;
            }
        } else {
            return prompt_key_result::PROMPT_KEY_HANDLED;
        }
        (*pr).buffer = xreallocarray(
            (*pr).buffer as *mut ::core::ffi::c_void,
            size.wrapping_add(2 as size_t),
            ::core::mem::size_of::<Utf8Char>(),
        ) as *mut Utf8Char;
        if (*pr).index == size {
            utf8_copy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize),
                &raw mut tmp,
            );
            (*pr).index = (*pr)
                .index
                .wrapping_add(1);
            *(*pr)
                .buffer
                .offset((*pr).index as isize) = Utf8Char::EMPTY;
        } else {
            memmove(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize)
                    .offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
                (*pr)
                    .buffer
                    .offset((*pr).index as isize) as *const ::core::ffi::c_void,
                size.wrapping_add(1 as size_t)
                    .wrapping_sub((*pr).index)
                    .wrapping_mul(::core::mem::size_of::<Utf8Char>()),
            );
            utf8_copy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize),
                &raw mut tmp,
            );
            (*pr).index = (*pr)
                .index
                .wrapping_add(1);
        }
        if (*pr).flags & PROMPT_SINGLE != 0 {
            if utf8_strlen((*pr).buffer) != 1 as size_t {
                (*pr).closed = 1 as ::core::ffi::c_int;
                result = prompt_key_result::PROMPT_KEY_CLOSE;
            } else {
                s = utf8_tocstr((*pr).buffer);
                result = prompt_done(pr, s, redraw);
                free(s as *mut ::core::ffi::c_void);
            }
        }
    }
    *redraw = 1 as ::core::ffi::c_int;
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        s = utf8_tocstr((*pr).buffer);
        xasprintf(
            &raw mut cp,
            b"%c%s\0".as_ptr() as *const ::core::ffi::c_char,
            prefix as ::core::ffi::c_int,
            s,
        );
        prompt_fire_callback(
            pr,
            cp,
            prompt_key_result::PROMPT_KEY_HANDLED,
            ::core::ptr::null_mut::<::core::ffi::c_int>(),
        );
        free(cp as *mut ::core::ffi::c_void);
        free(s as *mut ::core::ffi::c_void);
    }
    return result;
}
unsafe extern "C" fn prompt_complete_add(
    mut list: *mut *mut *mut ::core::ffi::c_char,
    mut size: *mut u_int,
    mut s: *const ::core::ffi::c_char,
) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < *size {
        if strcmp(*(*list).offset(i as isize), s) == 0 as ::core::ffi::c_int {
            return;
        }
        i = i.wrapping_add(1);
    }
    *list = xreallocarray(
        *list as *mut ::core::ffi::c_void,
        (*size).wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    let c2rust_fresh0 = *size;
    *size = (*size).wrapping_add(1);
    *(*list).offset(c2rust_fresh0 as isize) = xstrdup(s);
}
unsafe extern "C" fn prompt_complete_commands(
    mut size: *mut u_int,
    mut s: *const ::core::ffi::c_char,
) -> *mut *mut ::core::ffi::c_char {
    let mut list: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut slen: size_t = strlen(s);
    let mut valuelen: size_t = 0;
    let mut o: *mut OptionEntry = ::core::ptr::null_mut::<OptionEntry>();
    let mut a: *mut OptionArrayItem = ::core::ptr::null_mut::<OptionArrayItem>();
    *size = 0 as u_int;
    for cmdent in CMD_TABLE {
        if strncmp(
            cmdent
                .name
                .as_ptr(),
            s,
            slen,
        ) == 0 as ::core::ffi::c_int
        {
            prompt_complete_add(
                &raw mut list,
                size,
                cmdent
                    .name
                    .as_ptr(),
            );
        }
    }
    o = options_get_only(global_options, b"command-alias\0".as_ptr() as *const ::core::ffi::c_char);
    's_89: {
        if !o.is_null() {
            a = options_array_first(o);
            loop {
                if a.is_null() {
                    break 's_89;
                }
                value = options_array_item_string(a);
                cp = strchr(value, '=' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
                if !cp.is_null() {
                    valuelen = cp.offset_from(value) as size_t;
                    if !(slen > valuelen || strncmp(value, s, slen) != 0 as ::core::ffi::c_int) {
                        xasprintf(
                            &raw mut tmp,
                            b"%.*s\0".as_ptr() as *const ::core::ffi::c_char,
                            valuelen as ::core::ffi::c_int,
                            value,
                        );
                        prompt_complete_add(&raw mut list, size, tmp);
                        free(tmp as *mut ::core::ffi::c_void);
                    }
                }
                a = options_array_next(a);
            }
        }
    }
    return list;
}
unsafe extern "C" fn prompt_complete_prefix(
    mut list: *mut *mut ::core::ffi::c_char,
    mut size: u_int,
) -> *mut ::core::ffi::c_char {
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut j: size_t = 0;
    if list.is_null() || size == 0 as u_int {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    out = xstrdup(*list.offset(0isize));
    i = 1 as u_int;
    while i < size {
        j = 0 as size_t;
        while *out.offset(j as isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && *(*list.offset(i as isize)).offset(j as isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        {
            if *out.offset(j as isize) as ::core::ffi::c_int
                != *(*list.offset(i as isize)).offset(j as isize) as ::core::ffi::c_int
            {
                break;
            }
            j = j.wrapping_add(1);
        }
        *out.offset(j as isize) = '\0' as ::core::ffi::c_char;
        i = i.wrapping_add(1);
    }
    return out;
}
unsafe extern "C" fn prompt_complete_sort(
    mut a: *const ::core::ffi::c_void,
    mut b: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut aa: *mut *const ::core::ffi::c_char = a as *mut *const ::core::ffi::c_char;
    let mut bb: *mut *const ::core::ffi::c_char = b as *mut *const ::core::ffi::c_char;
    return strcmp(*aa, *bb);
}
unsafe extern "C" fn prompt_clear_complete(mut pr: *mut prompt) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*pr).complete_size {
        free(
            *(*pr)
                .complete_list
                .offset(i as isize) as *mut ::core::ffi::c_void,
        );
        i = i.wrapping_add(1);
    }
    free((*pr).complete_list as *mut ::core::ffi::c_void);
    (*pr).complete_list = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    (*pr).complete_size = 0 as u_int;
    free((*pr).complete_display as *mut ::core::ffi::c_void);
    (*pr).complete_display = ::core::ptr::null_mut::<::core::ffi::c_char>();
}
unsafe extern "C" fn prompt_store_complete(
    mut pr: *mut prompt,
    mut list: *mut *mut ::core::ffi::c_char,
    mut size: u_int,
) {
    let mut display: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    prompt_clear_complete(pr);
    (*pr).complete_list = list;
    (*pr).complete_size = size;
    display = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    i = 0 as u_int;
    while i < size {
        xasprintf(
            &raw mut cp,
            b"%s %s\0".as_ptr() as *const ::core::ffi::c_char,
            display,
            *list.offset(i as isize),
        );
        free(display as *mut ::core::ffi::c_void);
        display = cp;
        i = i.wrapping_add(1);
    }
    (*pr).complete_display = display;
}
unsafe extern "C" fn prompt_complete(
    mut pr: *mut prompt,
    mut word: *const ::core::ffi::c_char,
    mut offset: u_int,
) -> *mut ::core::ffi::c_char {
    let mut list: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut size: u_int = 0 as u_int;
    let mut i: u_int = 0;
    if (*pr)
        .r#type
        .0
        != prompt_type::PROMPT_TYPE_COMMAND.0
        || offset != 0 as u_int
        || *word as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    list = prompt_complete_commands(&raw mut size, word);
    if size == 0 as u_int {
        free(list as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    qsort(
        list as *mut ::core::ffi::c_void,
        size as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
        Some(
            prompt_complete_sort
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    i = 0 as u_int;
    while i < size {
        log_debug(b"complete %u: %s\0".as_ptr() as *const ::core::ffi::c_char, i, *list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    if size == 1 as u_int {
        xasprintf(&raw mut out, b"%s \0".as_ptr() as *const ::core::ffi::c_char, *list.offset(0isize));
    } else {
        out = prompt_complete_prefix(list, size);
    }
    if !out.is_null() && strcmp(word, out) == 0 as ::core::ffi::c_int {
        free(out as *mut ::core::ffi::c_void);
        out = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if !out.is_null() || size <= 1 as u_int {
        i = 0 as u_int;
        while i < size {
            free(*list.offset(i as isize) as *mut ::core::ffi::c_void);
            i = i.wrapping_add(1);
        }
        free(list as *mut ::core::ffi::c_void);
        return out;
    }
    prompt_store_complete(pr, list, size);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
#[unsafe(export_name = "prompt_type")]
pub unsafe extern "C" fn prompt_type_0(mut r#type: *const ::core::ffi::c_char) -> prompt_type {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < PROMPT_NTYPES as u_int {
        if strcmp(r#type, prompt_type_string(prompt_type(i))) == 0 as ::core::ffi::c_int {
            return prompt_type(i);
        }
        i = i.wrapping_add(1);
    }
    return prompt_type::PROMPT_TYPE_INVALID;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_type_string(mut r#type: prompt_type) -> *const ::core::ffi::c_char {
    match r#type {
        prompt_type::PROMPT_TYPE_COMMAND => {
            return b"command\0".as_ptr() as *const ::core::ffi::c_char;
        }
        prompt_type::PROMPT_TYPE_SEARCH => {
            return b"search\0".as_ptr() as *const ::core::ffi::c_char;
        }
        prompt_type::PROMPT_TYPE_INVALID => {
            return b"invalid\0".as_ptr() as *const ::core::ffi::c_char;
        }
        _ => {}
    }
    return b"unknown\0".as_ptr() as *const ::core::ffi::c_char;
}

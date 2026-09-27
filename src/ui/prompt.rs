use crate::app::core::CoreHandle;
pub use crate::app::paste::paste_buffer;
use crate::app::paste::{paste_buffer_data, paste_get_top};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_valid_state};
use crate::format::draw::{format_draw, format_width};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create_defaults, format_create_from_state, format_expand_time, format_free,
};
pub use crate::mux::session::session;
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
use std::ffi::CString;
use std::ptr;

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
use crate::platform::libc_bindings::{free, memcpy, memmove, memset, strchr, strcmp, strlen, strncmp};
pub struct prompt {
    pub(crate) core: CoreHandle,
    pub string: *mut ::core::ffi::c_char,
    pub buffer: *mut Utf8Char,
    pub state: cmd_find_state,
    pub last: *mut ::core::ffi::c_char,
    pub index: usize,
    pub callbacks: PromptCallbacks,
    pub message_format: *mut ::core::ffi::c_char,
    pub keys: i32,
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
    pub flags: i32,
    pub closed: i32,
    pub hindex: [u32; 2],
    pub copied: *mut Utf8Char,
    pub complete_list: *mut *mut ::core::ffi::c_char,
    pub complete_size: u32,
    pub complete_display: *mut ::core::ffi::c_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_type(pub u32);
impl prompt_type {
    pub const PROMPT_TYPE_COMMAND: Self = Self(0);
    pub const PROMPT_TYPE_SEARCH: Self = Self(1);
    pub const PROMPT_TYPE_INVALID: Self = Self(255);
}
/// Input may fire again for each edit of an incremental prompt.
pub type prompt_input_cb = Box<dyn FnMut(*const ::core::ffi::c_char, prompt_key_result) -> prompt_result>;
/// Callback state belongs to the prompt and is released after its free callback fires.
pub struct PromptCallbacks {
    pub input: prompt_input_cb,
    pub on_free: Option<Box<dyn FnOnce()>>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_key_result(pub u32);
impl prompt_key_result {
    pub const PROMPT_KEY_NOT_HANDLED: Self = Self(0);
    pub const PROMPT_KEY_HANDLED: Self = Self(1);
    pub const PROMPT_KEY_CLOSE: Self = Self(2);
    pub const PROMPT_KEY_MOVE: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_result(pub u32);
impl prompt_result {
    pub const PROMPT_CONTINUE: Self = Self(0);
    pub const PROMPT_CLOSE: Self = Self(1);
}

#[repr(C)]
pub struct prompt_create_data {
    pub(crate) core: CoreHandle,
    pub fs: *const cmd_find_state,
    pub prompt: *const ::core::ffi::c_char,
    pub input: *const ::core::ffi::c_char,
    pub r#type: prompt_type,
    pub flags: i32,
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
    pub keys: i32,
    pub word_separators: *const ::core::ffi::c_char,
    pub callbacks: Option<PromptCallbacks>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_draw_data {
    pub ctx: *mut ScreenWriter,
    pub cursor_x: *mut u32,
    pub area_x: u32,
    pub area_width: u32,
    pub prompt_line: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_layout {
    pub area_x: u32,
    pub area_width: u32,
    pub content_x: u32,
    pub content_width: u32,
    pub label_width: u32,
    pub input_x: u32,
    pub cursor_x: u32,
    pub input_offset: u32,
    pub input_width: u32,
}
pub use crate::platform::libc_bindings::NULL;
pub const MODEKEY_VI: i32 = 1 as i32;
pub const PROMPT_NTYPES: i32 = 2 as i32;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NUMERIC: i32 = 0x2 as i32;
pub const PROMPT_INCREMENTAL: i32 = 0x4 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_KEY: i32 = 0x10 as i32;
pub const PROMPT_ACCEPT: i32 = 0x20 as i32;
pub const PROMPT_QUOTENEXT: i32 = 0x40 as i32;
pub const PROMPT_BSPACE_EXIT: i32 = 0x80 as i32;
pub const PROMPT_NOFREEZE: i32 = 0x100 as i32;
pub const PROMPT_COMMANDMODE: i32 = 0x200 as i32;
pub const PROMPT_ISPANE: i32 = 0x400 as i32;
pub const PROMPT_ISMODE: i32 = 0x800 as i32;
pub const PROMPT_EDITARROWS: i32 = 0x1000 as i32;
fn prompt_flags_to_string(flags: i32) -> CString {
    let mut names = Vec::new();
    for (flag, name) in [
        (PROMPT_SINGLE, "SINGLE"),
        (PROMPT_NUMERIC, "NUMERIC"),
        (PROMPT_INCREMENTAL, "INCREMENTAL"),
        (PROMPT_NOFORMAT, "NOFORMAT"),
        (PROMPT_KEY, "KEY"),
        (PROMPT_ACCEPT, "ACCEPT"),
        (PROMPT_QUOTENEXT, "QUOTENEXT"),
        (PROMPT_BSPACE_EXIT, "BSPACE_EXIT"),
        (PROMPT_NOFREEZE, "NOFREEZE"),
        (PROMPT_COMMANDMODE, "COMMANDMODE"),
        (PROMPT_ISPANE, "ISPANE"),
        (PROMPT_ISMODE, "ISMODE"),
        (PROMPT_EDITARROWS, "EDITARROWS"),
    ] {
        if flags & flag != 0 {
            names.push(name);
        }
    }
    CString::new(names.join(",")).expect("prompt flag names contain no NUL")
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_set_options(mut pd: *mut prompt_create_data, mut s: *mut session) {
    let mut oo: *mut OptionStore = ptr::null_mut();
    let mut n: u32 = 0;
    if !s.is_null() {
        oo = (*s).options;
    } else {
        oo = global_s_options;
    }
    style_apply(
        &raw mut (*pd).style,
        oo,
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    style_apply(
        &raw mut (*pd).command_style,
        oo,
        b"message-command-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    (*pd).style_str = options_get_string(oo, b"message-style\0".as_ptr() as *const ::core::ffi::c_char);
    (*pd).command_style_str =
        options_get_string(oo, b"message-command-style\0".as_ptr() as *const ::core::ffi::c_char);
    n = options_get_number(oo, b"prompt-cursor-style\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    screen_set_cursor_style(n, &mut (*pd).cstyle, &mut (*pd).cmode);
    n = options_get_number(oo, b"prompt-command-cursor-style\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    screen_set_cursor_style(n, &mut (*pd).command_cstyle, &mut (*pd).command_cmode);
    (*pd).ccolour = style_cursor_colour(oo, c"prompt-cursor-colour".as_ptr());
    (*pd).command_ccolour = style_cursor_colour(oo, c"prompt-command-cursor-colour".as_ptr());
    (*pd).message_format = options_get_string(oo, b"message-format\0".as_ptr() as *const ::core::ffi::c_char);
    (*pd).keys = options_get_number(oo, b"status-keys\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    (*pd).word_separators = options_get_string(oo, b"word-separators\0".as_ptr() as *const ::core::ffi::c_char);
}
/// Transfers callback ownership into the prompt.
pub unsafe fn prompt_create(pd: &mut prompt_create_data) -> *mut prompt {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut input: *const ::core::ffi::c_char = (*pd).input;
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    let pr = Box::into_raw(Box::new(prompt {
        core: pd.core,
        string: xstrdup(pd.prompt),
        buffer: ptr::null_mut(),
        state: cmd_find_state::default(),
        last: ptr::null_mut(),
        index: 0,
        callbacks: pd
            .callbacks
            .take()
            .expect("prompt callback missing"),
        message_format: xstrdup(pd.message_format),
        keys: pd.keys,
        word_separators: xstrdup(pd.word_separators),
        style: pd.style,
        command_style: pd.command_style,
        style_str: xstrdup(pd.style_str),
        command_style_str: xstrdup(pd.command_style_str),
        cstyle: pd.cstyle,
        command_cstyle: pd.command_cstyle,
        ccolour: pd.ccolour,
        command_ccolour: pd.command_ccolour,
        cmode: pd.cmode,
        command_cmode: pd.command_cmode,
        r#type: pd.r#type,
        flags: pd.flags,
        closed: 0,
        hindex: [0; 2],
        copied: ptr::null_mut(),
        complete_list: ptr::null_mut(),
        complete_size: 0,
        complete_display: ptr::null_mut(),
    }));
    // SAFETY: a creator's target outlives `prompt_create`, which copies it.
    if let Some(target) = (*pd)
        .fs
        .as_ref()
    {
        ft = format_create_from_state((*pd).core, ptr::null_mut(), ptr::null_mut(), target);
        cmd_find_copy_state(&mut (*pr).state, target);
    } else {
        ft = format_create_defaults(
            (*pd).core,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        cmd_find_clear_state(&mut (*pr).state, FindFlags::empty());
    }
    if input.is_null() {
        input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*pd).flags & PROMPT_NOFORMAT != 0 {
        tmp = xstrdup(input);
    } else {
        tmp = format_expand_time(ft, input);
    }
    if (*pd).flags & PROMPT_INCREMENTAL != 0 {
        (*pr).last = xstrdup(tmp);
        (*pr).buffer = utf8_fromcstr(b"\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        (*pr).last = ptr::null_mut();
        (*pr).buffer = utf8_fromcstr(tmp);
    }
    (*pr).index = utf8_strlen((*pr).buffer);
    free(tmp as *mut ::core::ffi::c_void);
    format_free(ft);
    return pr;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_free(mut pr: *mut prompt) {
    if !pr.is_null() {
        if let Some(on_free) = (*pr)
            .callbacks
            .on_free
            .take()
        {
            on_free();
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
        drop(Box::from_raw(pr));
    }
}
unsafe fn prompt_fire_callback(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
    mut r#type: prompt_key_result,
    mut redraw: *mut i32,
) -> i32 {
    let mut result: prompt_result = prompt_result::PROMPT_CONTINUE;
    result = ((*pr)
        .callbacks
        .input)(s, r#type);
    if result.0 == prompt_result::PROMPT_CLOSE.0 {
        (*pr).closed = 1 as i32;
        return 1 as i32;
    }
    if !redraw.is_null() {
        *redraw = 1 as i32;
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_incremental_start(mut pr: *mut prompt) {
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        tmp = utf8_tocstr((*pr).buffer);
        xasprintf(&raw mut cp, b"=%s\0".as_ptr() as *const ::core::ffi::c_char, tmp);
        prompt_fire_callback(pr, cp, prompt_key_result::PROMPT_KEY_HANDLED, ptr::null_mut());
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
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    if cmd_find_valid_state(&(*pr).state) != 0 {
        ft = format_create_from_state((*pr).core, ptr::null_mut(), ptr::null_mut(), &(*pr).state);
    } else {
        ft = format_create_defaults(
            (*pr).core,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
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
    memset(&raw mut (*pr).hindex as *mut u32 as *mut ::core::ffi::c_void, 0 as i32, size_of::<[u32; 2]>());
    (*pr).closed = 0 as i32;
    prompt_clear_complete(pr);
    format_free(ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_closed(mut pr: *mut prompt) -> i32 {
    return (*pr).closed;
}
unsafe fn prompt_redraw_character(
    mut ctx: *mut ScreenWriter,
    mut offset: u32,
    mut pwidth: u32,
    mut width: *mut u32,
    mut gc: *mut Cell,
    mut ud: *const Utf8Char,
) -> i32 {
    let mut ch: u8 = 0;
    if *width < offset {
        *width += u32::from((*ud).width());
        return 1;
    }
    if *width >= offset + pwidth {
        return 0;
    }
    *width += u32::from((*ud).width());
    if *width > offset + pwidth {
        return 0 as i32;
    }
    ch = (*ud).first_byte();
    if (*ud).len() as i32 == 1 as i32 && (ch as i32 <= 0x1f as i32 || ch as i32 == 0x7f as i32) {
        let caret = (if ch as i32 == 0x7f as i32 {
            '?' as i32
        } else {
            ch as i32 | 0x40 as i32
        }) as u8;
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
    return 1 as i32;
}
unsafe fn prompt_redraw_quote(
    mut pr: *const prompt,
    mut pcursor: u32,
    mut input_x: u32,
    mut ctx: *mut ScreenWriter,
    mut offset: u32,
    mut pw: u32,
    mut w: *mut u32,
    mut gc: *mut Cell,
) -> i32 {
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let writer = &*ctx;
    let screen = &*writer.screen;
    if (*pr).flags & PROMPT_QUOTENEXT != 0 && pcursor >= offset && screen.cursor_x == input_x + pcursor - offset
    {
        utf8_set(&raw mut ud, '^' as u8);
        return prompt_redraw_character(ctx, offset, pw, w, gc, &raw mut ud);
    }
    return 1 as i32;
}
unsafe fn prompt_draw_complete(
    mut pr: *mut prompt,
    mut ctx: *mut ScreenWriter,
    mut ax: u32,
    mut aw: u32,
    mut cx: u32,
    mut py: u32,
    mut base: *const Cell,
) {
    let mut gc: Cell = Cell::default();
    let mut ud: *mut Utf8Char = ptr::null_mut();
    let mut avail: u32 = 0;
    let mut width: u32 = 0;
    let mut i: u32 = 0;
    if (*pr)
        .complete_display
        .is_null()
    {
        return;
    }
    if (*pr).index != utf8_strlen((*pr).buffer) {
        return;
    }
    if cx < ax || cx - (ax) >= aw {
        return;
    }
    avail = aw - (cx - (ax));
    memcpy(&raw mut gc as *mut ::core::ffi::c_void, base as *const ::core::ffi::c_void, size_of::<Cell>());
    gc.attributes
        .insert(CellAttributes::UNDERSCORE);
    screen_write_cursormove(ctx, Some(cx), Some(py), false);
    width = 0 as u32;
    ud = utf8_fromcstr((*pr).complete_display);
    i = 0 as u32;
    while (*ud.offset(i as isize)).len() as i32 != 0 as i32 {
        if width + ((*ud.offset(i as isize)).width() as u32) > avail {
            break;
        }
        utf8_copy(&raw mut gc.character, ud.offset(i as isize));
        screen_write_cell(ctx, &raw mut gc);
        width = width + ((*ud.offset(i as isize)).width() as u32);
        i += 1;
    }
    free(ud as *mut ::core::ffi::c_void);
}
unsafe fn prompt_format_tree(mut pr: *mut prompt) -> *mut format_tree {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    if cmd_find_valid_state(&(*pr).state) != 0 {
        ft = format_create_from_state((*pr).core, ptr::null_mut(), ptr::null_mut(), &(*pr).state);
    } else {
        ft = format_create_defaults(
            (*pr).core,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
    }
    tmp = utf8_tocstr((*pr).buffer);
    format_add(ft, b"prompt_input\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(tmp));
    free(tmp as *mut ::core::ffi::c_void);
    let flag_names = prompt_flags_to_string((*pr).flags);
    format_add(ft, b"prompt_flags\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.c_str(flag_names.as_ptr())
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
unsafe fn prompt_expand1(mut pr: *mut prompt, mut ft: *mut format_tree) -> *mut ::core::ffi::c_char {
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    prompt = format_expand_time(ft, (*pr).string);
    format_add(ft, b"message\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(prompt));
    expanded = format_expand_time(ft, (*pr).message_format);
    free(prompt as *mut ::core::ffi::c_void);
    return expanded;
}
unsafe fn prompt_effective_style(mut pr: *mut prompt, mut sy: *mut Style, mut ft: *mut format_tree) {
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let mut gc: *mut Cell = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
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
unsafe fn prompt_layout(
    mut pr: *mut prompt,
    mut ax: u32,
    mut aw: u32,
    mut pl: *mut prompt_layout,
    mut expanded: *mut *mut ::core::ffi::c_char,
    mut sy: *mut Style,
) {
    let mut local: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut pcursor: u32 = 0;
    let mut pwidth: u32 = 0;
    let mut end: u32 = 0;
    let mut width: u32 = 0;
    let mut offset: u32 = 0;
    let mut avail: u32 = 0;
    ptr::write_bytes(pl, 0, 1);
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
    if aw == 0 as u32 {
        free(local as *mut ::core::ffi::c_void);
        return;
    }
    (*pl).label_width = format_width(*expanded);
    if (*pl).label_width > aw {
        (*pl).label_width = aw;
    }
    pcursor = utf8_strwidth((*pr).buffer, (*pr).index as isize);
    // C's -1 means the whole buffer.
    pwidth = utf8_strwidth((*pr).buffer, -1);
    if (*pr).flags & PROMPT_QUOTENEXT != 0 {
        pwidth += 1;
    }
    // label_width is clamped to aw, so the input area does not underflow.
    avail = aw - (*pl).label_width;
    if avail == 0 {
        (*pl).input_offset = 0;
        (*pl).input_width = 0;
        (*pl).cursor_x = (*pl).label_width;
    } else {
        if pcursor >= avail {
            offset = pcursor - avail + 1;
            width = avail;
        } else {
            offset = 0;
            width = pwidth;
        }
        if width > avail {
            width = avail;
        }
        (*pl).input_offset = offset;
        (*pl).input_width = width;
        (*pl).cursor_x = (*pl).label_width + pcursor - offset;
    }
    (*pl).content_width = (*pl).label_width + (*pl).input_width;
    if !(*pr)
        .complete_display
        .is_null()
        && (*pr).index == utf8_strlen((*pr).buffer)
        && (*pl).cursor_x < aw
    {
        avail = aw - (*pl).cursor_x;
        width = utf8_cstrwidth((*pr).complete_display);
        if width > avail {
            width = avail;
        }
        end = (*pl).cursor_x + width;
        if end > (*pl).content_width {
            (*pl).content_width = end;
        }
    }
    if (*pl).content_width > aw {
        (*pl).content_width = aw;
    }
    if !sy.is_null() {
        let slack = aw - (*pl).content_width;
        match (*sy).align {
            Align::Centre | Align::AbsoluteCentre => {
                (*pl).content_x = ax + slack / 2;
            }
            Align::Right => {
                (*pl).content_x = ax + slack;
            }
            _ => {
                (*pl).content_x = ax;
            }
        }
    } else {
        (*pl).content_x = ax;
    }
    (*pl).input_x = (*pl).content_x + (*pl).label_width;
    (*pl).cursor_x += (*pl).content_x;
    free(local as *mut ::core::ffi::c_void);
}
unsafe fn prompt_mouse_complete(
    mut pr: *mut prompt,
    mut x: u32,
    mut cx: u32,
    mut ax: u32,
    mut aw: u32,
    mut redraw: *mut i32,
) -> prompt_key_result {
    let mut replace: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut avail: u32 = 0;
    let mut clicked: u32 = 0;
    let mut end: u32 = 0;
    let mut i: u32 = 0;
    let mut start: u32 = 0;
    let mut width: u32 = 0;
    if (*pr)
        .complete_display
        .is_null()
        || (*pr).complete_size == 0 as u32
    {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if (*pr).index != utf8_strlen((*pr).buffer) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if cx < ax || cx - (ax) >= aw || x < cx {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    avail = aw - (cx - (ax));
    clicked = x - (cx);
    width = utf8_cstrwidth((*pr).complete_display);
    if width > avail {
        width = avail;
    }
    if clicked >= width {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    end = 0 as u32;
    i = 0 as u32;
    while i < (*pr).complete_size {
        start = end + (1 as u32);
        end = start
            + (utf8_cstrwidth(
                *(*pr)
                    .complete_list
                    .offset(i as isize),
            ));
        if clicked < start || clicked >= end {
            i += 1;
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
                    *redraw = 1 as i32;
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
    let mut ax: u32 = (*pd).area_x;
    let mut py: u32 = (*pd).prompt_line;
    let mut cx: *mut u32 = ptr::null_mut();
    let mut aw: u32 = (*pd).area_width;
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
    let mut i: u32 = 0;
    let mut width: u32 = 0;
    let mut pcursor: u32 = 0;
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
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
        size_of::<Cell>(),
    );
    cx = (*pd).cursor_x;
    *cx = pl.cursor_x;
    screen_write_cursormove(ctx, Some(ax), Some(py), false);
    if sy.fill != Colour::Default {
        screen_write_clearcharacter(ctx, aw, sy.fill);
    }
    pcursor = utf8_strwidth((*pr).buffer, (*pr).index as isize);
    if pl.content_width != 0 as u32 {
        screen_write_cursormove(ctx, Some(pl.content_x), Some(py), false);
        if pl.label_width != 0 as u32 {
            format_draw(ctx, &raw mut gc, pl.label_width, expanded, ptr::null_mut(), 0 as i32);
        }
        screen_write_cursormove(ctx, Some(pl.input_x), Some(py), false);
        width = 0 as u32;
        i = 0 as u32;
        let input = (*pr).buffer;
        while {
            // SAFETY: the prompt buffer is NUL-terminated and i advances one element at a time.
            let character = &*input.offset(i as isize);
            character.len() as i32 != 0 as i32
        } {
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
                input.offset(i as isize),
            ) == 0
            {
                break;
            }
            i += 1;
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
    mut x: u32,
    mut ax: u32,
    mut aw: u32,
    mut redraw: *mut i32,
) -> prompt_key_result {
    let mut ud: *mut Utf8Char = ptr::null_mut();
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
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut pwidth: u32 = 0;
    let mut width: u32 = 0;
    let mut target: u32 = 0;
    let mut idx: usize = 0;
    if x < ax || x >= ax + (aw) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    prompt_layout(pr, ax, aw, &raw mut pl, &raw mut expanded, &raw mut sy);
    free(expanded as *mut ::core::ffi::c_void);
    if pl.input_width == 0 as u32 {
        return prompt_key_result::PROMPT_KEY_HANDLED;
    }
    // C's -1 means the whole buffer.
    pwidth = utf8_strwidth((*pr).buffer, -1);
    if (*pr).flags & PROMPT_QUOTENEXT != 0 {
        pwidth = pwidth + (1);
    }
    result = prompt_mouse_complete(pr, x, pl.cursor_x, pl.content_x, pl.content_width, redraw);
    if result.0 != prompt_key_result::PROMPT_KEY_NOT_HANDLED.0 {
        return result;
    }
    if x <= pl.input_x {
        target = pl.input_offset;
    } else {
        target = pl.input_offset + (x) - (pl.input_x);
    }
    if target > pwidth {
        target = pwidth;
    }
    width = 0 as u32;
    idx = 0 as usize;
    let input = (*pr).buffer;
    while {
        // SAFETY: the prompt buffer is NUL-terminated and idx advances one element at a time.
        let character = &*input.offset(idx as isize);
        character.len() as i32 != 0 as i32
    } {
        ud = input.offset(idx as isize);
        if width >= target {
            break;
        }
        width = width + ((*ud).width() as u32);
        idx += 1;
    }
    if idx == (*pr).index {
        return prompt_key_result::PROMPT_KEY_HANDLED;
    }
    (*pr).index = idx;
    prompt_clear_complete(pr);
    if !redraw.is_null() {
        *redraw = 1 as i32;
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
unsafe fn prompt_in_list(mut ws: *const ::core::ffi::c_char, mut ud: *const Utf8Char) -> i32 {
    if (*ud).len() as i32 != 1 as i32 || (*ud).width() as i32 != 1 as i32 {
        return 0 as i32;
    }
    return !(strchr(ws, (*ud).first_byte() as i32) as *const ::core::ffi::c_char).is_null() as i32;
}
unsafe fn prompt_space(mut ud: *const Utf8Char) -> i32 {
    if (*ud).len() as i32 != 1 as i32 || (*ud).width() as i32 != 1 as i32 {
        return 0 as i32;
    }
    return ((*ud).first_byte() as i32 == ' ' as i32) as i32;
}
unsafe fn prompt_keypad_key(mut key: Key) -> Key {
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
unsafe fn prompt_translate_key(
    mut pr: *mut prompt,
    mut key: Key,
    mut new_key: *mut Key,
    mut redraw: *mut i32,
) -> i32 {
    if !(*pr).flags & PROMPT_COMMANDMODE != 0 {
        match u64::from(key) {
            35184372088929 | 35184372088931 | 35184372088933 | 35184372088935 | 35184372088936 | 9
            | 35184372088939 | 35184372088942 | 35184372088944 | 35184372088948 | 35184372088949
            | 35184372088950 | 35184372088951 | 35184372088953 | 10 | 13 | 35192962023453 | 35192962023454
            | 8589934599 | 8589934613 | 8589934620 | 8589934615 | 8589934614 | 8589934621 | 8589934622
            | 8589934619 => {
                *new_key = key;
                return 1 as i32;
            }
            27 | 35184372088923 => {
                (*pr).flags |= PROMPT_COMMANDMODE;
                if (*pr).index != 0 as usize {
                    (*pr).index = (*pr).index - (1);
                }
                *redraw = 1 as i32;
                return 0 as i32;
            }
            _ => {}
        }
        *new_key = key;
        return 2 as i32;
    }
    match u64::from(key) {
        8589934599 => {
            *new_key = Key::LEFT;
            return 1 as i32;
        }
        65 | 73 | 67 | 115 | 97 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as i32;
        }
        83 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as i32;
            *new_key = Key::from_char('u') | KeyModifiers::CTRL;
            return 1 as i32;
        }
        105 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as i32;
            return 0 as i32;
        }
        27 | 35184372088923 => return 0 as i32,
        _ => {}
    }
    match u64::from(key) {
        65 | 36 => {
            *new_key = Key::END;
            return 1 as i32;
        }
        73 | 48 | 94 => {
            *new_key = Key::HOME;
            return 1 as i32;
        }
        67 | 68 => {
            *new_key = Key::from_char('k') | KeyModifiers::CTRL;
            return 1 as i32;
        }
        8589934599 | 88 => {
            *new_key = Key::BSPACE;
            return 1 as i32;
        }
        98 => {
            *new_key = Key::from_char('b') | KeyModifiers::META;
            return 1 as i32;
        }
        66 => {
            *new_key = Key::from_char('B') | KeyModifiers::VI;
            return 1 as i32;
        }
        100 => {
            *new_key = Key::from_char('u') | KeyModifiers::CTRL;
            return 1 as i32;
        }
        101 => {
            *new_key = Key::from_char('e') | KeyModifiers::VI;
            return 1 as i32;
        }
        69 => {
            *new_key = Key::from_char('E') | KeyModifiers::VI;
            return 1 as i32;
        }
        119 => {
            *new_key = Key::from_char('w') | KeyModifiers::VI;
            return 1 as i32;
        }
        87 => {
            *new_key = Key::from_char('W') | KeyModifiers::VI;
            return 1 as i32;
        }
        112 => {
            *new_key = Key::from_char('y') | KeyModifiers::CTRL;
            return 1 as i32;
        }
        113 => {
            *new_key = Key::from_char('c') | KeyModifiers::CTRL;
            return 1 as i32;
        }
        115 | 8589934613 | 120 => {
            *new_key = Key::DC;
            return 1 as i32;
        }
        8589934620 | 106 => {
            *new_key = Key::DOWN;
            return 1 as i32;
        }
        8589934621 | 104 => {
            *new_key = Key::LEFT;
            return 1 as i32;
        }
        97 | 8589934622 | 108 => {
            *new_key = Key::RIGHT;
            return 1 as i32;
        }
        8589934619 | 107 => {
            *new_key = Key::UP;
            return 1 as i32;
        }
        35184372088936 | 35184372088931 | 10 | 13 => return 1 as i32,
        _ => {}
    }
    return 0 as i32;
}
unsafe fn prompt_paste(mut pr: *mut prompt) -> i32 {
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut bufdata: *const ::core::ffi::c_char = ptr::null();
    let mut size: usize = 0;
    let mut n: usize = 0;
    let mut bufsize: usize = 0;
    let mut i: usize = 0;
    let mut ud: *mut Utf8Char = ptr::null_mut();
    let mut udp: *mut Utf8Char = ptr::null_mut();
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    size = utf8_strlen((*pr).buffer);
    if !(*pr)
        .copied
        .is_null()
    {
        ud = (*pr).copied;
        n = utf8_strlen((*pr).copied);
    } else {
        pb = paste_get_top(ptr::null_mut());
        if pb.is_null() {
            return 0 as i32;
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        udp = xreallocarray(NULL, bufsize + (1 as usize), size_of::<Utf8Char>()) as *mut Utf8Char;
        ud = udp;
        i = 0;
        while i != bufsize {
            more = utf8_open(udp, *bufdata.offset(i as isize) as u8);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    i += 1;
                    if !(i != bufsize && more.0 == utf8_state::UTF8_MORE.0) {
                        break;
                    }
                    more = utf8_append(udp, *bufdata.offset(i as isize) as u8);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    udp = udp.offset(1);
                    continue;
                } else {
                    i -= (*udp).decoded_len();
                }
            }
            if *bufdata.offset(i as isize) as i32 <= 31 as i32
                || *bufdata.offset(i as isize) as i32 >= 127 as i32
            {
                break;
            }
            utf8_set(udp, *bufdata.offset(i as isize) as u8);
            udp = udp.offset(1);
            i += 1;
        }
        *udp = Utf8Char::EMPTY;
        n = udp.offset_from(ud) as usize;
    }
    if n != 0 as usize {
        (*pr).buffer = xreallocarray(
            (*pr).buffer as *mut ::core::ffi::c_void,
            size + (n) + (1 as usize),
            size_of::<Utf8Char>(),
        ) as *mut Utf8Char;
        if (*pr).index == size {
            memcpy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize) as *mut ::core::ffi::c_void,
                ud as *const ::core::ffi::c_void,
                n * (size_of::<Utf8Char>()),
            );
            (*pr).index = (*pr).index + (n);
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
                (size + 1 - (*pr).index) * size_of::<Utf8Char>(),
            );
            memcpy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize) as *mut ::core::ffi::c_void,
                ud as *const ::core::ffi::c_void,
                n * (size_of::<Utf8Char>()),
            );
            (*pr).index = (*pr).index + (n);
        }
    }
    if ud != (*pr).copied {
        free(ud as *mut ::core::ffi::c_void);
    }
    return 1 as i32;
}
unsafe fn prompt_replace_complete(mut pr: *mut prompt, mut s: *const ::core::ffi::c_char) -> i32 {
    let mut word: [::core::ffi::c_char; 64] = [0; 64];
    let mut allocated: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut size: usize = 0;
    let mut n: usize = 0;
    let mut off: usize = 0;
    let mut idx: usize = 0;
    let mut used: usize = 0;
    let mut first: *mut Utf8Char = ptr::null_mut();
    let mut last: *mut Utf8Char = ptr::null_mut();
    let mut ud: *mut Utf8Char = ptr::null_mut();
    idx = (*pr).index;
    if idx != 0 as usize {
        idx -= 1;
    }
    size = utf8_strlen((*pr).buffer);
    first = (*pr)
        .buffer
        .offset(idx as isize);
    while first > (*pr).buffer && prompt_space(first) == 0 {
        first = first.offset(-1);
    }
    while (*first).len() as i32 != 0 as i32 && prompt_space(first) != 0 {
        first = first.offset(1);
    }
    last = (*pr)
        .buffer
        .offset(idx as isize);
    while (*last).len() as i32 != 0 as i32 && prompt_space(last) == 0 {
        last = last.offset(1);
    }
    while last > (*pr).buffer && prompt_space(last) != 0 {
        last = last.offset(-1);
    }
    if (*last).len() as i32 != 0 as i32 {
        last = last.offset(1);
    }
    if last < first {
        return 0 as i32;
    }
    if s.is_null() {
        used = 0 as usize;
        ud = first;
        while ud < last {
            if used + ((*ud).len() as usize) >= size_of::<[::core::ffi::c_char; 64]>() {
                break;
            }
            memcpy(
                (&raw mut word as *mut ::core::ffi::c_char).offset(used as isize) as *mut ::core::ffi::c_void,
                (*ud).as_ptr() as *const ::core::ffi::c_void,
                (*ud).len() as usize,
            );
            used = used + ((*ud).len() as usize);
            ud = ud.offset(1);
        }
        if ud != last {
            return 0 as i32;
        }
        word[used] = '\0' as ::core::ffi::c_char;
    }
    if s.is_null() {
        allocated = prompt_complete(
            pr,
            &raw mut word as *mut ::core::ffi::c_char,
            first.offset_from((*pr).buffer) as u32,
        );
        if allocated.is_null() {
            return 0 as i32;
        }
        s = allocated;
    }
    n = size - (last.offset_from((*pr).buffer) as usize) + (1 as usize);
    memmove(first as *mut ::core::ffi::c_void, last as *const ::core::ffi::c_void, n * (size_of::<Utf8Char>()));
    size = size - (last.offset_from(first) as usize);
    size = size + (strlen(s));
    off = first.offset_from((*pr).buffer) as usize;
    (*pr).buffer =
        xreallocarray((*pr).buffer as *mut ::core::ffi::c_void, size + (1 as usize), size_of::<Utf8Char>())
            as *mut Utf8Char;
    first = (*pr)
        .buffer
        .offset(off as isize);
    memmove(
        first.offset(strlen(s) as isize) as *mut ::core::ffi::c_void,
        first as *const ::core::ffi::c_void,
        n * (size_of::<Utf8Char>()),
    );
    idx = 0 as usize;
    while idx < strlen(s) {
        utf8_set(first.offset(idx as isize), *s.offset(idx as isize) as u8);
        idx += 1;
    }
    (*pr).index = (first.offset_from((*pr).buffer) as usize) + (strlen(s));
    free(allocated as *mut ::core::ffi::c_void);
    return 1 as i32;
}
unsafe fn prompt_forward_word(
    mut pr: *mut prompt,
    mut size: usize,
    mut vi: i32,
    mut separators: *const ::core::ffi::c_char,
) {
    let mut idx: usize = (*pr).index;
    let mut word_is_separators: i32 = 0;
    if vi == 0 {
        while idx != size
            && prompt_space(
                (*pr)
                    .buffer
                    .offset(idx as isize),
            ) != 0
        {
            idx += 1;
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
        ) == 0) as i32;
    loop {
        idx += 1;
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
                    idx += 1;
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
unsafe fn prompt_end_word(mut pr: *mut prompt, mut size: usize, mut separators: *const ::core::ffi::c_char) {
    let mut idx: usize = (*pr).index;
    let mut word_is_separators: i32 = 0;
    if idx == size {
        return;
    }
    loop {
        idx += 1;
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
        idx += 1;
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
    // The loop advanced idx at least once from a cell before the end.
    (*pr).index = idx - 1;
}
unsafe fn prompt_backward_word(mut pr: *mut prompt, mut separators: *const ::core::ffi::c_char) {
    let mut idx: usize = (*pr).index;
    let mut word_is_separators: i32 = 0;
    while idx != 0 as usize {
        idx -= 1;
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
    while idx != 0 as usize {
        idx -= 1;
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
        idx += 1;
        break;
    }
    (*pr).index = idx;
}
unsafe fn prompt_done(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
    mut redraw: *mut i32,
) -> prompt_key_result {
    if prompt_fire_callback(pr, s, prompt_key_result::PROMPT_KEY_CLOSE, redraw) != 0 {
        return prompt_key_result::PROMPT_KEY_CLOSE;
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
unsafe fn prompt_check_move(mut pr: *mut prompt, mut key: Key) -> prompt_key_result {
    let mut s: *mut ::core::ffi::c_char = ptr::null_mut();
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
    if prompt_fire_callback(pr, s, prompt_key_result::PROMPT_KEY_MOVE, ptr::null_mut()) != 0 {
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
    mut redraw: *mut i32,
) -> prompt_key_result {
    let mut s: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prefix: ::core::ffi::c_char = '=' as ::core::ffi::c_char;
    let mut histstr: *const ::core::ffi::c_char = ptr::null();
    let mut size: usize = 0;
    let mut idx: usize = 0;
    let mut tmp: Utf8Char = Utf8Char::EMPTY;
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_HANDLED;
    let mut word_is_separators: i32 = 0;
    (*pr).closed = 0 as i32;
    prompt_clear_complete(pr);
    if (*pr).flags & PROMPT_KEY != 0 {
        let ks = key_to_cstring(key, false);
        if prompt_fire_callback(pr, ks.as_ptr(), prompt_key_result::PROMPT_KEY_CLOSE, ptr::null_mut()) == 0 {
            (*pr).closed = 1 as i32;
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
                    if prompt_fire_callback(pr, s, prompt_key_result::PROMPT_KEY_CLOSE, ptr::null_mut()) == 0 {
                        (*pr).closed = 1 as i32;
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
                        if (*pr).index > 0 as usize {
                            (*pr).index = (*pr).index - (1);
                        }
                    }
                    8589934622 | 35184372088934 => {
                        if (*pr).index < size {
                            (*pr).index = (*pr).index + (1);
                        }
                    }
                    8589934614 | 35184372088929 => {
                        if (*pr).index != 0 as usize {
                            (*pr).index = 0 as usize;
                        }
                    }
                    8589934615 | 35184372088933 => {
                        if (*pr).index != size {
                            (*pr).index = size;
                        }
                    }
                    9 => {
                        if prompt_replace_complete(pr, ptr::null()) != 0 {
                            break '_changed;
                        }
                    }
                    8589934599 | 35184372088936 => {
                        if (*pr).flags & PROMPT_BSPACE_EXIT != 0 && size == 0 as usize {
                            return prompt_done(pr, ptr::null(), redraw);
                        }
                        if (*pr).index != 0 as usize {
                            if (*pr).index == size {
                                (*pr).index = (*pr).index - (1);
                                *(*pr)
                                    .buffer
                                    .offset((*pr).index as isize) = Utf8Char::EMPTY;
                            } else {
                                memmove(
                                    (*pr)
                                        .buffer
                                        .offset((*pr).index as isize)
                                        .offset(-(1 as i32 as isize))
                                        as *mut ::core::ffi::c_void,
                                    (*pr)
                                        .buffer
                                        .offset((*pr).index as isize)
                                        as *const ::core::ffi::c_void,
                                    (size + 1 - (*pr).index) * size_of::<Utf8Char>(),
                                );
                                (*pr).index = (*pr).index - (1);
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
                                    .offset(1 as i32 as isize)
                                    as *const ::core::ffi::c_void,
                                (size - (*pr).index) * size_of::<Utf8Char>(),
                            );
                            break '_changed;
                        }
                    }
                    35184372088949 => {
                        *(*pr)
                            .buffer
                            .offset(0isize) = Utf8Char::EMPTY;
                        (*pr).index = 0 as usize;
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
                        while idx != 0 as usize {
                            idx -= 1;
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
                        while idx != 0 as usize {
                            idx -= 1;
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
                            idx += 1;
                            break;
                        }
                        free((*pr).copied as *mut ::core::ffi::c_void);
                        (*pr).copied =
                            xcalloc(size_of::<Utf8Char>(), (*pr).index - (idx) + (1 as usize)) as *mut Utf8Char;
                        memcpy(
                            (*pr).copied as *mut ::core::ffi::c_void,
                            (*pr)
                                .buffer
                                .offset(idx as isize) as *const ::core::ffi::c_void,
                            ((*pr).index - idx) * size_of::<Utf8Char>(),
                        );
                        memmove(
                            (*pr)
                                .buffer
                                .offset(idx as isize) as *mut ::core::ffi::c_void,
                            (*pr)
                                .buffer
                                .offset((*pr).index as isize)
                                as *const ::core::ffi::c_void,
                            (size + 1 - (*pr).index) * size_of::<Utf8Char>(),
                        );
                        memset(
                            (*pr)
                                .buffer
                                .offset(size as isize)
                                .offset(-(((*pr).index - idx) as isize))
                                as *mut ::core::ffi::c_void,
                            '\0' as i32,
                            ((*pr).index - idx) * size_of::<Utf8Char>(),
                        );
                        (*pr).index = idx;
                        break '_changed;
                    }
                    35192962023454 | 17592186044518 => {
                        prompt_forward_word(pr, size, 0 as i32, (*pr).word_separators);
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
                        prompt_forward_word(pr, size, 1 as i32, b"\0".as_ptr() as *const ::core::ffi::c_char);
                        break '_changed;
                    }
                    9007199254741111 => {
                        prompt_forward_word(pr, size, 1 as i32, (*pr).word_separators);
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
                            &raw mut (*pr).hindex as *mut u32,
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
                            &raw mut (*pr).hindex as *mut u32,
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
                            idx += 1;
                        }
                        if idx >= 2 as usize {
                            utf8_copy(
                                &raw mut tmp,
                                (*pr)
                                    .buffer
                                    .offset((idx - 2) as isize),
                            );
                            utf8_copy(
                                (*pr)
                                    .buffer
                                    .offset((idx - 2) as isize),
                                (*pr)
                                    .buffer
                                    .offset((idx - 1) as isize),
                            );
                            utf8_copy(
                                (*pr)
                                    .buffer
                                    .offset((idx - 1) as isize),
                                &raw mut tmp,
                            );
                            (*pr).index = idx;
                            break '_changed;
                        }
                    }
                    13 | 10 => {
                        s = utf8_tocstr((*pr).buffer);
                        if *s as i32 != '\0' as i32 {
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
                        return prompt_done(pr, ptr::null(), redraw);
                    }
                    35184372088946 => {
                        if !(*pr).flags & PROMPT_INCREMENTAL == 0 {
                            // SAFETY: every prompt buffer has a terminating element.
                            let prompt = &*pr;
                            let first_character = &*prompt.buffer;
                            if first_character.len() as i32 == 0 as i32 {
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
                            // SAFETY: every prompt buffer has a terminating element.
                            let prompt = &*pr;
                            let first_character = &*prompt.buffer;
                            if first_character.len() as i32 == 0 as i32 {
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
                *redraw = 1 as i32;
                return prompt_key_result::PROMPT_KEY_HANDLED;
            }
        }
        let key_bits = u64::from(key);
        if key_bits <= 0x7f {
            utf8_set(&raw mut tmp, key_bits as u8);
            if key_bits <= 0x1f || key_bits == 0x7f {
                tmp.set_width(2 as u8);
            }
        } else if key.is_unicode() {
            utf8_to_data(key_bits as utf8_char, &raw mut tmp);
            if tmp.len() as i32 == 0 as i32 {
                return prompt_key_result::PROMPT_KEY_HANDLED;
            }
        } else {
            return prompt_key_result::PROMPT_KEY_HANDLED;
        }
        (*pr).buffer =
            xreallocarray((*pr).buffer as *mut ::core::ffi::c_void, size + (2 as usize), size_of::<Utf8Char>())
                as *mut Utf8Char;
        if (*pr).index == size {
            utf8_copy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize),
                &raw mut tmp,
            );
            (*pr).index = (*pr).index + (1);
            *(*pr)
                .buffer
                .offset((*pr).index as isize) = Utf8Char::EMPTY;
        } else {
            memmove(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize)
                    .offset(1 as i32 as isize) as *mut ::core::ffi::c_void,
                (*pr)
                    .buffer
                    .offset((*pr).index as isize) as *const ::core::ffi::c_void,
                (size + 1 - (*pr).index) * size_of::<Utf8Char>(),
            );
            utf8_copy(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize),
                &raw mut tmp,
            );
            (*pr).index = (*pr).index + (1);
        }
        if (*pr).flags & PROMPT_SINGLE != 0 {
            if utf8_strlen((*pr).buffer) != 1 as usize {
                (*pr).closed = 1 as i32;
                result = prompt_key_result::PROMPT_KEY_CLOSE;
            } else {
                s = utf8_tocstr((*pr).buffer);
                result = prompt_done(pr, s, redraw);
                free(s as *mut ::core::ffi::c_void);
            }
        }
    }
    *redraw = 1 as i32;
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        s = utf8_tocstr((*pr).buffer);
        xasprintf(&raw mut cp, b"%c%s\0".as_ptr() as *const ::core::ffi::c_char, prefix as i32, s);
        prompt_fire_callback(pr, cp, prompt_key_result::PROMPT_KEY_HANDLED, ptr::null_mut());
        free(cp as *mut ::core::ffi::c_void);
        free(s as *mut ::core::ffi::c_void);
    }
    return result;
}
unsafe fn prompt_complete_add(
    mut list: *mut *mut *mut ::core::ffi::c_char,
    mut size: *mut u32,
    mut s: *const ::core::ffi::c_char,
) {
    let mut i: u32 = 0;
    i = 0 as u32;
    let completions = *list;
    while i < *size {
        if strcmp(*completions.offset(i as isize), s) == 0 as i32 {
            return;
        }
        i += 1;
    }
    *list = xreallocarray(
        *list as *mut ::core::ffi::c_void,
        (*size + 1) as usize,
        size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    let c2rust_fresh0 = *size;
    *size = (*size) + (1);
    *(*list).offset(c2rust_fresh0 as isize) = xstrdup(s);
}
unsafe fn prompt_complete_commands(
    mut size: *mut u32,
    mut s: *const ::core::ffi::c_char,
) -> *mut *mut ::core::ffi::c_char {
    let mut list: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut cp: *const ::core::ffi::c_char = ptr::null();
    let mut slen: usize = strlen(s);
    let mut valuelen: usize = 0;
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut a: *mut OptionArrayItem = ptr::null_mut();
    *size = 0 as u32;
    for cmdent in CMD_TABLE {
        if strncmp(
            cmdent
                .name
                .as_ptr(),
            s,
            slen,
        ) == 0 as i32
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
                cp = strchr(value, '=' as i32) as *const ::core::ffi::c_char;
                if !cp.is_null() {
                    valuelen = cp.offset_from(value) as usize;
                    if !(slen > valuelen || strncmp(value, s, slen) != 0 as i32) {
                        xasprintf(
                            &raw mut tmp,
                            b"%.*s\0".as_ptr() as *const ::core::ffi::c_char,
                            valuelen as i32,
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
unsafe fn prompt_complete_prefix(
    mut list: *mut *mut ::core::ffi::c_char,
    mut size: u32,
) -> *mut ::core::ffi::c_char {
    let mut out: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut i: u32 = 0;
    let mut j: usize = 0;
    if list.is_null() || size == 0 as u32 {
        return ptr::null_mut();
    }
    out = xstrdup(*list.offset(0isize));
    i = 1 as u32;
    while i < size {
        j = 0 as usize;
        while *out.offset(j as isize) as i32 != '\0' as i32
            && *(*list.offset(i as isize)).offset(j as isize) as i32 != '\0' as i32
        {
            if *out.offset(j as isize) as i32 != *(*list.offset(i as isize)).offset(j as isize) as i32 {
                break;
            }
            j += 1;
        }
        *out.offset(j as isize) = '\0' as ::core::ffi::c_char;
        i += 1;
    }
    return out;
}
unsafe fn prompt_clear_complete(mut pr: *mut prompt) {
    let mut i: u32 = 0;
    i = 0 as u32;
    while i < (*pr).complete_size {
        free(
            *(*pr)
                .complete_list
                .offset(i as isize) as *mut ::core::ffi::c_void,
        );
        i += 1;
    }
    free((*pr).complete_list as *mut ::core::ffi::c_void);
    (*pr).complete_list = ptr::null_mut();
    (*pr).complete_size = 0 as u32;
    free((*pr).complete_display as *mut ::core::ffi::c_void);
    (*pr).complete_display = ptr::null_mut();
}
unsafe fn prompt_store_complete(mut pr: *mut prompt, mut list: *mut *mut ::core::ffi::c_char, mut size: u32) {
    let mut display: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut i: u32 = 0;
    prompt_clear_complete(pr);
    (*pr).complete_list = list;
    (*pr).complete_size = size;
    display = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    i = 0 as u32;
    while i < size {
        xasprintf(
            &raw mut cp,
            b"%s %s\0".as_ptr() as *const ::core::ffi::c_char,
            display,
            *list.offset(i as isize),
        );
        free(display as *mut ::core::ffi::c_void);
        display = cp;
        i += 1;
    }
    (*pr).complete_display = display;
}
unsafe fn prompt_complete(
    mut pr: *mut prompt,
    mut word: *const ::core::ffi::c_char,
    mut offset: u32,
) -> *mut ::core::ffi::c_char {
    let mut list: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut out: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut size: u32 = 0 as u32;
    let mut i: u32 = 0;
    if (*pr)
        .r#type
        .0
        != prompt_type::PROMPT_TYPE_COMMAND.0
        || offset != 0 as u32
        || *word as i32 == '\0' as i32
    {
        return ptr::null_mut();
    }
    list = prompt_complete_commands(&raw mut size, word);
    if size == 0 as u32 {
        free(list as *mut ::core::ffi::c_void);
        return ptr::null_mut();
    }
    // SAFETY: prompt_complete_commands returns an initialized list of size pointers.
    let completions = std::slice::from_raw_parts_mut(list, size as usize);
    completions.sort_by(|a, b| CStr::from_ptr(*a).cmp(CStr::from_ptr(*b)));
    i = 0 as u32;
    while i < size {
        log_debug(b"complete %u: %s\0".as_ptr() as *const ::core::ffi::c_char, i, *list.offset(i as isize));
        i += 1;
    }
    if size == 1 as u32 {
        xasprintf(&raw mut out, b"%s \0".as_ptr() as *const ::core::ffi::c_char, *list.offset(0isize));
    } else {
        out = prompt_complete_prefix(list, size);
    }
    if !out.is_null() && strcmp(word, out) == 0 as i32 {
        free(out as *mut ::core::ffi::c_void);
        out = ptr::null_mut();
    }
    if !out.is_null() || size <= 1 as u32 {
        i = 0 as u32;
        while i < size {
            free(*list.offset(i as isize) as *mut ::core::ffi::c_void);
            i += 1;
        }
        free(list as *mut ::core::ffi::c_void);
        return out;
    }
    prompt_store_complete(pr, list, size);
    return ptr::null_mut();
}
#[unsafe(export_name = "prompt_type")]
pub unsafe extern "C" fn prompt_type_0(mut r#type: *const ::core::ffi::c_char) -> prompt_type {
    let mut i: u32 = 0;
    i = 0 as u32;
    while i < PROMPT_NTYPES as u32 {
        if strcmp(r#type, prompt_type_string(prompt_type(i))) == 0 as i32 {
            return prompt_type(i);
        }
        i += 1;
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

#[cfg(test)]
mod tests {
    use super::{PROMPT_COMMANDMODE, PROMPT_SINGLE, prompt_flags_to_string};

    #[test]
    fn flags_keep_the_upstream_order_without_a_trailing_comma() {
        assert_eq!(prompt_flags_to_string(0).as_bytes(), b"");
        assert_eq!(prompt_flags_to_string(PROMPT_SINGLE | PROMPT_COMMANDMODE).as_bytes(), b"SINGLE,COMMANDMODE");
    }
}

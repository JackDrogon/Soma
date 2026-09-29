use crate::app::core::{CoreHandle, CoreState};
use crate::app::paste::paste_get_top;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_valid_state};
pub use crate::format::FormatTree;
use crate::format::draw::{format_draw, format_width};
pub use crate::mux::session::Session;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, CellAttributes, PackedUtf8Char, grid_default_cell};
pub use crate::terminal::screen::{CursorStyle, Screen};
use crate::terminal::screen::{ScreenMode, screen_set_cursor_style};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_cell, screen_write_clearcharacter, screen_write_cursormove};
use crate::terminal::style::{Align, Style};
use crate::terminal::style::{style_apply, style_cursor_colour};
use crate::ui::prompt_history::{prompt_add_history, prompt_down_history, prompt_up_history};
use bstr::BString;
use core::ffi::{CStr, c_char};
use std::ffi::CString;
use std::ptr;
use std::rc::Rc;

use crate::config::options::{OptionOwner, OptionView, number as option_number, string as option_string};

pub use crate::terminal::utf8::Utf8DecodeStatus;
use crate::terminal::utf8::{
    Utf8Char, utf8_from_bytes, utf8_strlen, utf8_strwidth, utf8_to_bytes, utf8_to_data, utf8_width,
};

use crate::app::log::LogBytes;
use crate::command::cmd::CMD_TABLE;
use crate::platform::xmalloc::{xcalloc, xmemdup, xreallocarray, xstrdup};

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, memcpy, memmove, memset, strcmp, strlen};
pub struct Prompt {
    pub(crate) core: CoreHandle,
    pub string: *mut ::core::ffi::c_char,
    pub buffer: *mut Utf8Char,
    pub state: FindState,
    pub last: *mut ::core::ffi::c_char,
    pub index: usize,
    pub callbacks: PromptCallbacks,
    alive: Rc<std::cell::Cell<bool>>,
    pub message_format: BString,
    pub keys: i32,
    pub word_separators: BString,
    pub style: Cell,
    pub command_style: Cell,
    pub style_str: BString,
    pub command_style_str: BString,
    pub cstyle: CursorStyle,
    pub command_cstyle: CursorStyle,
    pub ccolour: Colour,
    pub command_ccolour: Colour,
    pub cmode: ScreenMode,
    pub command_cmode: ScreenMode,
    pub r#type: PromptKind,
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
pub struct PromptKind(pub u32);
impl PromptKind {
    pub const PROMPT_TYPE_COMMAND: Self = Self(0);
    pub const PROMPT_TYPE_SEARCH: Self = Self(1);
    pub const PROMPT_TYPE_INVALID: Self = Self(255);
}
/// Input may fire again for each edit of an incremental prompt.
pub type PromptInputCallback = Box<dyn FnMut(*const ::core::ffi::c_char, PromptKeyResult) -> PromptResult>;
/// Callback state belongs to the prompt and is released after its free callback fires.
pub struct PromptCallbacks {
    pub input: Option<PromptInputCallback>,
    pub on_free: Option<Box<dyn FnOnce()>>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct PromptKeyResult(pub u32);
impl PromptKeyResult {
    pub const PROMPT_KEY_NOT_HANDLED: Self = Self(0);
    pub const PROMPT_KEY_HANDLED: Self = Self(1);
    pub const PROMPT_KEY_CLOSE: Self = Self(2);
    pub const PROMPT_KEY_MOVE: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct PromptResult(pub u32);
impl PromptResult {
    pub const PROMPT_CONTINUE: Self = Self(0);
    pub const PROMPT_CLOSE: Self = Self(1);
}

#[repr(C)]
pub struct PromptCreateOptions {
    pub(crate) core: CoreHandle,
    pub fs: *const FindState,
    pub prompt: *const ::core::ffi::c_char,
    pub input: *const ::core::ffi::c_char,
    pub r#type: PromptKind,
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
pub struct PromptDrawContext {
    pub cursor_x: *mut u32,
    pub area_x: u32,
    pub area_width: u32,
    pub prompt_line: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct PromptLayout {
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

fn prompt_option_pointer(state: &CoreState, owner: OptionOwner, name: &[u8]) -> *const c_char {
    build_c_string_or_fatal(|text| text.bytes(&option_string(state, owner, name))).into_raw()
}

fn prompt_option_bytes(value: CString) -> BString {
    BString::new(value.into_bytes())
}

unsafe fn take_prompt_option_bytes(pointer: &mut *const ::core::ffi::c_char) -> BString {
    let owned_pointer = (*pointer).cast_mut();
    *pointer = ptr::null();
    let value = CString::from_raw(owned_pointer);
    prompt_option_bytes(value)
}

unsafe fn prompt_set_options_from_store(pd: *mut PromptCreateOptions, options: OptionView<'_>) {
    style_apply(&mut (*pd).style, options, b"message-style\0".as_ptr() as *const c_char, ptr::null_mut());
    style_apply(
        &mut (*pd).command_style,
        options,
        b"message-command-style\0".as_ptr() as *const c_char,
        ptr::null_mut(),
    );
    (*pd).ccolour = style_cursor_colour(options, c"prompt-cursor-colour".as_ptr());
    (*pd).command_ccolour = style_cursor_colour(options, c"prompt-command-cursor-colour".as_ptr());
}

pub unsafe fn prompt_set_options(pd: *mut PromptCreateOptions, s: *mut Session) {
    let core = (*pd).core;
    let mut owner = OptionOwner::GlobalSession;
    if !s.is_null() {
        owner = (&*s).option_owner();
    }
    // Finish inherited reads before borrowing a store. The global path holds that RefCell,
    // and the owner lookup borrows it again.
    let state = core.state();
    (*pd).style_str = prompt_option_pointer(state, owner, b"message-style");
    (*pd).command_style_str = prompt_option_pointer(state, owner, b"message-command-style");
    let mut n = option_number(state, owner, b"prompt-cursor-style") as u32;
    screen_set_cursor_style(n, &mut (*pd).cstyle, &mut (*pd).cmode);
    n = option_number(state, owner, b"prompt-command-cursor-style") as u32;
    screen_set_cursor_style(n, &mut (*pd).command_cstyle, &mut (*pd).command_cmode);
    (*pd).message_format = prompt_option_pointer(state, owner, b"message-format");
    (*pd).keys = option_number(state, owner, b"status-keys") as i32;
    (*pd).word_separators = prompt_option_pointer(state, owner, b"word-separators");
    prompt_set_options_from_store(pd, state.options(owner));
}
/// Transfers callback ownership into the prompt.
pub unsafe fn prompt_create(pd: &mut PromptCreateOptions) -> *mut Prompt {
    let mut input: *const ::core::ffi::c_char = (*pd).input;
    let message_format = take_prompt_option_bytes(&mut pd.message_format);
    let word_separators = take_prompt_option_bytes(&mut pd.word_separators);
    let style_str = take_prompt_option_bytes(&mut pd.style_str);
    let command_style_str = take_prompt_option_bytes(&mut pd.command_style_str);
    let pr = Box::into_raw(Box::new(Prompt {
        core: pd.core,
        string: xstrdup(pd.prompt),
        buffer: ptr::null_mut(),
        state: FindState::default(),
        last: ptr::null_mut(),
        index: 0,
        callbacks: pd
            .callbacks
            .take()
            .expect("prompt callback missing"),
        alive: Rc::new(std::cell::Cell::new(true)),
        message_format,
        keys: pd.keys,
        word_separators,
        style: pd.style,
        command_style: pd.command_style,
        style_str,
        command_style_str,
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
    let mut ft = if let Some(target) = (*pd)
        .fs
        .as_ref()
    {
        let tree = FormatTree::from_state((*pd).core, None, ptr::null_mut(), target);
        cmd_find_copy_state(&mut (*pr).state, target);
        tree
    } else {
        cmd_find_clear_state(&mut (*pr).state, FindFlags::empty());
        FormatTree::new_with_defaults(
            (*pd).core,
            None,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    if input.is_null() {
        input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    let input_bytes = std::slice::from_raw_parts(input.cast(), strlen(input));
    let input = if (*pd).flags & PROMPT_NOFORMAT != 0 {
        bstr::BString::new(input_bytes.to_vec())
    } else {
        ft.expand_time(input_bytes)
    };
    if (*pd).flags & PROMPT_INCREMENTAL != 0 {
        let input = crate::platform::bytes::c_string_bytes(&input);
        (*pr).last = xmemdup(
            input
                .as_ptr()
                .cast(),
            input.len(),
        );
        (*pr).buffer = utf8_from_bytes(b"");
    } else {
        (*pr).last = ptr::null_mut();
        (*pr).buffer = utf8_from_bytes(&input);
    }
    (*pr).index = utf8_strlen((*pr).buffer);
    return pr;
}
impl Drop for Prompt {
    fn drop(&mut self) {
        self.alive
            .set(false);
        if let Some(on_free) = self
            .callbacks
            .on_free
            .take()
        {
            on_free();
        }
        unsafe {
            free(
                self.last
                    .cast(),
            );
            free(
                self.string
                    .cast(),
            );
            free(
                self.buffer
                    .cast(),
            );
            free(
                self.copied
                    .cast(),
            );
            prompt_clear_complete(self);
        }
    }
}

unsafe fn prompt_fire_callback(
    mut pr: *mut Prompt,
    mut s: *const ::core::ffi::c_char,
    mut r#type: PromptKeyResult,
    mut redraw: *mut i32,
) -> i32 {
    let alive = Rc::clone(&(*pr).alive);
    let mut callback = (*pr)
        .callbacks
        .input
        .take()
        .expect("prompt input callback already active");
    let result = callback(s, r#type);
    if !alive.get() {
        return 1;
    }
    (*pr)
        .callbacks
        .input = Some(callback);
    if result.0 == PromptResult::PROMPT_CLOSE.0 {
        (*pr).closed = 1 as i32;
        return 1 as i32;
    }
    if !redraw.is_null() {
        *redraw = 1 as i32;
    }
    return 0 as i32;
}
pub unsafe fn prompt_incremental_start(mut pr: *mut Prompt) {
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        let input = utf8_to_bytes((*pr).buffer);
        let cp = build_c_string_or_fatal(|value| {
            value.bytes(b"=");
            value.bytes(&input);
        });
        prompt_fire_callback(pr, cp.as_ptr(), PromptKeyResult::PROMPT_KEY_HANDLED, ptr::null_mut());
    }
}
pub unsafe fn prompt_update(
    mut pr: *mut Prompt,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
) {
    let mut ft = if cmd_find_valid_state(&(*pr).state) != 0 {
        FormatTree::from_state((*pr).core, None, ptr::null_mut(), &(*pr).state)
    } else {
        FormatTree::new_with_defaults(
            (*pr).core,
            None,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    free((*pr).string as *mut ::core::ffi::c_void);
    (*pr).string = xstrdup(msg);
    if input.is_null() {
        input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    free((*pr).buffer as *mut ::core::ffi::c_void);
    let input_bytes = std::slice::from_raw_parts(input.cast(), strlen(input));
    let input = if (*pr).flags & PROMPT_NOFORMAT != 0 {
        bstr::BString::new(input_bytes.to_vec())
    } else {
        ft.expand_time(input_bytes)
    };
    (*pr).buffer = utf8_from_bytes(&input);
    (*pr).index = utf8_strlen((*pr).buffer);
    memset(&raw mut (*pr).hindex as *mut u32 as *mut ::core::ffi::c_void, 0 as i32, size_of::<[u32; 2]>());
    (*pr).closed = 0 as i32;
    prompt_clear_complete(pr);
}
pub unsafe fn prompt_closed(mut pr: *mut Prompt) -> i32 {
    return (*pr).closed;
}
unsafe fn prompt_redraw_character(
    mut ctx: &mut ScreenWriter<'_>,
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
        (*gc)
            .character
            .copy_from(&*ud);
    }
    screen_write_cell(ctx, gc);
    return 1 as i32;
}
unsafe fn prompt_redraw_quote(
    mut pr: *const Prompt,
    mut pcursor: u32,
    mut input_x: u32,
    mut ctx: &mut ScreenWriter<'_>,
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
        ud = Utf8Char::from_byte(b'^');
        return prompt_redraw_character(ctx, offset, pw, w, gc, &raw mut ud);
    }
    return 1 as i32;
}
unsafe fn prompt_draw_complete(
    mut pr: *mut Prompt,
    mut ctx: &mut ScreenWriter<'_>,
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
    gc = *base;
    gc.attributes
        .insert(CellAttributes::UNDERSCORE);
    screen_write_cursormove(ctx, Some(cx), Some(py), false);
    width = 0 as u32;
    let display = std::slice::from_raw_parts(
        (*pr)
            .complete_display
            .cast(),
        strlen((*pr).complete_display),
    );
    ud = utf8_from_bytes(display);
    i = 0 as u32;
    while (*ud.offset(i as isize)).len() as i32 != 0 as i32 {
        if width + ((*ud.offset(i as isize)).width() as u32) > avail {
            break;
        }
        gc.character
            .copy_from(&*ud.offset(i as isize));
        screen_write_cell(ctx, &raw mut gc);
        width = width + ((*ud.offset(i as isize)).width() as u32);
        i += 1;
    }
    free(ud as *mut ::core::ffi::c_void);
}
unsafe fn prompt_format_tree(pr: *mut Prompt) -> Box<FormatTree> {
    let mut tree = if cmd_find_valid_state(&(*pr).state) != 0 {
        FormatTree::from_state((*pr).core, None, ptr::null_mut(), &(*pr).state)
    } else {
        FormatTree::new_with_defaults(
            (*pr).core,
            None,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    let input = utf8_to_bytes((*pr).buffer);
    tree.add(b"prompt_input", |message| message.bytes(&input));
    let flag_names = prompt_flags_to_string((*pr).flags);
    tree.add(b"prompt_flags", |message| message.c_str(flag_names.as_ptr()));
    tree.add(b"prompt_type", |message| message.c_str(prompt_type_string((*pr).r#type)));
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        tree.add(b"command_prompt", |message| message.bytes(b"1"));
    } else {
        tree.add(b"command_prompt", |message| message.bytes(b"0"));
    }
    tree
}
unsafe fn prompt_expand1(pr: *mut Prompt, tree: &mut FormatTree) -> bstr::BString {
    let prompt_format = std::slice::from_raw_parts(
        (*pr)
            .string
            .cast(),
        strlen((*pr).string),
    );
    let prompt = tree.expand_time(prompt_format);
    tree.add(b"message", |message| message.bytes(&prompt));
    tree.expand_time(&(*pr).message_format)
}
impl Prompt {
    unsafe fn effective_style(&self, style: &mut Style, tree: &mut FormatTree) {
        let style_text: &[u8];
        let cell: Cell;
        if self.flags & PROMPT_COMMANDMODE != 0 {
            style_text = &self.command_style_str;
            cell = self.command_style;
        } else {
            style_text = &self.style_str;
            cell = self.style;
        }
        *style = Style::from(cell);
        let expanded = tree.expand_time(style_text);
        if self
            .core
            .state()
            .with_style_hyperlinks(|links| style.parse(links, grid_default_cell, &expanded))
            .is_err()
        {
            *style = Style::from(cell);
        }
    }
}
unsafe fn prompt_layout(
    mut pr: *mut Prompt,
    mut ax: u32,
    mut aw: u32,
    mut pl: *mut PromptLayout,
    mut sy: *mut Style,
) -> bstr::BString {
    let mut pcursor: u32 = 0;
    let mut pwidth: u32 = 0;
    let mut end: u32 = 0;
    let mut width: u32 = 0;
    let mut offset: u32 = 0;
    let mut avail: u32 = 0;
    ptr::write_bytes(pl, 0, 1);
    (*pl).area_x = ax;
    (*pl).area_width = aw;
    let mut tree = prompt_format_tree(pr);
    if !sy.is_null() {
        (*pr).effective_style(&mut *sy, &mut tree);
    }
    let expanded = prompt_expand1(pr, &mut tree);
    if aw == 0 as u32 {
        return expanded;
    }
    (*pl).label_width = format_width(&expanded);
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
        let display = std::slice::from_raw_parts(
            (*pr)
                .complete_display
                .cast(),
            strlen((*pr).complete_display),
        );
        width = utf8_width(display);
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
    expanded
}
unsafe fn prompt_mouse_complete(
    mut pr: *mut Prompt,
    mut x: u32,
    mut cx: u32,
    mut ax: u32,
    mut aw: u32,
    mut redraw: *mut i32,
) -> PromptKeyResult {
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
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    if (*pr).index != utf8_strlen((*pr).buffer) {
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    if cx < ax || cx - (ax) >= aw || x < cx {
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    avail = aw - (cx - (ax));
    clicked = x - (cx);
    let display = std::slice::from_raw_parts(
        (*pr)
            .complete_display
            .cast(),
        strlen((*pr).complete_display),
    );
    width = utf8_width(display);
    if width > avail {
        width = avail;
    }
    if clicked >= width {
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    end = 0 as u32;
    i = 0 as u32;
    while i < (*pr).complete_size {
        start = end + (1 as u32);
        end = start + {
            let item = *(*pr)
                .complete_list
                .offset(i as isize);
            utf8_width(std::slice::from_raw_parts(item.cast(), strlen(item)))
        };
        if clicked < start || clicked >= end {
            i += 1;
        } else {
            let item = *(*pr)
                .complete_list
                .offset(i as isize);
            let replace = build_c_string_or_fatal(|value| {
                value.c_str(item);
                value.bytes(b" ");
            });
            if prompt_replace_complete(pr, replace.as_ptr()) != 0 {
                prompt_clear_complete(pr);
                if !redraw.is_null() {
                    *redraw = 1 as i32;
                }
            }
            return PromptKeyResult::PROMPT_KEY_HANDLED;
        }
    }
    return PromptKeyResult::PROMPT_KEY_HANDLED;
}
pub unsafe fn prompt_draw(mut pr: *mut Prompt, ctx: &mut ScreenWriter<'_>, mut pd: *mut PromptDrawContext) {
    let mut s: *mut Screen = &raw mut *ctx.screen;
    let mut ax: u32 = (*pd).area_x;
    let mut py: u32 = (*pd).prompt_line;
    let mut cx: *mut u32 = ptr::null_mut();
    let mut aw: u32 = (*pd).area_width;
    let mut gc: Cell = Cell::default();
    let mut pl: PromptLayout = PromptLayout {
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
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        (*s).default_cursor_style = (*pr).command_cstyle;
        (*s).default_mode = (*pr).command_cmode;
        (*s).default_cursor_colour = (*pr).command_ccolour;
    } else {
        (*s).default_cursor_style = (*pr).cstyle;
        (*s).default_mode = (*pr).cmode;
        (*s).default_cursor_colour = (*pr).ccolour;
    }
    let expanded = prompt_layout(pr, ax, aw, &raw mut pl, &raw mut sy);
    gc = sy.cell;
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
            format_draw(&mut *ctx, &gc, pl.label_width, &expanded, None, false);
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
}
pub unsafe fn prompt_mouse(
    mut pr: *mut Prompt,
    mut x: u32,
    mut ax: u32,
    mut aw: u32,
    mut redraw: *mut i32,
) -> PromptKeyResult {
    let mut ud: *mut Utf8Char = ptr::null_mut();
    let mut result: PromptKeyResult = PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    let mut pl: PromptLayout = PromptLayout {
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
    let mut pwidth: u32 = 0;
    let mut width: u32 = 0;
    let mut target: u32 = 0;
    let mut idx: usize = 0;
    if x < ax || x >= ax + (aw) {
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    let _expanded = prompt_layout(pr, ax, aw, &raw mut pl, &raw mut sy);
    if pl.input_width == 0 as u32 {
        return PromptKeyResult::PROMPT_KEY_HANDLED;
    }
    // C's -1 means the whole buffer.
    pwidth = utf8_strwidth((*pr).buffer, -1);
    if (*pr).flags & PROMPT_QUOTENEXT != 0 {
        pwidth = pwidth + (1);
    }
    result = prompt_mouse_complete(pr, x, pl.cursor_x, pl.content_x, pl.content_width, redraw);
    if result.0 != PromptKeyResult::PROMPT_KEY_NOT_HANDLED.0 {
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
        return PromptKeyResult::PROMPT_KEY_HANDLED;
    }
    (*pr).index = idx;
    prompt_clear_complete(pr);
    if !redraw.is_null() {
        *redraw = 1 as i32;
    }
    return PromptKeyResult::PROMPT_KEY_HANDLED;
}
fn prompt_in_list(word_separators: &[u8], character: &Utf8Char) -> i32 {
    if character.len() as i32 != 1 as i32 || character.width() as i32 != 1 as i32 {
        return 0 as i32;
    }
    i32::from(word_separators.contains(&character.first_byte()))
}
unsafe fn prompt_space(mut ud: *const Utf8Char) -> i32 {
    if (*ud).len() as i32 != 1 as i32 || (*ud).width() as i32 != 1 as i32 {
        return 0 as i32;
    }
    return ((*ud).first_byte() as i32 == ' ' as i32) as i32;
}
fn prompt_keypad_key(mut key: Key) -> Key {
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
    mut pr: *mut Prompt,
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
unsafe fn prompt_paste(mut pr: *mut Prompt) -> i32 {
    let mut size: usize = 0;
    let mut n: usize = 0;
    let mut i: usize = 0;
    let mut ud: *mut Utf8Char = ptr::null_mut();
    let mut udp: *mut Utf8Char = ptr::null_mut();
    let mut more: Utf8DecodeStatus = Utf8DecodeStatus::UTF8_MORE;
    size = utf8_strlen((*pr).buffer);
    if !(*pr)
        .copied
        .is_null()
    {
        ud = (*pr).copied;
        n = utf8_strlen((*pr).copied);
    } else {
        let Some(buffer) = paste_get_top(
            (*pr)
                .core
                .state(),
        ) else {
            return 0;
        };
        let buffer_data = buffer.data();
        udp = xreallocarray(NULL, buffer_data.len() + 1, size_of::<Utf8Char>()) as *mut Utf8Char;
        ud = udp;
        i = 0;
        while i != buffer_data.len() {
            more = (*udp).open(buffer_data[i]);
            if more.0 == Utf8DecodeStatus::UTF8_MORE.0 {
                loop {
                    i += 1;
                    if !(i != buffer_data.len() && more.0 == Utf8DecodeStatus::UTF8_MORE.0) {
                        break;
                    }
                    more = (*udp).append(buffer_data[i]);
                }
                if more.0 == Utf8DecodeStatus::UTF8_DONE.0 {
                    udp = udp.offset(1);
                    continue;
                } else {
                    i -= (*udp).decoded_len();
                }
            }
            if buffer_data[i] <= 31 || buffer_data[i] >= 127 {
                break;
            }
            *udp = Utf8Char::from_byte(buffer_data[i]);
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
unsafe fn prompt_replace_complete(mut pr: *mut Prompt, mut s: *const ::core::ffi::c_char) -> i32 {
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
    let replacement_len = strlen(s);
    n = size - (last.offset_from((*pr).buffer) as usize) + (1 as usize);
    memmove(first as *mut ::core::ffi::c_void, last as *const ::core::ffi::c_void, n * (size_of::<Utf8Char>()));
    size = size - (last.offset_from(first) as usize);
    size += replacement_len;
    off = first.offset_from((*pr).buffer) as usize;
    (*pr).buffer =
        xreallocarray((*pr).buffer as *mut ::core::ffi::c_void, size + (1 as usize), size_of::<Utf8Char>())
            as *mut Utf8Char;
    first = (*pr)
        .buffer
        .offset(off as isize);
    memmove(
        first.offset(replacement_len as isize) as *mut ::core::ffi::c_void,
        first as *const ::core::ffi::c_void,
        n * (size_of::<Utf8Char>()),
    );
    idx = 0 as usize;
    while idx < replacement_len {
        *first.offset(idx as isize) = Utf8Char::from_byte(*s.offset(idx as isize) as u8);
        idx += 1;
    }
    (*pr).index = first.offset_from((*pr).buffer) as usize + replacement_len;
    free(allocated as *mut ::core::ffi::c_void);
    return 1 as i32;
}
unsafe fn prompt_forward_word(mut pr: *mut Prompt, mut size: usize, mut vi: i32, separators: &[u8]) {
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
        &*(*pr)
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
                    &*(*pr)
                        .buffer
                        .offset(idx as isize),
                ))
        {
            break;
        }
    }
    (*pr).index = idx;
}
unsafe fn prompt_end_word(mut pr: *mut Prompt, mut size: usize, separators: &[u8]) {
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
        &*(*pr)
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
                    &*(*pr)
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
unsafe fn prompt_backward_word(mut pr: *mut Prompt, separators: &[u8]) {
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
        &*(*pr)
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
                    &*(*pr)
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
    mut pr: *mut Prompt,
    mut s: *const ::core::ffi::c_char,
    mut redraw: *mut i32,
) -> PromptKeyResult {
    if prompt_fire_callback(pr, s, PromptKeyResult::PROMPT_KEY_CLOSE, redraw) != 0 {
        return PromptKeyResult::PROMPT_KEY_CLOSE;
    }
    return PromptKeyResult::PROMPT_KEY_HANDLED;
}
unsafe fn prompt_check_move(mut pr: *mut Prompt, mut key: Key) -> PromptKeyResult {
    if !(*pr).flags & PROMPT_INCREMENTAL != 0 {
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    match u64::from(key) {
        8589934619 | 8589934620 | 8589934617 | 8589934616 => {}
        8589934621 | 8589934622 => {
            if (*pr).flags & PROMPT_EDITARROWS != 0 {
                return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
            }
        }
        _ => return PromptKeyResult::PROMPT_KEY_NOT_HANDLED,
    }
    let input = utf8_to_bytes((*pr).buffer);
    let input = build_c_string_or_fatal(|value| value.bytes(&input));
    if prompt_fire_callback(pr, input.as_ptr(), PromptKeyResult::PROMPT_KEY_MOVE, ptr::null_mut()) != 0 {
        return PromptKeyResult::PROMPT_KEY_CLOSE;
    }
    return PromptKeyResult::PROMPT_KEY_MOVE;
}
pub unsafe fn prompt_key(mut pr: *mut Prompt, mut key: Key, mut redraw: *mut i32) -> PromptKeyResult {
    let alive = Rc::clone(&(*pr).alive);
    let mut prefix: ::core::ffi::c_char = '=' as ::core::ffi::c_char;
    let mut size: usize = 0;
    let mut idx: usize = 0;
    let mut tmp: Utf8Char = Utf8Char::EMPTY;
    let mut result: PromptKeyResult = PromptKeyResult::PROMPT_KEY_HANDLED;
    let mut word_is_separators: i32 = 0;
    (*pr).closed = 0 as i32;
    prompt_clear_complete(pr);
    if (*pr).flags & PROMPT_KEY != 0 {
        let key_name = key.name(false);
        if prompt_fire_callback(
            pr,
            build_c_string_or_fatal(|value| value.bytes(&key_name)).as_ptr(),
            PromptKeyResult::PROMPT_KEY_CLOSE,
            ptr::null_mut(),
        ) == 0
        {
            (*pr).closed = 1 as i32;
        }
        return PromptKeyResult::PROMPT_KEY_CLOSE;
    }
    size = utf8_strlen((*pr).buffer);
    key = key.without_flags();
    key = prompt_keypad_key(key);
    '_changed: {
        '_append_key: {
            if (*pr).flags & PROMPT_NUMERIC != 0 {
                if !(key >= Key::from_char('0') && key <= Key::from_char('9')) {
                    let input = utf8_to_bytes((*pr).buffer);
                    let input = build_c_string_or_fatal(|value| value.bytes(&input));
                    if prompt_fire_callback(
                        pr,
                        input.as_ptr(),
                        PromptKeyResult::PROMPT_KEY_CLOSE,
                        ptr::null_mut(),
                    ) == 0
                    {
                        (*pr).closed = 1 as i32;
                    }
                    return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
                }
            } else if (*pr).flags & (PROMPT_SINGLE | PROMPT_QUOTENEXT) != 0 {
                if key.base() == Key::BSPACE {
                    key = Key::from(0x7f);
                } else if u64::from(key.base()) > 0x7f {
                    if !key.is_unicode() {
                        return PromptKeyResult::PROMPT_KEY_HANDLED;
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
                        _ => return PromptKeyResult::PROMPT_KEY_HANDLED,
                    }
                }
                result = prompt_check_move(pr, key);
                if result.0 != PromptKeyResult::PROMPT_KEY_NOT_HANDLED.0 {
                    return result;
                }
                result = PromptKeyResult::PROMPT_KEY_HANDLED;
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
                            &(*pr).word_separators,
                            &*(*pr)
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
                                        &(*pr).word_separators,
                                        &*(*pr)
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
                        prompt_forward_word(pr, size, 0 as i32, &(*pr).word_separators);
                        break '_changed;
                    }
                    9007199254741061 => {
                        prompt_end_word(pr, size, b"");
                        break '_changed;
                    }
                    9007199254741093 => {
                        prompt_end_word(pr, size, &(*pr).word_separators);
                        break '_changed;
                    }
                    9007199254741079 => {
                        prompt_forward_word(pr, size, 1 as i32, b"");
                        break '_changed;
                    }
                    9007199254741111 => {
                        prompt_forward_word(pr, size, 1 as i32, &(*pr).word_separators);
                        break '_changed;
                    }
                    9007199254741058 => {
                        prompt_backward_word(pr, b"");
                        break '_changed;
                    }
                    35192962023453 | 17592186044514 => {
                        prompt_backward_word(pr, &(*pr).word_separators);
                        break '_changed;
                    }
                    8589934619 | 35184372088944 => {
                        if let Some(history) = prompt_up_history((*pr).core, &mut (*pr).hindex, (*pr).r#type) {
                            free((*pr).buffer as *mut ::core::ffi::c_void);
                            (*pr).buffer = utf8_from_bytes(&history);
                            (*pr).index = utf8_strlen((*pr).buffer);
                            break '_changed;
                        }
                    }
                    8589934620 | 35184372088942 => {
                        let history = prompt_down_history((*pr).core, &mut (*pr).hindex, (*pr).r#type);
                        free((*pr).buffer as *mut ::core::ffi::c_void);
                        (*pr).buffer = utf8_from_bytes(&history);
                        (*pr).index = utf8_strlen((*pr).buffer);
                        break '_changed;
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
                            let previous = (*pr)
                                .buffer
                                .offset((idx - 2) as isize);
                            let current = (*pr)
                                .buffer
                                .offset((idx - 1) as isize);
                            tmp.copy_from(&*previous);
                            (*previous).copy_from(&*current);
                            (*current).copy_from(&tmp);
                            (*pr).index = idx;
                            break '_changed;
                        }
                    }
                    13 | 10 => {
                        let input = utf8_to_bytes((*pr).buffer);
                        let input = build_c_string_or_fatal(|value| value.bytes(&input));
                        if !input.is_empty() {
                            prompt_add_history((*pr).core, input.as_ptr(), (*pr).r#type);
                        }
                        result = prompt_done(pr, input.as_ptr(), redraw);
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
                                let last = std::slice::from_raw_parts(
                                    (*pr)
                                        .last
                                        .cast(),
                                    strlen((*pr).last),
                                );
                                (*pr).buffer = utf8_from_bytes(last);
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
                                let last = std::slice::from_raw_parts(
                                    (*pr)
                                        .last
                                        .cast(),
                                    strlen((*pr).last),
                                );
                                (*pr).buffer = utf8_from_bytes(last);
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
                return PromptKeyResult::PROMPT_KEY_HANDLED;
            }
        }
        let key_bits = u64::from(key);
        if key_bits <= 0x7f {
            tmp = Utf8Char::from_byte(key_bits as u8);
            if key_bits <= 0x1f || key_bits == 0x7f {
                tmp.set_width(2 as u8);
            }
        } else if key.is_unicode() {
            tmp = utf8_to_data(key_bits as PackedUtf8Char);
            if tmp.len() as i32 == 0 as i32 {
                return PromptKeyResult::PROMPT_KEY_HANDLED;
            }
        } else {
            return PromptKeyResult::PROMPT_KEY_HANDLED;
        }
        (*pr).buffer =
            xreallocarray((*pr).buffer as *mut ::core::ffi::c_void, size + (2 as usize), size_of::<Utf8Char>())
                as *mut Utf8Char;
        if (*pr).index == size {
            (*(*pr)
                .buffer
                .offset((*pr).index as isize))
            .copy_from(&tmp);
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
            (*(*pr)
                .buffer
                .offset((*pr).index as isize))
            .copy_from(&tmp);
            (*pr).index = (*pr).index + (1);
        }
        if (*pr).flags & PROMPT_SINGLE != 0 {
            if utf8_strlen((*pr).buffer) != 1 as usize {
                (*pr).closed = 1 as i32;
                result = PromptKeyResult::PROMPT_KEY_CLOSE;
            } else {
                let input = utf8_to_bytes((*pr).buffer);
                let input = build_c_string_or_fatal(|value| value.bytes(&input));
                result = prompt_done(pr, input.as_ptr(), redraw);
            }
        }
    }
    if !alive.get() {
        return result;
    }
    *redraw = 1 as i32;
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        let input = utf8_to_bytes((*pr).buffer);
        let cp = build_c_string_or_fatal(|value| {
            value.narrow_char(prefix as i32);
            value.bytes(&input);
        });
        prompt_fire_callback(pr, cp.as_ptr(), PromptKeyResult::PROMPT_KEY_HANDLED, ptr::null_mut());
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
    core: CoreHandle,
    mut size: *mut u32,
    mut s: *const ::core::ffi::c_char,
) -> *mut *mut ::core::ffi::c_char {
    let mut list: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut slen: usize = strlen(s);
    *size = 0 as u32;
    for cmdent in CMD_TABLE {
        let prefix = std::slice::from_raw_parts(s.cast(), slen);
        if cmdent
            .name
            .to_bytes()
            .starts_with(prefix)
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
    let aliases = core
        .state()
        .global_options()
        .borrow()
        .array_items(b"command-alias");
    for (_, value) in aliases {
        if let Some(value_length) = value
            .iter()
            .position(|byte| *byte == b'=')
        {
            let input = std::slice::from_raw_parts(s.cast(), slen);
            if slen <= value_length && value[..value_length].starts_with(input) {
                prompt_complete_add(
                    &raw mut list,
                    size,
                    build_c_string_or_fatal(|completion| completion.bytes(&value[..value_length])).as_ptr(),
                );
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
unsafe fn prompt_clear_complete(mut pr: *mut Prompt) {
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
unsafe fn prompt_store_complete(mut pr: *mut Prompt, mut list: *mut *mut ::core::ffi::c_char, mut size: u32) {
    prompt_clear_complete(pr);
    (*pr).complete_list = list;
    (*pr).complete_size = size;
    // A leading space before every item, including the first, is what `%s %s` produced.
    let display = build_c_string_or_fatal(|value| {
        let mut i = 0;
        while i < size {
            value.bytes(b" ");
            value.c_str(*list.offset(i as isize));
            i += 1;
        }
    });
    (*pr).complete_display = display.into_raw();
}
unsafe fn prompt_complete(
    mut pr: *mut Prompt,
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
        != PromptKind::PROMPT_TYPE_COMMAND.0
        || offset != 0 as u32
        || *word as i32 == '\0' as i32
    {
        return ptr::null_mut();
    }
    list = prompt_complete_commands((*pr).core, &raw mut size, word);
    if size == 0 as u32 {
        free(list as *mut ::core::ffi::c_void);
        return ptr::null_mut();
    }
    // SAFETY: prompt_complete_commands returns an initialized list of size pointers.
    let completions = std::slice::from_raw_parts_mut(list, size as usize);
    completions.sort_by(|a, b| CStr::from_ptr(*a).cmp(CStr::from_ptr(*b)));
    i = 0 as u32;
    while i < size {
        crate::log_debug!("complete {i}: {}", LogBytes::c_str(*list.offset(i as isize)));
        i += 1;
    }
    if size == 1 as u32 {
        let completion = build_c_string_or_fatal(|value| {
            value.c_str(*list.offset(0isize));
            value.bytes(b" ");
        });
        out = completion.into_raw();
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
pub unsafe fn prompt_type_0(mut r#type: *const ::core::ffi::c_char) -> PromptKind {
    let mut i: u32 = 0;
    i = 0 as u32;
    while i < PROMPT_NTYPES as u32 {
        if strcmp(r#type, prompt_type_string(PromptKind(i))) == 0 as i32 {
            return PromptKind(i);
        }
        i += 1;
    }
    return PromptKind::PROMPT_TYPE_INVALID;
}
pub fn prompt_type_string(mut r#type: PromptKind) -> *const ::core::ffi::c_char {
    match r#type {
        PromptKind::PROMPT_TYPE_COMMAND => {
            return b"command\0".as_ptr() as *const ::core::ffi::c_char;
        }
        PromptKind::PROMPT_TYPE_SEARCH => {
            return b"search\0".as_ptr() as *const ::core::ffi::c_char;
        }
        PromptKind::PROMPT_TYPE_INVALID => {
            return b"invalid\0".as_ptr() as *const ::core::ffi::c_char;
        }
        _ => {}
    }
    return b"unknown\0".as_ptr() as *const ::core::ffi::c_char;
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::{PROMPT_COMMANDMODE, PROMPT_SINGLE, prompt_flags_to_string, prompt_option_bytes};

    #[test]
    fn flags_keep_the_upstream_order_without_a_trailing_comma() {
        assert_eq!(prompt_flags_to_string(0).as_bytes(), b"");
        assert_eq!(prompt_flags_to_string(PROMPT_SINGLE | PROMPT_COMMANDMODE).as_bytes(), b"SINGLE,COMMANDMODE");
    }

    #[test]
    fn prompt_option_transfer_preserves_raw_bytes() {
        for expected in [Vec::new(), vec![0xff, b'x']] {
            let value = CString::new(expected.clone()).expect("fixture has no NUL");
            let actual = prompt_option_bytes(value);

            assert_eq!(actual, expected);
        }
    }

    mod reentrancy {
        use std::cell::Cell as StdCell;
        use std::rc::Rc;

        use crate::app::core::CoreState;

        use super::super::*;

        #[test]
        fn callback_can_drop_its_prompt_without_dropping_the_active_closure() {
            let core = CoreState::new();
            let slot = Rc::new(StdCell::new(ptr::null_mut::<Prompt>()));
            let callback_slot = Rc::clone(&slot);
            let callback: PromptInputCallback = Box::new(move |_, _| {
                let pointer = callback_slot.replace(ptr::null_mut());
                unsafe { drop(Box::from_raw(pointer)) };
                PromptResult::PROMPT_CLOSE
            });
            let mut owner = Box::new(Prompt {
                core: core.handle(),
                string: ptr::null_mut(),
                buffer: ptr::null_mut(),
                state: FindState::default(),
                last: ptr::null_mut(),
                index: 0,
                callbacks: PromptCallbacks {
                    input: Some(callback),
                    on_free: None,
                },
                alive: Rc::new(StdCell::new(true)),
                message_format: BString::default(),
                keys: 0,
                word_separators: BString::default(),
                style: Cell::default(),
                command_style: Cell::default(),
                style_str: BString::default(),
                command_style_str: BString::default(),
                cstyle: CursorStyle::Default,
                command_cstyle: CursorStyle::Default,
                ccolour: Colour::Default,
                command_ccolour: Colour::Default,
                cmode: ScreenMode::empty(),
                command_cmode: ScreenMode::empty(),
                r#type: PromptKind::PROMPT_TYPE_COMMAND,
                flags: 0,
                closed: 0,
                hindex: [0; 2],
                copied: ptr::null_mut(),
                complete_list: ptr::null_mut(),
                complete_size: 0,
                complete_display: ptr::null_mut(),
            });
            let alive = Rc::clone(&owner.alive);
            let pointer = &raw mut *owner;
            slot.set(Box::into_raw(owner));

            let dropped = unsafe {
                prompt_fire_callback(
                    pointer,
                    c"ignored".as_ptr(),
                    PromptKeyResult::PROMPT_KEY_HANDLED,
                    ptr::null_mut(),
                )
            };

            assert_eq!(dropped, 1);
            assert!(!alive.get());
            assert!(
                slot.get()
                    .is_null()
            );
        }
    }
}

pub use crate::app::server_client::client;
use crate::app::server_fn::{server_redraw_window, server_unzoom_window};
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_string};
use crate::command::cmd::{cmd_mouse_at, cmd_template_replace};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_from_session, cmd_find_from_winlink};
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::{QueueStateFlags, cmdq_free_state, cmdq_new_state};
pub use crate::command::cmd_queue::{cmdq_item, cmdq_state};
use crate::config::options::OptionStore;
use crate::format::draw::format_draw;
pub use crate::format::format_tree;
use crate::format::fuzzy::fuzzy_match;
use crate::format::{format_create, format_defaults, format_expand, format_free};
use crate::mux::SessionId;
pub use crate::mux::session::session;
use crate::mux::session::session_find_by_id;

use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_mode_state, window_pane_reset_mode, window_zoom,
    winlink_find_by_index,
};
pub use crate::mux::window::{window_mode_entry, window_pane, winlink};
use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::grid::{Cell, grid_default_cell, grid_get_cell};
pub use crate::terminal::screen::{CursorStyle, Screen};
use crate::terminal::screen::{ScreenMode, screen_free, screen_init, screen_resize};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cell, screen_write_clearendofline, screen_write_clearscreen, screen_write_cursormove,
};
use crate::terminal::style::style_apply;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::prompt::PromptCallbacks;
pub use crate::ui::prompt::prompt;
use crate::ui::prompt::{
    prompt_create, prompt_draw, prompt_free, prompt_incremental_start, prompt_key, prompt_mouse,
    prompt_set_options, prompt_update,
};
pub use crate::ui::prompt::{
    prompt_create_data, prompt_draw_data, prompt_key_result, prompt_result, prompt_type,
};
pub use crate::ui::sort::{sort_criteria, sort_order};
use crate::ui::sort::{sort_get_sessions, sort_get_winlinks};
use crate::ui::status::status_message_set;
use std::{mem, ptr};

use crate::platform::xmalloc::{xasprintf, xcalloc, xreallocarray, xstrdup};

pub use crate::config::key_string::Key;
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{free, toupper};
#[derive(Default)]
pub struct window_switch_modedata {
    pub wp: *mut window_pane,
    pub screen: Screen,
    pub zoomed: i32,
    pub format: *mut ::core::ffi::c_char,
    pub command: *mut ::core::ffi::c_char,
    pub r#type: window_switch_type,
    pub filter: *mut ::core::ffi::c_char,
    pub prompt: *mut prompt,
    pub prompt_cx: u32,
    pub item_list: *mut *mut window_switch_itemdata,
    pub item_size: u32,
    pub matches: *mut *mut window_switch_itemdata,
    pub matches_size: u32,
    pub current: u32,
    pub offset: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_switch_itemdata {
    pub r#type: window_switch_type,
    pub session: i32,
    pub winlink: i32,
    pub tag: u64,
    pub text: *mut ::core::ffi::c_char,
    pub r#match: *mut bitstr_t,
    pub score: u32,
    pub order: u32,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_switch_type(pub u32);
impl window_switch_type {
    pub const WINDOW_SWITCH_TYPE_SESSION: Self = Self(0);
    pub const WINDOW_SWITCH_TYPE_WINDOW: Self = Self(1);
}
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const MOUSE_MASK_BUTTONS: i32 = 195 as i32;
pub const MOUSE_MASK_DRAG: i32 = 32 as i32;
pub const MOUSE_BUTTON_1: i32 = 0 as i32;
pub const PROMPT_INCREMENTAL: i32 = 0x4 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_ISMODE: i32 = 0x800 as i32;
pub const PROMPT_EDITARROWS: i32 = 0x1000 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const WINDOW_SWITCH_DEFAULT_COMMAND: [::core::ffi::c_char; 23] =
    unsafe { mem::transmute::<[u8; 23], [::core::ffi::c_char; 23]>(*b"switch-client -Zt '%%'\0") };
pub const WINDOW_SWITCH_DEFAULT_FORMAT: [::core::ffi::c_char; 350] = unsafe {
    mem::transmute::<
        [u8; 350],
        [::core::ffi::c_char; 350],
    >(
        *b"#{?window_format,#{window_name} #[dim]#{session_name}:#{window_index}#{window_flags}#[default] #[dim]#{pane_current_command}#[default] #[dim]#{?#{!=:#{pane_title},#{host_short}},#{pane_title},}#[default],#{session_name} #[dim]#{session_windows} windows#[default] #{?session_attached,attached,#[dim]detached#[default]} #[dim]#{window_name}#[default]}\0",
    )
};
pub static window_switch_mode: WindowModeDescriptor = WindowModeDescriptor::native(
    c"switch-mode",
    Some(unsafe { std::ffi::CStr::from_ptr(WINDOW_SWITCH_DEFAULT_FORMAT.as_ptr()) }),
    0,
    window_switch_init,
);
unsafe extern "C" fn window_switch_free_item(mut item: *mut window_switch_itemdata) {
    free((*item).r#match as *mut ::core::ffi::c_void);
    free((*item).text as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_switch_add_item(
    mut data: *mut window_switch_modedata,
) -> *mut window_switch_itemdata {
    let mut item: *mut window_switch_itemdata = ptr::null_mut();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size as usize + 1,
        size_of::<*mut window_switch_itemdata>(),
    ) as *mut *mut window_switch_itemdata;
    let c2rust_fresh3 = (*data).item_size;
    (*data).item_size += 1;
    let c2rust_lvalue_ptr = &raw mut *(*data)
        .item_list
        .offset(c2rust_fresh3 as isize);
    *c2rust_lvalue_ptr = xcalloc(1 as usize, size_of::<window_switch_itemdata>()) as *mut window_switch_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
}
unsafe extern "C" fn window_switch_add_session(
    mut data: *mut window_switch_modedata,
    session_pointer: *mut session,
    mut order: *mut u32,
) {
    let mut item: *mut window_switch_itemdata = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let pane = &*(*data).wp;
    let session = &*session_pointer;
    ft = format_create(
        pane.model
            .expect("switch mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        FORMAT_NONE,
        0 as i32,
    );
    format_defaults(ft, ptr::null_mut(), session_pointer, ptr::null_mut(), ptr::null_mut());
    item = window_switch_add_item(data);
    (*item).r#type = window_switch_type::WINDOW_SWITCH_TYPE_SESSION;
    (*item).session = session
        .id
        .get() as i32;
    (*item).winlink = -1 as i32;
    (*item).tag = session_pointer.expose_provenance() as u64;
    let c2rust_fresh4 = *order;
    *order += 1;
    (*item).order = c2rust_fresh4;
    (*item).text = format_expand(ft, (*data).format);
    format_free(ft);
}
unsafe extern "C" fn window_switch_add_window(
    mut data: *mut window_switch_modedata,
    winlink_pointer: *mut winlink,
    mut order: *mut u32,
) {
    let mut item: *mut window_switch_itemdata = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let pane = &*(*data).wp;
    let winlink = &*winlink_pointer;
    let session_pointer = winlink.session();
    let session = &*session_pointer;
    ft = format_create(
        pane.model
            .expect("switch mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        FORMAT_NONE,
        0 as i32,
    );
    format_defaults(ft, ptr::null_mut(), session_pointer, winlink_pointer, ptr::null_mut());
    item = window_switch_add_item(data);
    (*item).r#type = window_switch_type::WINDOW_SWITCH_TYPE_WINDOW;
    (*item).session = session
        .id
        .get() as i32;
    (*item).winlink = winlink.idx;
    (*item).tag = winlink_pointer.expose_provenance() as u64;
    let c2rust_fresh2 = *order;
    *order += 1;
    (*item).order = c2rust_fresh2;
    (*item).text = format_expand(ft, (*data).format);
    format_free(ft);
}
fn window_switch_compare(
    a: &*mut window_switch_itemdata,
    b: &*mut window_switch_itemdata,
) -> std::cmp::Ordering {
    unsafe {
        // SAFETY: the sort slice contains initialized item pointers.
        let left = &**a;
        let right = &**b;
        right
            .score
            .cmp(&left.score)
            .then_with(|| {
                left.order
                    .cmp(&right.order)
            })
    }
}
unsafe extern "C" fn window_switch_build(mut data: *mut window_switch_modedata) {
    let mut item: *mut window_switch_itemdata = ptr::null_mut();
    let mut m: *mut *mut window_switch_itemdata = ptr::null_mut();
    let mut f: *const ::core::ffi::c_char = (*data).filter;
    let mut i: u32 = 0;
    let mut n: u32 = 0 as u32;
    let mut order: u32 = 0 as u32;
    let mode_data = &*data;
    let screen = &mode_data.screen;
    let grid = &*screen.grid;
    let mut sx: u32 = grid.width;
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    sort_crit.order = sort_order::SORT_NAME;
    sort_crit.reversed = 0 as i32;
    i = 0 as u32;
    while i < (*data).item_size {
        window_switch_free_item(
            *(*data)
                .item_list
                .offset(i as isize),
        );
        i += 1;
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ptr::null_mut();
    (*data).item_size = 0 as u32;
    match (*data).r#type {
        window_switch_type::WINDOW_SWITCH_TYPE_SESSION => {
            for session in sort_get_sessions(&raw mut sort_crit) {
                window_switch_add_session(data, session, &raw mut order);
            }
        }
        window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => {
            for winlink in sort_get_winlinks(&raw mut sort_crit) {
                window_switch_add_window(data, winlink, &raw mut order);
            }
        }
        _ => {}
    }
    i = 0 as u32;
    while i < (*data).item_size {
        item = *(*data)
            .item_list
            .offset(i as isize);
        if *f as i32 == '\0' as i32 {
            m = xreallocarray(
                m as *mut ::core::ffi::c_void,
                (n + 1) as usize,
                size_of::<*mut window_switch_itemdata>(),
            ) as *mut *mut window_switch_itemdata;
            let c2rust_fresh0 = n;
            n += 1;
            *m.offset(c2rust_fresh0 as isize) = item;
        } else {
            (*item).r#match = fuzzy_match(f, (*item).text, sx, &raw mut (*item).score);
            if !(*item)
                .r#match
                .is_null()
            {
                m = xreallocarray(
                    m as *mut ::core::ffi::c_void,
                    (n + 1) as usize,
                    size_of::<*mut window_switch_itemdata>(),
                ) as *mut *mut window_switch_itemdata;
                let c2rust_fresh1 = n;
                n += 1;
                *m.offset(c2rust_fresh1 as isize) = item;
            }
        }
        i += 1;
    }
    if n > 1 as u32 {
        // SAFETY: m owns n initialized item pointers from the filter loop.
        let matches = std::slice::from_raw_parts_mut(m, n as usize);
        matches.sort_by(window_switch_compare);
    }
    free((*data).matches as *mut ::core::ffi::c_void);
    (*data).matches = m;
    (*data).matches_size = n;
}
unsafe extern "C" fn window_switch_visible(mut data: *mut window_switch_modedata) -> u32 {
    let mode_data = &*data;
    let screen = &mode_data.screen;
    let grid = &*screen.grid;
    let mut sy: u32 = grid.height;
    if sy <= 1 as u32 {
        return 0 as u32;
    }
    sy - 1
}
unsafe extern "C" fn window_switch_set_current(mut data: *mut window_switch_modedata, mut current: u32) {
    let mut visible: u32 = window_switch_visible(data);
    if (*data).matches_size == 0 as u32 {
        (*data).current = 0 as u32;
        (*data).offset = 0 as u32;
        return;
    }
    let last = (*data).matches_size - 1;
    if current > last {
        current = last;
    }
    (*data).current = current;
    if (*data).current < (*data).offset {
        (*data).offset = (*data).current;
    } else if visible != 0 && (*data).current >= (*data).offset + visible {
        (*data).offset = (*data).current - visible + 1;
    }
}
unsafe fn window_switch_draw_screen(mut wme: *mut window_mode_entry) {
    let mut wp: *mut window_pane = (*wme).wp;
    let data = window_mode_state::<window_switch_modedata>(wme);
    let mut oo: *mut OptionStore = (*wp).options;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut s: *mut Screen = &raw mut (*data).screen;
    let screen = &*s;
    let grid = &*screen.grid;
    let mut sx: u32 = grid.width;
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut sy: u32 = grid.height;
    let mut visible: u32 = 0;
    let mut idx: u32 = 0;
    let mut item: *mut window_switch_itemdata = ptr::null_mut();
    let mut mgc: Cell = Cell::default();
    let mut sgc: Cell = Cell::default();
    let mut gc: Cell = Cell::default();
    let mut dgc: *const Cell = &raw const grid_default_cell;
    let mut pdd: prompt_draw_data = prompt_draw_data {
        ctx: ptr::null_mut(),
        cursor_x: ptr::null_mut(),
        area_x: 0,
        area_width: 0,
        prompt_line: 0,
    };
    ctx = ScreenWriter::start(s);
    screen_write_clearscreen(&raw mut ctx, Colour::Default);
    if sy <= 1 as u32 {
        ctx.finish();
        return;
    }
    style_apply(
        &raw mut mgc,
        oo,
        b"switch-mode-match-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    style_apply(&raw mut sgc, oo, b"mode-style\0".as_ptr() as *const ::core::ffi::c_char, ptr::null_mut());
    visible = window_switch_visible(data);
    i = 0 as u32;
    while i < visible {
        idx = (*data).offset + i;
        if idx >= (*data).matches_size {
            break;
        }
        item = *(*data)
            .matches
            .offset(idx as isize);
        screen_write_cursormove(&raw mut ctx, Some(0), Some(i), false);
        if idx != (*data).current {
            format_draw(&raw mut ctx, dgc, sx, (*item).text, ptr::null_mut(), 0 as i32);
        } else {
            screen_write_clearendofline(&raw mut ctx, sgc.background);
            format_draw(&raw mut ctx, &raw mut sgc, sx, (*item).text, ptr::null_mut(), 0 as i32);
        }
        if !(*item)
            .r#match
            .is_null()
        {
            j = 0 as u32;
            while j < sx {
                if *(*item)
                    .r#match
                    .offset((j >> 3 as i32) as isize) as i32
                    & (1 as i32) << (j & 0x7 as u32)
                    != 0
                {
                    grid_get_cell((*s).grid, j, i, &raw mut gc);
                    gc.attributes = mgc.attributes;
                    gc.foreground = mgc.foreground;
                    gc.background = mgc.background;
                    screen_write_cursormove(&raw mut ctx, Some(j), Some(i), false);
                    screen_write_cell(&raw mut ctx, &raw mut gc);
                }
                j += 1;
            }
        }
        i += 1;
    }
    if !(*data)
        .prompt
        .is_null()
    {
        pdd.ctx = &raw mut ctx;
        pdd.cursor_x = &raw mut (*data).prompt_cx;
        pdd.area_x = 0 as u32;
        pdd.area_width = sx;
        pdd.prompt_line = sy - 1;
        (*s).mode
            .insert(ScreenMode::CURSOR);
        prompt_draw((*data).prompt, &raw mut pdd);
        screen_write_cursormove(&raw mut ctx, Some((*data).prompt_cx), Some(sy - 1), false);
    }
    ctx.finish();
}
unsafe fn window_switch_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *const cmd_find_state,
    mut args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut state = Box::new(window_switch_modedata::default());
    let data = &raw mut *state;
    (*wme).state = Some(state);
    let mut s: *mut Screen = ptr::null_mut();
    let mut pd: prompt_create_data = prompt_create_data {
        core: (*wp)
            .model
            .expect("switch mode pane has no core owner"),
        fs: ptr::null(),
        prompt: ptr::null(),
        input: ptr::null(),
        r#type: prompt_type::PROMPT_TYPE_COMMAND,
        flags: 0,
        style: Cell::ZEROED,
        command_style: Cell::ZEROED,
        style_str: ptr::null(),
        command_style_str: ptr::null(),
        cstyle: CursorStyle::Default,
        command_cstyle: CursorStyle::Default,
        ccolour: Colour::Basic(AnsiColour::Black),
        command_ccolour: Colour::Basic(AnsiColour::Black),
        cmode: ScreenMode::empty(),
        command_cmode: ScreenMode::empty(),
        message_format: ptr::null(),
        keys: 0,
        word_separators: ptr::null(),
        callbacks: None,
    };
    (*data).wp = wp;
    if args_has(args, 'w' as u8) != 0 {
        (*data).r#type = window_switch_type::WINDOW_SWITCH_TYPE_WINDOW;
    } else {
        (*data).r#type = window_switch_type::WINDOW_SWITCH_TYPE_SESSION;
    }
    (*data).filter = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    if args.is_null() || args_has(args, 'F' as u8) == 0 {
        (*data).format = xstrdup(WINDOW_SWITCH_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u8));
    }
    if args.is_null() || args_count(args) == 0 as u32 {
        (*data).command = xstrdup(WINDOW_SWITCH_DEFAULT_COMMAND.as_ptr());
    } else {
        (*data).command = xstrdup(args_string(args, 0 as u32));
    }
    let target = &*fs;
    prompt_set_options(&raw mut pd, target.session());
    pd.fs = fs;
    pd.prompt = b"(search) \0".as_ptr() as *const ::core::ffi::c_char;
    pd.input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    pd.r#type = prompt_type::PROMPT_TYPE_SEARCH;
    pd.flags = PROMPT_INCREMENTAL | PROMPT_NOFORMAT | PROMPT_ISMODE | PROMPT_EDITARROWS;
    pd.callbacks = Some(PromptCallbacks {
        input: Box::new(move |s, key| window_switch_prompt_callback(data, s, key)),
        on_free: None,
    });
    (*data).prompt = prompt_create(&mut pd);
    prompt_update((*data).prompt, b"(search) \0".as_ptr() as *const ::core::ffi::c_char, (*data).filter);
    s = &raw mut (*data).screen;
    let pane = &*wp;
    let base_screen = &pane.base;
    let base_grid = &*base_screen.grid;
    screen_init(s, base_grid.width, base_grid.height, 0 as u32);
    if args_has(args, 'Z' as u8) == 0 {
        (*data).zoomed = -1 as i32;
    } else {
        let window_pointer = pane.window();
        let window = &*window_pointer;
        (*data).zoomed = window.flags & WINDOW_ZOOMED;
        if (*data).zoomed == 0 && window_zoom(wp) == 0 as i32 {
            server_redraw_window(window_pointer);
        }
    }
    window_switch_build(data);
    prompt_incremental_start((*data).prompt);
    window_switch_draw_screen(wme);
    (
        (*wme)
            .state
            .take()
            .expect("initialized switch state"),
        s,
    )
}
impl WindowMode for window_switch_modedata {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, wme: *mut window_mode_entry) {
        window_switch_free(self, wme);
    }

    unsafe fn resize(&mut self, wme: *mut window_mode_entry, sx: u32, sy: u32) {
        let data = self as *mut Self;
        screen_resize(&raw mut self.screen, sx, sy, false);
        window_switch_build(data);
        window_switch_set_current(data, self.current);
        window_switch_draw_screen(wme);
    }

    unsafe fn key(
        &mut self,
        wme: *mut window_mode_entry,
        c: *mut client,
        _s: *mut session,
        _wl: *mut winlink,
        key: Key,
        m: *mut MouseEvent,
    ) {
        window_switch_key(self, wme, c, key, m);
    }
}

unsafe fn window_switch_free(data: *mut window_switch_modedata, wme: *mut window_mode_entry) {
    let mut i: u32 = 0;
    if (*data).zoomed == 0 as i32 {
        let entry = &*wme;
        let pane = &*entry.wp;
        server_unzoom_window(pane.window());
    }
    i = 0 as u32;
    while i < (*data).item_size {
        window_switch_free_item(
            *(*data)
                .item_list
                .offset(i as isize),
        );
        i += 1;
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).matches as *mut ::core::ffi::c_void);
    free((*data).filter as *mut ::core::ffi::c_void);
    prompt_free((*data).prompt);
    free((*data).format as *mut ::core::ffi::c_void);
    free((*data).command as *mut ::core::ffi::c_void);
    screen_free(&raw mut (*data).screen);
}
unsafe extern "C" fn window_switch_run_command(
    mut data: *mut window_switch_modedata,
    mut c: *mut client,
) -> i32 {
    let mut item: *mut window_switch_itemdata = ptr::null_mut();
    let mut state_target = cmd_find_state::default();
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut target: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut state: *mut cmdq_state = ptr::null_mut();
    let mut command: *mut ::core::ffi::c_char = ptr::null_mut();
    if (*data).matches_size == 0 as u32 {
        return 0 as i32;
    }
    item = *(*data)
        .matches
        .offset((*data).current as isize);
    cmd_find_clear_state(&mut state_target, FindFlags::empty());
    match (*item).r#type {
        window_switch_type::WINDOW_SWITCH_TYPE_SESSION => {
            s = session_find_by_id(SessionId::new((*item).session as u32));
            if !s.is_null() {
                xasprintf(
                    &raw mut target,
                    b"=%s:\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name
                        .as_ptr(),
                );
                cmd_find_from_session(&mut state_target, s, FindFlags::empty());
            }
        }
        window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => {
            s = session_find_by_id(SessionId::new((*item).session as u32));
            if !s.is_null() {
                wl = winlink_find_by_index(&raw mut (*s).windows, (*item).winlink);
                if !s.is_null() && !wl.is_null() {
                    xasprintf(
                        &raw mut target,
                        b"=%s:%u.\0".as_ptr() as *const ::core::ffi::c_char,
                        (*s).name
                            .as_ptr(),
                        (*wl).idx,
                    );
                    cmd_find_from_winlink(&mut state_target, wl, FindFlags::empty());
                }
            }
        }
        _ => {}
    }
    if target.is_null() {
        return 0 as i32;
    }
    command = cmd_template_replace((*data).command, target, 1 as i32);
    if !command.is_null() && *command as i32 != '\0' as i32 {
        state = cmdq_new_state(&state_target, ptr::null_mut(), QueueStateFlags::empty());
        if let Err(error) = cmd_parse_and_append(command, ptr::null_mut(), c, state)
            && !c.is_null()
        {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                *first = toupper(*first as i32) as u8;
            }
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&error));
        }
        cmdq_free_state(state);
    }
    free(command as *mut ::core::ffi::c_void);
    free(target as *mut ::core::ffi::c_void);
    return 1 as i32;
}
unsafe fn window_switch_prompt_callback(
    data: *mut window_switch_modedata,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    if key.0 != prompt_key_result::PROMPT_KEY_HANDLED.0 {
        return prompt_result::PROMPT_CONTINUE;
    }
    if s.is_null() {
        s = b"\0".as_ptr() as *const ::core::ffi::c_char;
    } else if *s as i32 != '\0' as i32 {
        s = s.offset(1);
    }
    free((*data).filter as *mut ::core::ffi::c_void);
    (*data).filter = xstrdup(s);
    window_switch_build(data);
    (*data).current = 0 as u32;
    (*data).offset = 0 as u32;
    return prompt_result::PROMPT_CONTINUE;
}
unsafe fn window_switch_key(
    data: *mut window_switch_modedata,
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    mut key: Key,
    mut m: *mut MouseEvent,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut visible: u32 = 0;
    let mut current: u32 = (*data).current;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut size: u32 = (*data).matches_size;
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut redraw: i32 = 0 as i32;
    let mode_data = &*data;
    let screen = &mode_data.screen;
    let grid = &*screen.grid;
    let screen_width = grid.width;
    let screen_height = grid.height;
    if key.is_mouse() {
        if m.is_null() || cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32 {
            return;
        }
        if !(*data)
            .prompt
            .is_null()
            && screen_height != 0 as u32
            && y == screen_height - 1
            && (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32
            && (*m).button & MOUSE_MASK_DRAG as u32 == 0
            && !((*m).button & MOUSE_MASK_BUTTONS as u32 == 3 as u32)
        {
            result = prompt_mouse((*data).prompt, x, 0 as u32, screen_width, &raw mut redraw);
            if redraw != 0 || result.0 == prompt_key_result::PROMPT_KEY_HANDLED.0 {
                window_switch_draw_screen(wme);
                (*wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            }
            return;
        }
        match u64::from(key) {
            38654705664 => {
                if size != 0 as u32 && current != 0 as u32 {
                    window_switch_set_current(data, current - 1);
                }
            }
            34359738368 => {
                if size != 0 && current != size - 1 {
                    window_switch_set_current(data, current + 1);
                }
            }
            17179869440 | 47244640512 => {
                if y >= window_switch_visible(data) || (*data).offset + y >= size {
                    return;
                }
                window_switch_set_current(data, (*data).offset + y);
                if key == Key::DOUBLECLICK1_PANE {
                    if window_switch_run_command(data, c) != 0 {
                        window_pane_reset_mode(wp);
                    }
                    return;
                }
            }
            _ => return,
        }
    } else {
        match u64::from(key) {
            35184372088944 | 35184372088939 => {
                key = Key::UP;
            }
            35184372088942 | 35184372088938 => {
                key = Key::DOWN;
            }
            _ => {}
        }
        match u64::from(key) {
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
        if !(*data)
            .prompt
            .is_null()
        {
            result = prompt_key((*data).prompt, key, &raw mut redraw);
            if redraw != 0 {
                window_switch_draw_screen(wme);
                (*wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            }
            if result.0 == prompt_key_result::PROMPT_KEY_HANDLED.0
                || result.0 == prompt_key_result::PROMPT_KEY_NOT_HANDLED.0
            {
                return;
            }
            current = (*data).current;
            size = (*data).matches_size;
        }
        match u64::from(key) {
            8589934619 => {
                if size != 0 as u32 {
                    if current == 0 as u32 {
                        window_switch_set_current(data, size - 1);
                    } else {
                        window_switch_set_current(data, current - 1);
                    }
                }
            }
            8589934620 => {
                if size != 0 as u32 {
                    if current == size - 1 {
                        window_switch_set_current(data, 0);
                    } else {
                        window_switch_set_current(data, current + 1);
                    }
                }
            }
            8589934617 => {
                visible = window_switch_visible(data);
                if current >= visible {
                    window_switch_set_current(data, current - visible);
                } else {
                    window_switch_set_current(data, 0 as u32);
                }
            }
            8589934616 => {
                visible = window_switch_visible(data);
                window_switch_set_current(data, current + visible);
            }
            8589934614 => {
                window_switch_set_current(data, 0 as u32);
            }
            8589934615 => {
                if size > 0 as u32 {
                    window_switch_set_current(data, size - 1);
                }
            }
            _ => {}
        }
    }
    window_switch_draw_screen(wme);
    (*wp)
        .flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}

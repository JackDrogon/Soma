use crate::app::log::log_debug;
pub use crate::app::server_client::client;
use crate::app::server_fn::{server_redraw_window, server_unzoom_window};
use crate::app::tmux::global_s_options;
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::{CmdFlow, CmdResult, cmd_mouse_at, cmd_template_replace};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_append, cmdq_free_state, cmdq_get_client, cmdq_new_state,
};
pub use crate::command::cmd_queue::{cmdq_item, cmdq_state};
use crate::config::options::{OptionStore, options_get_number};
use crate::format::draw::{format_draw, format_width};
pub use crate::format::format_tree;
use crate::format::{format_add, format_create_defaults, format_expand, format_free};
pub use crate::mux::session::session;

pub use crate::mux::window::window_pane;
use crate::mux::window::window_zoom;
use crate::platform::xmalloc::{xasprintf, xcalloc, xmalloc, xreallocarray, xstrdup};
use crate::terminal::colour::{AnsiColour, Colour, ThemeColour};
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::{CursorStyle, Screen};
use crate::terminal::screen::{ScreenMode, screen_free, screen_init, screen_resize};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_clearendofline, screen_write_clearscreen,
    screen_write_cursormove, screen_write_puts,
};
use crate::terminal::style::style_apply;
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::menu::{box_lines, menu, menu_item};
use crate::ui::menu::{menu_add_items, menu_create, menu_display, menu_free};
use crate::ui::prompt::PromptCallbacks;
pub use crate::ui::prompt::prompt;
use crate::ui::prompt::{
    prompt_closed, prompt_create, prompt_draw, prompt_free, prompt_key, prompt_mouse, prompt_set_options,
};
pub use crate::ui::prompt::{
    prompt_create_data, prompt_draw_data, prompt_key_result, prompt_result, prompt_type,
};
pub use crate::ui::sort::sort_criteria;
use crate::ui::sort::{sort_next_order, sort_order_from_string, sort_order_to_string};
use crate::ui::status::{status_message_set, status_prompt_input_cb};
use std::{mem, ptr};

pub use crate::config::key_string::Key;
use crate::config::key_string::{KeyModifiers, key_to_cstring};
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strlen, strstr, tolower, toupper};
use crate::ui::window_buffer::window_buffer_itemdata;
use crate::ui::window_client::window_client_itemdata;
use crate::ui::window_customize::window_customize_itemdata;
use crate::ui::window_tree::window_tree_itemdata;
use std::ffi::CStr;

/// Carries each mode's item without erasing its pointer type at the tree boundary.
#[derive(Clone, Copy)]
#[repr(C)]
pub enum TreeItem {
    None,
    Buffer(*mut window_buffer_itemdata),
    Client(*mut window_client_itemdata),
    Customize(*mut window_customize_itemdata),
    Tree(*mut window_tree_itemdata),
}

impl TreeItem {
    pub fn buffer(self) -> *mut window_buffer_itemdata {
        match self {
            Self::Buffer(item) => item,
            Self::None => ptr::null_mut(),
            _ => unreachable!("buffer tree item belongs to another mode"),
        }
    }

    pub fn client(self) -> *mut window_client_itemdata {
        match self {
            Self::Client(item) => item,
            Self::None => ptr::null_mut(),
            _ => unreachable!("client tree item belongs to another mode"),
        }
    }

    pub fn customize(self) -> *mut window_customize_itemdata {
        match self {
            Self::Customize(item) => item,
            Self::None => ptr::null_mut(),
            _ => unreachable!("customize tree item belongs to another mode"),
        }
    }

    pub fn tree(self) -> *mut window_tree_itemdata {
        match self {
            Self::Tree(item) => item,
            Self::None => ptr::null_mut(),
            _ => unreachable!("tree item belongs to another mode"),
        }
    }
}

/// Tree callbacks run at the same points as the optional C callbacks.
pub trait TreeMode {
    unsafe fn build(&mut self, sort: *mut sort_criteria, tag: *mut u64, filter: *const i8);

    unsafe fn draw(&mut self, _item: TreeItem, _writer: *mut ScreenWriter, _width: u32, _height: u32) {}
    fn has_preview(&self) -> bool {
        false
    }
    unsafe fn search(&mut self, _item: TreeItem, _text: *const i8, _icase: i32) -> Option<i32> {
        None
    }
    unsafe fn menu(&mut self, _client: *mut client, _key: Key) {}
    unsafe fn height(&mut self, _screen_height: u32) -> Option<u32> {
        None
    }
    unsafe fn key(&mut self, _item: TreeItem, _line: u32) -> Option<Key> {
        None
    }
    fn has_swap(&self) -> bool {
        false
    }
    unsafe fn swap(&mut self, _current: TreeItem, _other: TreeItem, _sort: *mut sort_criteria) -> Option<i32> {
        None
    }
    unsafe fn sort(&mut self, _sort: *mut sort_criteria) {}
    unsafe fn help(&mut self, _width: *mut u32, _item: *mut *const i8) -> Option<*mut *const i8> {
        None
    }
}

// Every mode uses the same unsafe raw-pointer callback boundary; keep its
// declaration here rather than duplicating the qualifier in each forwarding method.
macro_rules! unsafe_tree_callbacks {
    ($mode:ty {
        $(safe fn $safe_name:ident($($safe_args:tt)*) -> $safe_result:ty $safe_body:block)*
        $(fn $name:ident($($args:tt)*) $(-> $result:ty)? $body:block)*
    }) => {
        impl $crate::ui::mode_tree::TreeMode for $mode {
            $(fn $safe_name($($safe_args)*) -> $safe_result $safe_body)*
            $(unsafe fn $name($($args)*) $(-> $result)? $body)*
        }
    };
}
pub(crate) use unsafe_tree_callbacks;

unsafe fn tree_mode(mtd: *mut mode_tree_data) -> *mut dyn TreeMode {
    (*mtd)
        .modedata
        .assume_init()
}
#[repr(C)]
pub struct mode_tree_data {
    pub dead: i32,
    pub references: u32,
    pub zoomed: i32,
    pub wp: *mut window_pane,
    pub modedata: std::mem::MaybeUninit<*mut dyn TreeMode>,
    pub menu: *const menu_item,
    pub sort_crit: sort_criteria,
    pub view_name: *const ::core::ffi::c_char,
    pub children: mode_tree_list,
    pub saved: mode_tree_list,
    pub line_list: *mut mode_tree_line,
    pub line_size: u32,
    pub depth: u32,
    pub maxdepth: u32,
    pub width: u32,
    pub height: u32,
    pub offset: u32,
    pub current: u32,
    pub screen: Screen,
    pub prompt: *mut prompt,
    pub prompt_data: *mut mode_tree_prompt,
    pub prompt_cx: u32,
    pub prompt_top: i32,
    pub preview: i32,
    pub search: *mut ::core::ffi::c_char,
    pub filter: *mut ::core::ffi::c_char,
    pub no_matches: i32,
    pub search_dir: mode_tree_search_dir,
    pub search_icase: i32,
    pub help: i32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct mode_tree_search_dir(pub u32);
impl mode_tree_search_dir {
    pub const MODE_TREE_SEARCH_FORWARD: Self = Self(0);
    pub const MODE_TREE_SEARCH_BACKWARD: Self = Self(1);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct mode_tree_prompt {
    pub mtd: *mut mode_tree_data,
    pub c: *mut client,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct mode_tree_line {
    pub item: *mut mode_tree_item,
    pub depth: u32,
    pub last: i32,
    pub flat: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct mode_tree_item {
    pub parent: *mut mode_tree_item,
    pub itemdata: TreeItem,
    pub line: u32,
    pub key: Key,
    pub keystr: *const ::core::ffi::c_char,
    pub keylen: usize,
    pub tag: u64,
    pub name: *const ::core::ffi::c_char,
    pub text: *const ::core::ffi::c_char,
    pub expanded: i32,
    pub tagged: i32,
    pub draw_as_parent: i32,
    pub no_tag: i32,
    pub align: i32,
    pub children: mode_tree_list,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub tqe_next: *mut mode_tree_item,
    pub tqe_prev: *mut *mut mode_tree_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct mode_tree_list {
    pub tqh_first: *mut mode_tree_item,
    pub tqh_last: *mut *mut mode_tree_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct mode_tree_menu {
    pub data: *mut mode_tree_data,
    pub c: *mut client,
    pub line: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct mode_tree_preview(pub u32);
impl mode_tree_preview {
    pub const MODE_TREE_PREVIEW_OFF: Self = Self(0);
    pub const MODE_TREE_PREVIEW_NORMAL: Self = Self(1);
    pub const MODE_TREE_PREVIEW_BIG: Self = Self(2);
}
pub use crate::platform::libc_bindings::UINT64_MAX;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const MOUSE_MASK_BUTTONS: i32 = 195 as i32;
pub const MOUSE_MASK_DRAG: i32 = 32 as i32;
pub const MOUSE_BUTTON_1: i32 = 0 as i32;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_ACCEPT: i32 = 0x20 as i32;
pub const PROMPT_ISMODE: i32 = 0x800 as i32;
pub const MODE_TREE_PREFIX_FORMAT: [::core::ffi::c_char; 509] = unsafe {
    mem::transmute::<
        [u8; 509],
        [::core::ffi::c_char; 509],
    >(
        *b"#[fg=themelightgrey]#[bg=default]#[noacs]#{p/#{mode_tree_key_width}:#{?#{!=:#{mode_tree_key},},(#{mode_tree_key}),}}#{R:#{?mode_tree_parent_last,    ,#[acs]x#[fg=themelightgrey]#[bg=default]#[noacs]   },#{mode_tree_repeat}}#{?mode_tree_branch,#[acs]#{?mode_tree_last,mq,tq}+#[fg=themelightgrey]#[bg=default]#[noacs] ,}#{?mode_tree_has_children,#{?mode_tree_expanded,#[fg=themered]-#[fg=themelightgrey]#[bg=default]#[noacs] ,#[fg=themegreen]+#[fg=themelightgrey]#[bg=default]#[noacs] },#{?mode_tree_flat,,  }}\0",
    )
};
static mode_tree_menu_items: [(&CStr, Key); 4] = [
    (c"Scroll Left", Key::from_char('<')),
    (c"Scroll Right", Key::from_char('>')),
    (c"", Key::NONE),
    (c"Cancel", Key::from_char('q')),
];
static mode_tree_help_start: [&CStr; 20] = [
    c"#[fg=themelightgrey]      Up, k #[#{E:tree-mode-border-style},acs]x#[default] Move cursor up",
    c"#[fg=themelightgrey]    Down, j #[#{E:tree-mode-border-style},acs]x#[default] Move cursor down",
    c"#[fg=themelightgrey]          g #[#{E:tree-mode-border-style},acs]x#[default] Go to top",
    c"#[fg=themelightgrey]          G #[#{E:tree-mode-border-style},acs]x#[default] Go to bottom",
    c"#[fg=themelightgrey] PPage, C-b #[#{E:tree-mode-border-style},acs]x#[default] Page up",
    c"#[fg=themelightgrey] NPage, C-f #[#{E:tree-mode-border-style},acs]x#[default] Page down",
    c"#[fg=themelightgrey]    Left, h #[#{E:tree-mode-border-style},acs]x#[default] Collapse %1",
    c"#[fg=themelightgrey]   Right, l #[#{E:tree-mode-border-style},acs]x#[default] Expand %1",
    c"#[fg=themelightgrey]        M-- #[#{E:tree-mode-border-style},acs]x#[default] Collapse all %1s",
    c"#[fg=themelightgrey]        M-+ #[#{E:tree-mode-border-style},acs]x#[default] Expand all %1s",
    c"#[fg=themelightgrey]          t #[#{E:tree-mode-border-style},acs]x#[default] Toggle %1 tag",
    c"#[fg=themelightgrey]          T #[#{E:tree-mode-border-style},acs]x#[default] Untag all %1s",
    c"#[fg=themelightgrey]        C-t #[#{E:tree-mode-border-style},acs]x#[default] Tag all %1s",
    c"#[fg=themelightgrey]        C-s #[#{E:tree-mode-border-style},acs]x#[default] Search forward",
    c"#[fg=themelightgrey]          n #[#{E:tree-mode-border-style},acs]x#[default] Repeat search forward",
    c"#[fg=themelightgrey]          N #[#{E:tree-mode-border-style},acs]x#[default] Repeat search backward",
    c"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Filter %1s",
    c"#[fg=themelightgrey]          O #[#{E:tree-mode-border-style},acs]x#[default] Change sort order",
    c"#[fg=themelightgrey]          r #[#{E:tree-mode-border-style},acs]x#[default] Reverse sort order",
    c"#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle preview",
];
static mode_tree_help_end: &CStr =
    c"#[fg=themelightgrey]  q, Escape #[#{E:tree-mode-border-style},acs]x#[default] Exit mode";
pub const MODE_TREE_HELP_DEFAULT_WIDTH: i32 = 39 as i32;
unsafe extern "C" fn mode_tree_is_lowercase(mut ptr: *const ::core::ffi::c_char) -> i32 {
    while *ptr as i32 != '\0' as i32 {
        if *ptr as i32 != tolower(*ptr as u8 as i32) {
            return 0 as i32;
        }
        ptr = ptr.offset(1);
    }
    return 1 as i32;
}
unsafe extern "C" fn mode_tree_find_item(mut mtl: *mut mode_tree_list, mut tag: u64) -> *mut mode_tree_item {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut child: *mut mode_tree_item = ptr::null_mut();
    mti = (*mtl).tqh_first as *mut mode_tree_item;
    while !mti.is_null() {
        if (*mti).tag == tag {
            return mti;
        }
        child = mode_tree_find_item(&raw mut (*mti).children, tag);
        if !child.is_null() {
            return child;
        }
        mti = (*mti)
            .entry
            .tqe_next;
    }
    return ptr::null_mut();
}
unsafe extern "C" fn mode_tree_free_item(mut mti: *mut mode_tree_item) {
    mode_tree_free_items(&raw mut (*mti).children);
    free(
        (*mti)
            .name
            .cast_mut()
            .cast(),
    );
    free(
        (*mti)
            .text
            .cast_mut()
            .cast(),
    );
    free(
        (*mti)
            .keystr
            .cast_mut()
            .cast(),
    );
    free(mti.cast());
}
unsafe extern "C" fn mode_tree_free_items(mut mtl: *mut mode_tree_list) {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut mti1: *mut mode_tree_item = ptr::null_mut();
    mti = (*mtl).tqh_first as *mut mode_tree_item;
    while !mti.is_null() && {
        let item = &mut *mti;
        mti1 = item
            .entry
            .tqe_next;
        1 as i32 != 0
    } {
        let item = &mut *mti;
        let next = item
            .entry
            .tqe_next;
        let previous = item
            .entry
            .tqe_prev;
        if !next.is_null() {
            let next_item = &mut *next;
            next_item
                .entry
                .tqe_prev = previous;
        } else {
            (*mtl).tqh_last = previous;
        }
        *previous = next;
        mode_tree_free_item(mti);
        mti = mti1;
    }
}
fn offset_if_past_window(current: u32, height: u32) -> Option<u32> {
    // A height callback can leave the list at zero rows; C then never scrolls.
    if current > height.wrapping_sub(1) {
        Some(current - height + 1)
    } else {
        None
    }
}

fn down_past_window(current: u32, offset: u32, height: u32) -> bool {
    // A zero-row list can scroll once its offset is nonzero.
    current > (offset + height).wrapping_sub(1)
}

/// Pane `xoff`/`yoff` are signed. C adds them through `u32`, which wraps a
/// negative offset. A step that does not fit is clamped to 0.
fn add_pane_offset(origin: u32, offset: i32) -> u32 {
    if offset >= 0 {
        origin + (offset as u32)
    } else {
        origin
            .checked_sub(offset.unsigned_abs())
            .unwrap_or(0)
    }
}

unsafe extern "C" fn mode_tree_check_selected(mut mtd: *mut mode_tree_data) {
    if let Some(offset) = offset_if_past_window((*mtd).current, (*mtd).height) {
        (*mtd).offset = offset;
    }
}
unsafe extern "C" fn mode_tree_clear_lines(mut mtd: *mut mode_tree_data) {
    free(
        (*mtd)
            .line_list
            .cast(),
    );
    (*mtd).line_list = ptr::null_mut();
    (*mtd).line_size = 0 as u32;
}
unsafe extern "C" fn mode_tree_build_lines(
    mut mtd: *mut mode_tree_data,
    mut mtl: *mut mode_tree_list,
    mut depth: u32,
) {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut line: *mut mode_tree_line = ptr::null_mut();
    let mut i: u32 = 0;
    let mut flat: i32 = 1 as i32;
    (*mtd).depth = depth;
    if depth > (*mtd).maxdepth {
        (*mtd).maxdepth = depth;
    }
    mti = (*mtl).tqh_first as *mut mode_tree_item;
    while !mti.is_null() {
        (*mtd).line_list = xreallocarray(
            (*mtd)
                .line_list
                .cast(),
            ((*mtd).line_size + 1) as usize,
            size_of::<mode_tree_line>(),
        ) as *mut mode_tree_line;
        let c2rust_fresh0 = (*mtd).line_size;
        (*mtd).line_size = (*mtd).line_size + 1;
        line = (*mtd)
            .line_list
            .offset(c2rust_fresh0 as isize) as *mut mode_tree_line;
        (*line).item = mti;
        (*line).depth = depth;
        (*line).last = (mti == *(*((*mtl).tqh_last as *mut mode_tree_list)).tqh_last) as i32;
        (*mti).line = (*mtd).line_size - 1;
        if !(*mti)
            .children
            .tqh_first
            .is_null()
        {
            flat = 0 as i32;
        }
        if (*mti).expanded != 0 {
            mode_tree_build_lines(mtd, &raw mut (*mti).children, depth + 1);
        }
        if let Some(key) = (*tree_mode(mtd)).key((*mti).itemdata, (*mti).line) {
            (*mti).key = key;
            if (*mti).key == Key::UNKNOWN {
                (*mti).key = Key::NONE;
            }
        } else if (*mti).line < 10 as u32 {
            (*mti).key = Key::from((u32::from(b'0') + (*mti).line) as u64);
        } else if (*mti).line < 36 as u32 {
            // line is in 10..36, so 'a' + line - 10 stays in 'a'..='z'.
            (*mti).key = Key::from((u32::from(b'a') + (*mti).line - 10) as u64) | KeyModifiers::META;
        } else {
            (*mti).key = Key::NONE;
        }
        if (*mti).key != Key::NONE {
            (*mti).keystr = xstrdup(key_to_cstring((*mti).key, false).as_ptr());
            (*mti).keylen = strlen((*mti).keystr);
        } else {
            (*mti).keystr = ptr::null();
            (*mti).keylen = 0 as usize;
        }
        mti = (*mti)
            .entry
            .tqe_next;
    }
    mti = (*mtl).tqh_first as *mut mode_tree_item;
    while !mti.is_null() {
        i = 0 as u32;
        while i < (*mtd).line_size {
            line = (*mtd)
                .line_list
                .offset(i as isize) as *mut mode_tree_line;
            if (*line).item == mti {
                (*line).flat = flat;
            }
            i = i + 1;
        }
        mti = (*mti)
            .entry
            .tqe_next;
    }
}
unsafe extern "C" fn mode_tree_clear_tagged(mut mtl: *mut mode_tree_list) {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    mti = (*mtl).tqh_first as *mut mode_tree_item;
    while !mti.is_null() {
        (*mti).tagged = 0 as i32;
        mode_tree_clear_tagged(&raw mut (*mti).children);
        mti = (*mti)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_up(mut mtd: *mut mode_tree_data, mut wrap: i32) {
    if (*mtd).line_size == 0 as u32 {
        return;
    }
    if (*mtd).current == 0 as u32 {
        if wrap != 0 {
            (*mtd).current = (*mtd).line_size - 1;
            if (*mtd).line_size >= (*mtd).height {
                (*mtd).offset = (*mtd).line_size - (*mtd).height;
            }
        }
    } else {
        (*mtd).current -= 1;
        if (*mtd).current < (*mtd).offset {
            (*mtd).offset -= 1;
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_down(mut mtd: *mut mode_tree_data, mut wrap: i32) -> i32 {
    if (*mtd).line_size == 0 as u32 {
        return 0 as i32;
    }
    if (*mtd).current == (*mtd).line_size - 1 {
        if wrap != 0 {
            (*mtd).current = 0 as u32;
            (*mtd).offset = 0 as u32;
        } else {
            return 0 as i32;
        }
    } else {
        (*mtd).current += 1;
        if down_past_window((*mtd).current, (*mtd).offset, (*mtd).height) {
            (*mtd).offset += 1;
        }
    }
    return 1 as i32;
}
unsafe extern "C" fn mode_tree_swap(mut mtd: *mut mode_tree_data, mut direction: i32) {
    let current_line_pointer = (*mtd)
        .line_list
        .offset((*mtd).current as isize);
    let current_line = &*current_line_pointer;
    let current_depth = current_line.depth;
    let mut swap_with: u32 = 0;
    let mut swap_with_depth: u32 = 0;
    if !(*tree_mode(mtd)).has_swap() {
        return;
    }
    swap_with = (*mtd).current;
    loop {
        if direction < 0 as i32 && swap_with < (-direction) as u32 {
            return;
        }
        if direction > 0 && swap_with + direction as u32 >= (*mtd).line_size {
            return;
        }
        // direction is +1 or -1 from the key handler. The guards above make the step fit.
        swap_with = if direction >= 0 {
            swap_with + (direction as u32)
        } else {
            swap_with - ((-direction) as u32)
        };
        let swap_line_pointer = (*mtd)
            .line_list
            .offset(swap_with as isize);
        let swap_line = &*swap_line_pointer;
        swap_with_depth = swap_line.depth;
        if swap_with_depth <= current_depth {
            break;
        }
    }
    if swap_with_depth != current_depth {
        return;
    }
    let current_line = &*(*mtd)
        .line_list
        .add((*mtd).current as usize);
    let current_item = &*current_line.item;
    let swap_line = &*(*mtd)
        .line_list
        .add(swap_with as usize);
    let swap_item = &*swap_line.item;
    if matches!(
        (*tree_mode(mtd)).swap(current_item.itemdata, swap_item.itemdata, &raw mut (*mtd).sort_crit),
        Some(result) if result != 0
    ) {
        (*mtd).current = swap_with;
        mode_tree_build(mtd);
    }
}
pub unsafe fn mode_tree_get_current(mut mtd: *mut mode_tree_data) -> TreeItem {
    if (*mtd).line_size == 0 as u32 {
        return TreeItem::None;
    }
    let line_pointer = (*mtd)
        .line_list
        .offset((*mtd).current as isize);
    let line = &*line_pointer;
    let item = &*line.item;
    return item.itemdata;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_get_current_name(mut mtd: *mut mode_tree_data) -> *const ::core::ffi::c_char {
    let line_pointer = (*mtd)
        .line_list
        .offset((*mtd).current as isize);
    let line = &*line_pointer;
    let item = &*line.item;
    return item.name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_select_top(mut mtd: *mut mode_tree_data) {
    (*mtd).current = 0 as u32;
    (*mtd).offset = 0 as u32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_expand_current(mut mtd: *mut mode_tree_data) {
    let line_pointer = (*mtd)
        .line_list
        .offset((*mtd).current as isize);
    let line = &*line_pointer;
    let item = &mut *line.item;
    if item.expanded == 0 {
        item.expanded = 1 as i32;
        mode_tree_build(mtd);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_collapse_current(mut mtd: *mut mode_tree_data) {
    let line_pointer = (*mtd)
        .line_list
        .offset((*mtd).current as isize);
    let line = &*line_pointer;
    let item = &mut *line.item;
    if item.expanded != 0 {
        item.expanded = 0 as i32;
        mode_tree_build(mtd);
    }
}
unsafe extern "C" fn mode_tree_get_tag(mut mtd: *mut mode_tree_data, mut tag: u64, mut found: *mut u32) -> i32 {
    let mut i: u32 = 0;
    i = 0 as u32;
    while i < (*mtd).line_size {
        let line_pointer = (*mtd)
            .line_list
            .offset(i as isize);
        let line = &*line_pointer;
        let item = &*line.item;
        if item.tag == tag {
            break;
        }
        i = i + 1;
    }
    if i != (*mtd).line_size {
        *found = i;
        return 1 as i32;
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_expand(mut mtd: *mut mode_tree_data, mut tag: u64) {
    let mut found: u32 = 0;
    if mode_tree_get_tag(mtd, tag, &raw mut found) == 0 {
        return;
    }
    let line_pointer = (*mtd)
        .line_list
        .offset(found as isize);
    let line = &*line_pointer;
    let item = &mut *line.item;
    if item.expanded == 0 {
        item.expanded = 1 as i32;
        mode_tree_build(mtd);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_set_current(mut mtd: *mut mode_tree_data, mut tag: u64) -> i32 {
    let mut found: u32 = 0;
    if mode_tree_get_tag(mtd, tag, &raw mut found) != 0 {
        (*mtd).current = found;
        (*mtd).offset = offset_if_past_window(found, (*mtd).height).unwrap_or(0);
        return 1 as i32;
    }
    if (*mtd).current >= (*mtd).line_size {
        if (*mtd).line_size == 0 as u32 {
            return 0 as i32;
        }
        (*mtd).current = (*mtd).line_size - 1;
        (*mtd).offset = offset_if_past_window((*mtd).current, (*mtd).height).unwrap_or(0);
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_count_tagged(mut mtd: *mut mode_tree_data) -> u32 {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut i: u32 = 0;
    let mut tagged: u32 = 0;
    tagged = 0 as u32;
    i = 0 as u32;
    while i < (*mtd).line_size {
        let line_pointer = (*mtd)
            .line_list
            .offset(i as isize);
        let line = &*line_pointer;
        mti = line.item;
        if (*mti).tagged != 0 {
            tagged = tagged + 1;
        }
        i = i + 1;
    }
    return tagged;
}
pub unsafe fn mode_tree_each_tagged<F: FnMut(TreeItem, *mut client, Key)>(
    mut mtd: *mut mode_tree_data,
    mut cb: F,
    mut c: *mut client,
    mut key: Key,
    mut current: i32,
) {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut i: u32 = 0;
    let mut fired: i32 = 0;
    fired = 0 as i32;
    i = 0 as u32;
    while i < (*mtd).line_size {
        let line_pointer = (*mtd)
            .line_list
            .offset(i as isize);
        let line = &*line_pointer;
        mti = line.item;
        if (*mti).tagged != 0 {
            fired = 1 as i32;
            cb((*mti).itemdata, c, key);
        }
        i = i + 1;
    }
    if fired == 0 && current != 0 {
        let line_pointer = (*mtd)
            .line_list
            .offset((*mtd).current as isize);
        let line = &*line_pointer;
        mti = line.item;
        cb((*mti).itemdata, c, key);
    }
}
pub unsafe fn mode_tree_start(
    mut wp: *mut window_pane,
    mut args: *mut Args,
    modedata: *mut dyn TreeMode,
    mut menu: *const menu_item,
    mut s: *mut *mut Screen,
) -> *mut mode_tree_data {
    let mut mtd: *mut mode_tree_data = ptr::null_mut();
    mtd = xcalloc(1 as usize, size_of::<mode_tree_data>()) as *mut mode_tree_data;
    (*mtd).references = 1 as u32;
    (*mtd).wp = wp;
    (*mtd)
        .modedata
        .write(modedata);
    (*mtd).menu = menu;
    if !(*tree_mode(mtd)).has_preview() {
        (*mtd).preview = mode_tree_preview::MODE_TREE_PREVIEW_OFF.0 as i32;
    } else if args_has(args, 'N' as u8) > 1 as i32 {
        (*mtd).preview = mode_tree_preview::MODE_TREE_PREVIEW_BIG.0 as i32;
    } else if args_has(args, 'N' as u8) != 0 {
        (*mtd).preview = mode_tree_preview::MODE_TREE_PREVIEW_OFF.0 as i32;
    } else {
        (*mtd).preview = mode_tree_preview::MODE_TREE_PREVIEW_NORMAL.0 as i32;
    }
    (*mtd)
        .sort_crit
        .order = sort_order_from_string(args_get(args, 'O' as u8));
    (*mtd)
        .sort_crit
        .reversed = args_has(args, 'r' as u8);
    if args_has(args, 'f' as u8) != 0 {
        (*mtd).filter = xstrdup(args_get(args, 'f' as u8));
    } else {
        (*mtd).filter = ptr::null_mut();
    }
    (*mtd)
        .children
        .tqh_first = ptr::null_mut();
    (*mtd)
        .children
        .tqh_last = &raw mut (*mtd)
        .children
        .tqh_first;
    *s = &raw mut (*mtd).screen;
    let pane = &*wp;
    let grid = &*pane
        .base
        .grid;
    screen_init(*s, grid.width, grid.height, 0 as u32);
    let screen = &mut **s;
    screen
        .mode
        .remove(ScreenMode::CURSOR);
    return mtd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_zoom(mut mtd: *mut mode_tree_data, mut args: *mut Args) {
    let pane_pointer = (*mtd).wp;
    if args_has(args, 'Z' as u8) != 0 {
        let pane = &*pane_pointer;
        let window_pointer = pane.window();
        let window = &*window_pointer;
        (*mtd).zoomed = window.flags & WINDOW_ZOOMED;
        if (*mtd).zoomed == 0 && window_zoom(pane_pointer) == 0 as i32 {
            server_redraw_window(window_pointer);
        }
    } else {
        (*mtd).zoomed = -1 as i32;
    };
}
unsafe extern "C" fn mode_tree_set_height(mut mtd: *mut mode_tree_data) {
    let screen_pointer = &raw mut (*mtd).screen;
    let screen = &*screen_pointer;
    let grid = &*screen.grid;
    let screen_y = grid.height;
    if let Some(height) = (*tree_mode(mtd)).height(screen_y) {
        if height < screen_y {
            (*mtd).height = screen_y - height;
        }
    } else if (*mtd).preview == mode_tree_preview::MODE_TREE_PREVIEW_NORMAL.0 as i32 {
        (*mtd).height = (screen_y / 3) * 2;
        if (*mtd).height > (*mtd).line_size {
            (*mtd).height = screen_y / 2;
        }
        if (*mtd).height < 10 as u32 {
            (*mtd).height = screen_y;
        }
    } else if (*mtd).preview == mode_tree_preview::MODE_TREE_PREVIEW_BIG.0 as i32 {
        (*mtd).height = screen_y / 4;
        if (*mtd).height > (*mtd).line_size {
            (*mtd).height = (*mtd).line_size;
        }
        if (*mtd).height < 2 as u32 {
            (*mtd).height = 2 as u32;
        }
    } else {
        (*mtd).height = screen_y;
    }
    // BIG preview can be two rows tall in a one-row pane.
    if screen_y.wrapping_sub((*mtd).height) < 2 {
        (*mtd).height = screen_y;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_build(mut mtd: *mut mode_tree_data) {
    let screen_pointer = &raw mut (*mtd).screen;
    let mut tag: u64 = 0;
    if !(*mtd)
        .line_list
        .is_null()
    {
        let line_pointer = (*mtd)
            .line_list
            .offset((*mtd).current as isize);
        let line = &*line_pointer;
        let item = &*line.item;
        tag = item.tag;
    } else {
        tag = UINT64_MAX as u64;
    }
    if !(*mtd)
        .children
        .tqh_first
        .is_null()
    {
        *(*mtd)
            .saved
            .tqh_last = (*mtd)
            .children
            .tqh_first;
        let first_child = &mut *(*mtd)
            .children
            .tqh_first;
        first_child
            .entry
            .tqe_prev = (*mtd)
            .saved
            .tqh_last;
        (*mtd)
            .saved
            .tqh_last = (*mtd)
            .children
            .tqh_last;
        (*mtd)
            .children
            .tqh_first = ptr::null_mut();
        (*mtd)
            .children
            .tqh_last = &raw mut (*mtd)
            .children
            .tqh_first;
    }
    (*mtd)
        .children
        .tqh_first = ptr::null_mut();
    (*mtd)
        .children
        .tqh_last = &raw mut (*mtd)
        .children
        .tqh_first;
    (*tree_mode(mtd)).sort(&raw mut (*mtd).sort_crit);
    (*tree_mode(mtd)).build(&raw mut (*mtd).sort_crit, &raw mut tag, (*mtd).filter);
    (*mtd).no_matches = (*mtd)
        .children
        .tqh_first
        .is_null() as i32;
    if (*mtd).no_matches != 0 {
        (*tree_mode(mtd)).build(&raw mut (*mtd).sort_crit, &raw mut tag, ptr::null());
    }
    mode_tree_free_items(&raw mut (*mtd).saved);
    (*mtd)
        .saved
        .tqh_first = ptr::null_mut();
    (*mtd)
        .saved
        .tqh_last = &raw mut (*mtd)
        .saved
        .tqh_first;
    mode_tree_clear_lines(mtd);
    (*mtd).maxdepth = 0 as u32;
    mode_tree_build_lines(mtd, &raw mut (*mtd).children, 0 as u32);
    if !(*mtd)
        .line_list
        .is_null()
        && tag == UINT64_MAX as u64
    {
        let line_pointer = (*mtd)
            .line_list
            .offset((*mtd).current as isize);
        let line = &*line_pointer;
        let item = &*line.item;
        tag = item.tag;
    }
    mode_tree_set_current(mtd, tag);
    let screen = &*screen_pointer;
    let grid = &*screen.grid;
    (*mtd).width = grid.width;
    if (*mtd).preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF.0 as i32 {
        mode_tree_set_height(mtd);
    } else {
        (*mtd).height = grid.height;
    }
    mode_tree_check_selected(mtd);
}
unsafe extern "C" fn mode_tree_remove_ref(mut mtd: *mut mode_tree_data) {
    (*mtd).references -= 1;
    if (*mtd).references == 0 {
        free(mtd.cast());
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_free(mut mtd: *mut mode_tree_data) {
    let pane_pointer = (*mtd).wp;
    if (*mtd).zoomed == 0 as i32 {
        let pane = &*pane_pointer;
        server_unzoom_window(pane.window());
    }
    mode_tree_clear_prompt(mtd);
    mode_tree_free_items(&raw mut (*mtd).children);
    mode_tree_clear_lines(mtd);
    screen_free(&raw mut (*mtd).screen);
    free(
        (*mtd)
            .search
            .cast(),
    );
    free(
        (*mtd)
            .filter
            .cast(),
    );
    (*mtd).dead = 1 as i32;
    mode_tree_remove_ref(mtd);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_resize(mut mtd: *mut mode_tree_data, mut sx: u32, mut sy: u32) {
    let mut s: *mut Screen = &raw mut (*mtd).screen;
    screen_resize(s, sx, sy, false);
    mode_tree_build(mtd);
    mode_tree_draw(mtd);
    let pane = &mut *(*mtd).wp;
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}
pub unsafe fn mode_tree_add(
    mut mtd: *mut mode_tree_data,
    mut parent: *mut mode_tree_item,
    itemdata: TreeItem,
    mut tag: u64,
    mut name: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
    mut expanded: i32,
) -> *mut mode_tree_item {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut saved: *mut mode_tree_item = ptr::null_mut();
    log_debug(
        b"%s: %llu, %s %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"mode_tree_add\0".as_ptr() as *const ::core::ffi::c_char,
        tag as u64,
        name,
        if text.is_null() {
            b"\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            text
        },
    );
    mti = xcalloc(1 as usize, size_of::<mode_tree_item>()) as *mut mode_tree_item;
    (*mti).parent = parent;
    (*mti).itemdata = itemdata;
    (*mti).tag = tag;
    (*mti).name = xstrdup(name);
    if !text.is_null() {
        (*mti).text = xstrdup(text);
    }
    saved = mode_tree_find_item(&raw mut (*mtd).saved, tag);
    if !saved.is_null() {
        if parent.is_null() || (*parent).expanded != 0 {
            (*mti).tagged = (*saved).tagged;
        }
        (*mti).expanded = (*saved).expanded;
    } else if expanded == -1 as i32 {
        (*mti).expanded = 1 as i32;
    } else {
        (*mti).expanded = expanded;
    }
    (*mti)
        .children
        .tqh_first = ptr::null_mut();
    (*mti)
        .children
        .tqh_last = &raw mut (*mti)
        .children
        .tqh_first;
    if !parent.is_null() {
        (*mti)
            .entry
            .tqe_next = ptr::null_mut();
        (*mti)
            .entry
            .tqe_prev = (*parent)
            .children
            .tqh_last as *mut *mut mode_tree_item;
        *(*parent)
            .children
            .tqh_last = mti as *mut mode_tree_item;
        (*parent)
            .children
            .tqh_last = &raw mut (*mti)
            .entry
            .tqe_next as *mut *mut mode_tree_item;
    } else {
        (*mti)
            .entry
            .tqe_next = ptr::null_mut();
        (*mti)
            .entry
            .tqe_prev = (*mtd)
            .children
            .tqh_last as *mut *mut mode_tree_item;
        *(*mtd)
            .children
            .tqh_last = mti as *mut mode_tree_item;
        (*mtd)
            .children
            .tqh_last = &raw mut (*mti)
            .entry
            .tqe_next as *mut *mut mode_tree_item;
    }
    return mti;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_view_name(
    mut mtd: *mut mode_tree_data,
    mut name: *const ::core::ffi::c_char,
) {
    (*mtd).view_name = name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_draw_as_parent(mut mti: *mut mode_tree_item) {
    (*mti).draw_as_parent = 1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_no_tag(mut mti: *mut mode_tree_item) {
    (*mti).no_tag = 1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_align(mut mti: *mut mode_tree_item, mut align: i32) {
    (*mti).align = align;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_remove(mut mtd: *mut mode_tree_data, mut mti: *mut mode_tree_item) {
    let mut parent: *mut mode_tree_item = (*mti).parent;
    if !parent.is_null() {
        let item = &mut *mti;
        let next = item
            .entry
            .tqe_next;
        let previous = item
            .entry
            .tqe_prev;
        if !next.is_null() {
            let next_item = &mut *next;
            next_item
                .entry
                .tqe_prev = previous;
        } else {
            (*parent)
                .children
                .tqh_last = previous;
        }
        *previous = next;
    } else {
        let item = &mut *mti;
        let next = item
            .entry
            .tqe_next;
        let previous = item
            .entry
            .tqe_prev;
        if !next.is_null() {
            let next_item = &mut *next;
            next_item
                .entry
                .tqe_prev = previous;
        } else {
            (*mtd)
                .children
                .tqh_last = previous;
        }
        *previous = next;
    }
    mode_tree_free_item(mti);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_draw(mut mtd: *mut mode_tree_data) {
    let pane_pointer = (*mtd).wp;
    let mut s: *mut Screen = &raw mut (*mtd).screen;
    let mut line: *mut mode_tree_line = ptr::null_mut();
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let mut oo: *mut OptionStore = window.options;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut gc0: Cell = Cell::default();
    let mut gc: Cell = Cell::default();
    let mut box_gc: Cell = Cell::default();
    let mut w: u32 = 0;
    let mut h: u32 = 0;
    let mut i: u32 = 0;
    let mut sy: u32 = 0;
    let mut box_x: u32 = 0;
    let mut box_y: u32 = 0;
    let mut width: u32 = 0;
    let mut text_width: u32 = 0;
    let mut prefix_width: u32 = 0;
    let mut left: u32 = 0;
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prefix: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tag: *const ::core::ffi::c_char = ptr::null();
    let mut separator: *const ::core::ffi::c_char = ptr::null();
    let mut n: usize = 0;
    let mut keylen: i32 = 0;
    let vla = ((*mtd).maxdepth + 1) as usize;
    let mut alignlen: Vec<i32> = ::std::vec::from_elem(0, vla);
    let mut dfg: Colour = Colour::Basic(AnsiColour::Black);
    let mut dfg0: Colour = Colour::Basic(AnsiColour::Black);
    if (*mtd).line_size == 0 as u32 {
        return;
    }
    w = (*mtd).width;
    h = (*mtd).height;
    if w == 0 as u32 || h == 0 as u32 {
        return;
    }
    memcpy((&raw mut gc0).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
    memcpy((&raw mut gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
    style_apply(
        &raw mut gc,
        oo,
        b"tree-mode-selection-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    memcpy((&raw mut box_gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
    style_apply(
        &raw mut box_gc,
        oo,
        b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    dfg = gc.foreground;
    dfg0 = gc0.foreground;
    ctx = ScreenWriter::start(s);
    screen_write_clearscreen(&raw mut ctx, Colour::Default);
    ft = format_create_defaults(
        pane.model
            .expect("mode tree pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        pane_pointer,
    );
    keylen = 0 as i32;
    i = 0 as u32;
    while i < (*mtd).line_size {
        let line_pointer = (*mtd)
            .line_list
            .offset(i as isize);
        let tree_line = &*line_pointer;
        mti = tree_line.item;
        if (*mti).key != Key::NONE {
            if (*mti).keylen as i32 + 3 as i32 > keylen {
                keylen = ((*mti).keylen + 3) as i32;
            }
        }
        i = i + 1;
    }
    i = 0 as u32;
    while i < (*mtd).maxdepth + 1 {
        *alignlen
            .as_mut_ptr()
            .offset(i as isize) = 0 as i32;
        i = i + 1;
    }
    i = 0 as u32;
    while i < (*mtd).line_size {
        line = (*mtd)
            .line_list
            .offset(i as isize) as *mut mode_tree_line;
        mti = (*line).item;
        if (*mti).align != 0
            && strlen((*mti).name) as i32
                > *alignlen
                    .as_mut_ptr()
                    .offset((*line).depth as isize)
        {
            *alignlen
                .as_mut_ptr()
                .offset((*line).depth as isize) = strlen((*mti).name) as i32;
        }
        i = i + 1;
    }
    i = 0 as u32;
    while i < (*mtd).line_size {
        if i >= (*mtd).offset {
            // h >= 1: mode_tree_draw returns earlier when the list height is 0.
            if i > (*mtd).offset + h - 1 {
                break;
            }
            line = (*mtd)
                .line_list
                .offset(i as isize) as *mut mode_tree_line;
            mti = (*line).item;
            screen_write_cursormove(&raw mut ctx, Some(0), Some(i - (*mtd).offset), false);
            if (*mti).key != Key::NONE {
                format_add(ft, b"mode_tree_key\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.c_str((*mti).keystr)
                });
            } else {
                format_add(ft, b"mode_tree_key\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(b"")
                });
            }
            format_add(ft, b"mode_tree_key_width\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{keylen}")
            });
            format_add(ft, b"mode_tree_selected\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (i == (*mtd).current) as i32)
            });
            if (*line).depth == 0 as u32 {
                format_add(ft, b"mode_tree_repeat\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    write!(message, "{}", 0 as u32)
                });
                format_add(ft, b"mode_tree_branch\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(b"0")
                });
                format_add(ft, b"mode_tree_parent_last\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(b"0")
                });
            } else {
                format_add(ft, b"mode_tree_repeat\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    write!(message, "{}", (*line).depth - 1)
                });
                format_add(ft, b"mode_tree_branch\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(b"1")
                });
                let item = &*mti;
                let parent_pointer = item.parent;
                let parent_is_last = if parent_pointer.is_null() {
                    false
                } else {
                    let parent = &*parent_pointer;
                    let parent_line_pointer = (*mtd)
                        .line_list
                        .offset(parent.line as isize);
                    let parent_line = &*parent_line_pointer;
                    parent_line.last != 0
                };
                if parent_is_last {
                    format_add(
                        ft,
                        b"mode_tree_parent_last\0".as_ptr() as *const ::core::ffi::c_char,
                        |message| message.bytes(b"1"),
                    );
                } else {
                    format_add(
                        ft,
                        b"mode_tree_parent_last\0".as_ptr() as *const ::core::ffi::c_char,
                        |message| message.bytes(b"0"),
                    );
                }
            }
            if (*mti)
                .children
                .tqh_first
                .is_null()
            {
                format_add(ft, b"mode_tree_has_children\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(b"0")
                });
            } else {
                format_add(ft, b"mode_tree_has_children\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(b"1")
                });
            }
            format_add(ft, b"mode_tree_last\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*line).last)
            });
            format_add(ft, b"mode_tree_expanded\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*mti).expanded)
            });
            format_add(ft, b"mode_tree_flat\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "{}", (*line).flat)
            });
            prefix = format_expand(ft, MODE_TREE_PREFIX_FORMAT.as_ptr());
            prefix_width = format_width(prefix);
            if prefix_width > w {
                prefix_width = w;
            }
            if (*mti).tagged != 0 {
                tag = b"*\0".as_ptr() as *const ::core::ffi::c_char;
            } else {
                tag = b"\0".as_ptr() as *const ::core::ffi::c_char;
            }
            if !(*mti)
                .text
                .is_null()
            {
                separator = b"#[fg=themelightgrey]: #[default]\0".as_ptr() as *const ::core::ffi::c_char;
            } else {
                separator = b"\0".as_ptr() as *const ::core::ffi::c_char;
            }
            xasprintf(
                &raw mut text,
                b"%*s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                (*mti).align
                    * *alignlen
                        .as_mut_ptr()
                        .offset((*line).depth as isize),
                (*mti).name,
                tag,
                separator,
            );
            text_width = format_width(text);
            left = if prefix_width < w { w - prefix_width } else { 0 as u32 };
            if text_width > left {
                text_width = left;
            }
            width = prefix_width + text_width;
            if (*mti).tagged != 0 {
                gc.foreground = Colour::Theme(ThemeColour::Cyan);
                gc0.foreground = Colour::Theme(ThemeColour::Cyan);
            }
            if i != (*mtd).current {
                screen_write_clearendofline(&raw mut ctx, Colour::Default);
                format_draw(
                    &raw mut ctx,
                    &raw const grid_default_cell,
                    prefix_width,
                    prefix,
                    ptr::null_mut(),
                    0 as i32,
                );
                if left != 0 as u32 {
                    screen_write_cursormove(&raw mut ctx, Some(prefix_width), Some(i - (*mtd).offset), false);
                    format_draw(&raw mut ctx, &raw mut gc0, left, text, ptr::null_mut(), 0 as i32);
                    if !(*mti)
                        .text
                        .is_null()
                        && width < w
                    {
                        screen_write_cursormove(&raw mut ctx, Some(width), Some(i - (*mtd).offset), false);
                        format_draw(
                            &raw mut ctx,
                            &raw mut gc0,
                            w - width,
                            (*mti).text,
                            ptr::null_mut(),
                            0 as i32,
                        );
                    }
                }
            } else {
                screen_write_clearendofline(&raw mut ctx, gc.background);
                format_draw(&raw mut ctx, &raw mut gc, prefix_width, prefix, ptr::null_mut(), 1 as i32);
                if left != 0 as u32 {
                    screen_write_cursormove(&raw mut ctx, Some(prefix_width), Some(i - (*mtd).offset), false);
                    format_draw(&raw mut ctx, &raw mut gc, left, text, ptr::null_mut(), 1 as i32);
                    if !(*mti)
                        .text
                        .is_null()
                        && width < w
                    {
                        screen_write_cursormove(&raw mut ctx, Some(width), Some(i - (*mtd).offset), false);
                        format_draw(
                            &raw mut ctx,
                            &raw mut gc,
                            w - width,
                            (*mti).text,
                            ptr::null_mut(),
                            1 as i32,
                        );
                    }
                }
            }
            free(text.cast());
            free(prefix.cast());
            if (*mti).tagged != 0 {
                gc.foreground = dfg;
                gc0.foreground = dfg0;
            }
        }
        i = i + 1;
    }
    format_free(ft);
    if (*mtd).preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF.0 as i32 {
        let screen = &*s;
        let grid = &*screen.grid;
        sy = grid.height;
        // The list can exceed the screen in a tiny pane; preserve C's preview-row subtraction.
        let preview_rows = sy.wrapping_sub(h);
        if sy > 4 && h >= 2 && preview_rows > 4 && w > 4 {
            line = (*mtd)
                .line_list
                .offset((*mtd).current as isize) as *mut mode_tree_line;
            mti = (*line).item;
            if (*mti).draw_as_parent != 0 {
                mti = (*mti).parent;
            }
            screen_write_cursormove(&raw mut ctx, Some(0), Some(h), false);
            screen_write_box(
                &raw mut ctx,
                w,
                preview_rows,
                box_lines::BOX_LINES_DEFAULT,
                &raw mut box_gc,
                ptr::null(),
            );
            if !(*mtd)
                .sort_crit
                .order_seq
                .is_null()
            {
                xasprintf(
                    &raw mut text,
                    b" %s (sort: %s%s)%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*mti).name,
                    sort_order_to_string(
                        (*mtd)
                            .sort_crit
                            .order,
                    ),
                    if (*mtd)
                        .sort_crit
                        .reversed
                        != 0
                    {
                        b", reversed\0".as_ptr() as *const ::core::ffi::c_char
                    } else {
                        b"\0".as_ptr() as *const ::core::ffi::c_char
                    },
                    if (*mtd)
                        .view_name
                        .is_null()
                    {
                        b"\0".as_ptr() as *const ::core::ffi::c_char
                    } else {
                        b" (view: \0".as_ptr() as *const ::core::ffi::c_char
                    },
                    if (*mtd)
                        .view_name
                        .is_null()
                    {
                        b"\0".as_ptr() as *const ::core::ffi::c_char
                    } else {
                        (*mtd).view_name
                    },
                    if (*mtd)
                        .view_name
                        .is_null()
                    {
                        b"\0".as_ptr() as *const ::core::ffi::c_char
                    } else {
                        b")\0".as_ptr() as *const ::core::ffi::c_char
                    },
                );
            } else {
                xasprintf(&raw mut text, b" %s\0".as_ptr() as *const ::core::ffi::c_char, (*mti).name);
            }
            if (w - 2) as usize >= strlen(text) {
                screen_write_cursormove(&raw mut ctx, Some(1), Some(h), false);
                screen_write_puts(&raw mut ctx, &raw mut box_gc, |out| out.c_str(text));
                if (*mtd).no_matches != 0 {
                    n = size_of::<[::core::ffi::c_char; 11]>() - 1 as usize;
                } else {
                    n = size_of::<[::core::ffi::c_char; 7]>() - 1 as usize;
                }
                if !(*mtd)
                    .filter
                    .is_null()
                    && (w - 2) as usize >= strlen(text) + 10 + n + 2
                {
                    screen_write_puts(&raw mut ctx, &raw mut box_gc, |out| out.bytes(b" (filter: "));
                    if (*mtd).no_matches != 0 {
                        screen_write_puts(&raw mut ctx, &raw mut box_gc, |out| out.bytes(b"no matches"));
                    } else {
                        screen_write_puts(&raw mut ctx, &raw mut box_gc, |out| out.bytes(b"active"));
                    }
                    screen_write_puts(&raw mut ctx, &raw mut box_gc, |out| out.bytes(b") "));
                } else {
                    screen_write_puts(&raw mut ctx, &raw mut box_gc, |out| out.bytes(b" "));
                }
            }
            free(text.cast());
            // w > 4 and preview_rows > 4, so both gutters fit.
            box_x = w - 4;
            box_y = preview_rows - 2;
            if box_x != 0 as u32 && box_y != 0 as u32 {
                screen_write_cursormove(&raw mut ctx, Some(2), Some(h + 1), false);
                (*tree_mode(mtd)).draw((*mti).itemdata, &raw mut ctx, box_x, box_y);
            }
        }
    }
    if (*mtd).help != 0 {
        mode_tree_draw_help(mtd, &raw mut ctx);
    }
    if !(*mtd)
        .prompt
        .is_null()
    {
        mode_tree_draw_prompt(mtd, &raw mut ctx);
    } else {
        (*s).mode
            .remove(ScreenMode::CURSOR);
        screen_write_cursormove(&raw mut ctx, Some(0), Some((*mtd).current - (*mtd).offset), false);
    }
    ctx.finish();
}
unsafe extern "C" fn mode_tree_draw_prompt(mut mtd: *mut mode_tree_data, mut ctx: *mut ScreenWriter) {
    let mut s: *mut Screen = &raw mut (*mtd).screen;
    let mut pdd: prompt_draw_data = prompt_draw_data {
        ctx: ptr::null_mut(),
        cursor_x: ptr::null_mut(),
        area_x: 0,
        area_width: 0,
        prompt_line: 0,
    };
    let screen = &*s;
    let grid = &*screen.grid;
    let mut sx: u32 = grid.width;
    let mut sy: u32 = grid.height;
    let mut py: u32 = 0;
    if sx == 0 as u32 || sy == 0 as u32 {
        return;
    }
    if (*mtd).prompt_top != 0 {
        py = 0 as u32;
    } else {
        py = sy - 1;
    }
    pdd.ctx = ctx;
    pdd.cursor_x = &raw mut (*mtd).prompt_cx;
    pdd.area_x = 0 as u32;
    pdd.area_width = sx;
    pdd.prompt_line = py;
    (*s).mode
        .insert(ScreenMode::CURSOR);
    prompt_draw((*mtd).prompt, &raw mut pdd);
    screen_write_cursormove(ctx, Some((*mtd).prompt_cx), Some(py), false);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_clear_prompt(mut mtd: *mut mode_tree_data) {
    let mut prompt: *mut prompt = (*mtd).prompt;
    if !(*mtd)
        .prompt
        .is_null()
    {
        (*mtd).prompt = ptr::null_mut();
        prompt_free(prompt);
        (*mtd)
            .screen
            .mode
            .remove(ScreenMode::CURSOR);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_has_prompt(mut mtd: *mut mode_tree_data) -> i32 {
    return !(*mtd)
        .prompt
        .is_null() as i32;
}
unsafe fn mode_tree_prompt_accept(
    mut item: *mut cmdq_item,
    mtd: *mut mode_tree_data,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c: *mut client = cmdq_get_client(item);
    let mut key = Key::from_char('y');
    if !(*mtd)
        .prompt
        .is_null()
        && !c.is_null()
    {
        mode_tree_key(mtd, c, &raw mut key, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    }
    mode_tree_remove_ref(mtd);
    return Ok(CmdFlow::Normal);
}
unsafe fn mode_tree_prompt_free_callback(mtp: *mut mode_tree_prompt, on_free: Option<Box<dyn FnOnce()>>) {
    let prompt_data = &*mtp;
    let mode_data = &mut *prompt_data.mtd;
    if mode_data.prompt_data == mtp {
        mode_data.prompt_data = ptr::null_mut();
    }
    if let Some(on_free) = on_free {
        on_free();
    }
    mode_tree_remove_ref((*mtp).mtd);
    free(mtp.cast());
}
/// Keeps the mode-tree reference until the prompt cleanup runs.
pub unsafe fn mode_tree_set_prompt(
    mut mtd: *mut mode_tree_data,
    mut c: *mut client,
    mut prompt: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
    mut r#type: prompt_type,
    mut flags: i32,
    mut inputcb: status_prompt_input_cb,
    on_free: Option<Box<dyn FnOnce()>>,
) {
    let mut s: *mut session = ptr::null_mut();
    let mut oo: *mut OptionStore = ptr::null_mut();
    let pane = &*(*mtd).wp;
    let mut pd: prompt_create_data = prompt_create_data {
        core: pane
            .model
            .expect("mode tree pane has no core owner"),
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
    let mut mtp: *mut mode_tree_prompt = ptr::null_mut();
    if !c.is_null()
        && !(*c)
            .session
            .is_null()
    {
        s = (*c).session;
        oo = (*s).options;
    } else {
        s = ptr::null_mut();
        oo = global_s_options;
    }
    mode_tree_clear_prompt(mtd);
    mtp = xcalloc(1 as usize, size_of::<mode_tree_prompt>()) as *mut mode_tree_prompt;
    (*mtp).mtd = mtd;
    (*mtp).c = c;
    (*mtd).references = (*mtd).references + 1;
    (*mtd).prompt_top =
        (options_get_number(oo, b"status-position\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i64) as i32;
    prompt_set_options(&raw mut pd, s);
    pd.prompt = prompt;
    pd.input = input;
    pd.r#type = r#type;
    pd.flags = flags | PROMPT_ISMODE;
    pd.callbacks = Some(PromptCallbacks {
        input: Box::new(move |s, key| inputcb((*mtp).c, s, key)),
        on_free: Some(Box::new(move || mode_tree_prompt_free_callback(mtp, on_free))),
    });
    (*mtd).prompt = prompt_create(&mut pd);
    (*mtd).prompt_data = mtp as *mut mode_tree_prompt;
    mode_tree_draw(mtd);
    let pane = &mut *(*mtd).wp;
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
    if flags & PROMPT_SINGLE != 0 && flags & PROMPT_ACCEPT != 0 && !c.is_null() {
        (*mtd).references = (*mtd).references + 1;
        cmdq_append(
            c,
            cmdq_get_callback1(
                b"mode_tree_prompt_accept\0".as_ptr() as *const ::core::ffi::c_char,
                move |item, io| mode_tree_prompt_accept(item, mtd, io),
            ),
        );
    }
}
unsafe extern "C" fn mode_tree_search_backward(mut mtd: *mut mode_tree_data) -> *mut mode_tree_item {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut last: *mut mode_tree_item = ptr::null_mut();
    let mut prev: *mut mode_tree_item = ptr::null_mut();
    let mut icase: i32 = (*mtd).search_icase;
    if (*mtd)
        .search
        .is_null()
    {
        return ptr::null_mut();
    }
    let line_pointer = (*mtd)
        .line_list
        .offset((*mtd).current as isize);
    let line = &*line_pointer;
    last = line.item;
    mti = last;
    loop {
        prev = *(*((*mti)
            .entry
            .tqe_prev as *mut mode_tree_list))
            .tqh_last as *mut mode_tree_item;
        if !prev.is_null() {
            while !(*prev)
                .children
                .tqh_first
                .is_null()
            {
                prev = *(*((*prev)
                    .children
                    .tqh_last as *mut mode_tree_list))
                    .tqh_last as *mut mode_tree_item;
            }
            mti = prev;
        } else {
            mti = (*mti).parent;
        }
        if mti.is_null() {
            prev = *(*((*mtd)
                .children
                .tqh_last as *mut mode_tree_list))
                .tqh_last as *mut mode_tree_item;
            while !(*prev)
                .children
                .tqh_first
                .is_null()
            {
                prev = *(*((*prev)
                    .children
                    .tqh_last as *mut mode_tree_list))
                    .tqh_last as *mut mode_tree_item;
            }
            mti = prev;
        }
        if mti == last {
            break;
        }
        if let Some(found) = (*tree_mode(mtd)).search((*mti).itemdata, (*mtd).search, icase) {
            if found != 0 {
                return mti;
            }
        } else {
            if icase == 0 && !(strstr((*mti).name, (*mtd).search) as *const ::core::ffi::c_char).is_null() {
                return mti;
            }
            if icase != 0 && !strcasestr((*mti).name, (*mtd).search).is_null() {
                return mti;
            }
        }
    }
    return ptr::null_mut();
}
unsafe extern "C" fn mode_tree_search_forward(mut mtd: *mut mode_tree_data) -> *mut mode_tree_item {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut last: *mut mode_tree_item = ptr::null_mut();
    let mut next: *mut mode_tree_item = ptr::null_mut();
    let mut icase: i32 = (*mtd).search_icase;
    if (*mtd)
        .search
        .is_null()
    {
        return ptr::null_mut();
    }
    let line_pointer = (*mtd)
        .line_list
        .offset((*mtd).current as isize);
    let line = &*line_pointer;
    last = line.item;
    mti = last;
    loop {
        if !(*mti)
            .children
            .tqh_first
            .is_null()
        {
            mti = (*mti)
                .children
                .tqh_first as *mut mode_tree_item;
        } else {
            next = (*mti)
                .entry
                .tqe_next;
            if !next.is_null() {
                mti = next;
            } else {
                loop {
                    mti = (*mti).parent;
                    if mti.is_null() {
                        break;
                    }
                    next = (*mti)
                        .entry
                        .tqe_next;
                    if next.is_null() {
                        continue;
                    }
                    mti = next;
                    break;
                }
            }
        }
        if mti.is_null() {
            mti = (*mtd)
                .children
                .tqh_first as *mut mode_tree_item;
        }
        if mti == last {
            break;
        }
        if let Some(found) = (*tree_mode(mtd)).search((*mti).itemdata, (*mtd).search, icase) {
            if found != 0 {
                return mti;
            }
        } else {
            if icase == 0 && !(strstr((*mti).name, (*mtd).search) as *const ::core::ffi::c_char).is_null() {
                return mti;
            }
            if icase != 0 && !strcasestr((*mti).name, (*mtd).search).is_null() {
                return mti;
            }
        }
    }
    return ptr::null_mut();
}
unsafe extern "C" fn mode_tree_search_set(mut mtd: *mut mode_tree_data) {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut r#loop: *mut mode_tree_item = ptr::null_mut();
    let mut tag: u64 = 0;
    if (*mtd)
        .search_dir
        .0
        == mode_tree_search_dir::MODE_TREE_SEARCH_FORWARD.0
    {
        mti = mode_tree_search_forward(mtd);
    } else {
        mti = mode_tree_search_backward(mtd);
    }
    if mti.is_null() {
        return;
    }
    tag = (*mti).tag;
    r#loop = (*mti).parent;
    while !r#loop.is_null() {
        (*r#loop).expanded = 1 as i32;
        r#loop = (*r#loop).parent;
    }
    mode_tree_build(mtd);
    mode_tree_set_current(mtd, tag);
    mode_tree_draw(mtd);
    let pane = &mut *(*mtd).wp;
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}
unsafe fn mode_tree_search_callback(
    _c: *mut client,
    mtd: *mut mode_tree_data,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    if (*mtd).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    free(
        (*mtd)
            .search
            .cast(),
    );
    if s.is_null() || *s as i32 == '\0' as i32 {
        (*mtd).search = ptr::null_mut();
    } else {
        (*mtd).search = xstrdup(s);
        (*mtd).search_icase = mode_tree_is_lowercase(s);
        mode_tree_search_set(mtd);
    }
    if key.0 == prompt_key_result::PROMPT_KEY_HANDLED.0 {
        return prompt_result::PROMPT_CONTINUE;
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe fn mode_tree_filter_callback(
    _c: *mut client,
    mtd: *mut mode_tree_data,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    if (*mtd).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if !(*mtd)
        .filter
        .is_null()
    {
        free(
            (*mtd)
                .filter
                .cast(),
        );
    }
    if s.is_null() || *s as i32 == '\0' as i32 {
        (*mtd).filter = ptr::null_mut();
    } else {
        (*mtd).filter = xstrdup(s);
    }
    mode_tree_build(mtd);
    mode_tree_draw(mtd);
    let pane = &mut *(*mtd).wp;
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
    if key.0 == prompt_key_result::PROMPT_KEY_HANDLED.0 {
        return prompt_result::PROMPT_CONTINUE;
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn mode_tree_clear_filter(mut mtd: *mut mode_tree_data) {
    free(
        (*mtd)
            .filter
            .cast(),
    );
    (*mtd).filter = ptr::null_mut();
    mode_tree_build(mtd);
    mode_tree_draw(mtd);
    let pane = &mut *(*mtd).wp;
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}
unsafe fn mode_tree_menu_callback(_menu: *mut menu, _idx: u32, key: Key, mtm: *mut mode_tree_menu) {
    let mut mtd: *mut mode_tree_data = (*mtm).data;
    if !((*mtd).dead != 0 || key == Key::NONE) {
        if (*mtm).line < (*mtd).line_size {
            (*mtd).current = (*mtm).line;
            (*tree_mode(mtd)).menu((*mtm).c, key);
        }
    }
    mode_tree_remove_ref(mtd);
    free(mtm.cast());
}
unsafe extern "C" fn mode_tree_display_menu(
    mut mtd: *mut mode_tree_data,
    mut c: *mut client,
    mut x: u32,
    mut y: u32,
    mut outside: i32,
) {
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut menu: *mut menu = ptr::null_mut();
    let mut items: *const menu_item = ptr::null();
    let mut mtm: *mut mode_tree_menu = ptr::null_mut();
    let mut title: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut line: u32 = 0;
    let mut entries = [menu_item {
        name: ptr::null(),
        key: Key::NONE,
        command: ptr::null(),
    }; 5];
    if (*mtd).offset + y > (*mtd).line_size - 1 {
        line = (*mtd).current;
    } else {
        line = (*mtd).offset + y;
    }
    let line_pointer = (*mtd)
        .line_list
        .offset(line as isize);
    let tree_line = &*line_pointer;
    mti = tree_line.item;
    if outside == 0 {
        items = (*mtd).menu;
        xasprintf(&raw mut title, b"#[align=centre]%s\0".as_ptr() as *const ::core::ffi::c_char, (*mti).name);
    } else {
        for (entry, (name, key)) in entries
            .iter_mut()
            .zip(mode_tree_menu_items)
        {
            entry.name = name.as_ptr();
            entry.key = key;
        }
        items = entries.as_ptr();
        title = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    menu = menu_create(title);
    menu_add_items(menu, items, ptr::null_mut(), c, ptr::null_mut());
    free(title.cast());
    mtm = xmalloc(size_of::<mode_tree_menu>()) as *mut mode_tree_menu;
    (*mtm).data = mtd;
    (*mtm).c = c;
    (*mtm).line = line;
    (*mtd).references = (*mtd).references + 1;
    let half = ((*menu).width + 4) / 2;
    if x >= half {
        x -= half;
    } else {
        x = 0 as u32;
    }
    // Pane offsets are signed. C adds them as `u32`, which wraps; a negative
    // offset larger than the origin is clamped to 0 (the menu cannot sit left of
    // the pane origin in a way a wrapped coordinate would draw).
    let pane = &*(*mtd).wp;
    x = add_pane_offset(x, pane.xoff);
    y = add_pane_offset(y, pane.yoff);
    if menu_display(
        menu,
        0 as i32,
        0 as i32,
        ptr::null_mut(),
        x,
        y,
        c,
        box_lines::BOX_LINES_DEFAULT,
        ptr::null(),
        ptr::null(),
        ptr::null(),
        ptr::null_mut(),
        Some(Box::new(move |menu, index, key| mode_tree_menu_callback(menu, index, key, mtm))),
    ) != 0 as i32
    {
        mode_tree_remove_ref(mtd);
        free(mtm.cast());
        menu_free(menu);
    }
}
unsafe extern "C" fn mode_tree_draw_help_line(
    mut ctx: *mut ScreenWriter,
    mut gc: *const Cell,
    mut ft: *mut format_tree,
    mut line: *const ::core::ffi::c_char,
    mut item: *const ::core::ffi::c_char,
    mut x: u32,
    mut y: u32,
    mut w: u32,
) {
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut replaced: *mut ::core::ffi::c_char = ptr::null_mut();
    replaced = cmd_template_replace(line, item, 1 as i32);
    expanded = format_expand(ft, replaced);
    free(replaced.cast());
    screen_write_cursormove(ctx, Some(x), Some(y), false);
    screen_write_clearcharacter(ctx, w, (*gc).background);
    screen_write_cursormove(ctx, Some(x), Some(y), false);
    format_draw(ctx, gc, w, expanded, ptr::null_mut(), 0 as i32);
    free(expanded.cast());
}
unsafe extern "C" fn mode_tree_draw_help(mut mtd: *mut mode_tree_data, mut ctx: *mut ScreenWriter) {
    let mut s: *mut Screen = &raw mut (*mtd).screen;
    let pane = &*(*mtd).wp;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let mut oo: *mut OptionStore = window.options;
    let mut box_gc: Cell = Cell::default();
    let mut gc: Cell = Cell::default();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut line: *mut *const ::core::ffi::c_char = ptr::null_mut();
    let mut lines: *mut *const ::core::ffi::c_char = ptr::null_mut();
    let mut item: *const ::core::ffi::c_char = b"item\0".as_ptr() as *const ::core::ffi::c_char;
    let screen = &*s;
    let grid = &*screen.grid;
    let mut sx: u32 = grid.width;
    let mut sy: u32 = grid.height;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut w: u32 = 0;
    let mut h: u32 = 0 as u32;
    let mut box_w: u32 = 0;
    let mut box_h: u32 = 0;
    if let Some(help_lines) = (*tree_mode(mtd)).help(&raw mut w, &raw mut item) {
        lines = help_lines;
        if w < MODE_TREE_HELP_DEFAULT_WIDTH as u32 {
            w = MODE_TREE_HELP_DEFAULT_WIDTH as u32;
        }
    } else {
        w = MODE_TREE_HELP_DEFAULT_WIDTH as u32;
    }
    h = mode_tree_help_start.len() as u32;
    line = lines;
    while !line.is_null() && !(*line).is_null() {
        h = h + 1;
        line = line.offset(1);
    }
    h += 1;
    box_w = w + 2;
    box_h = h + 2;
    if sx < box_w || sy < box_h {
        return;
    }
    x = (sx - box_w) / 2;
    y = (sy - box_h) / 2;
    memcpy((&raw mut box_gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
    style_apply(
        &raw mut box_gc,
        oo,
        b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    memcpy((&raw mut gc).cast(), (&raw const grid_default_cell).cast(), size_of::<Cell>());
    ft = format_create_defaults(
        pane.model
            .expect("mode tree pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        (*mtd).wp,
    );
    screen_write_cursormove(ctx, Some(x), Some(y), false);
    screen_write_box(ctx, box_w, box_h, box_lines::BOX_LINES_DEFAULT, &raw mut box_gc, ptr::null());
    y = y + 1;
    x = x + 1;
    for help_line in mode_tree_help_start {
        mode_tree_draw_help_line(ctx, &raw mut gc, ft, help_line.as_ptr(), item, x, y, w);
        y = y + 1;
    }
    line = lines;
    while !line.is_null() && !(*line).is_null() {
        mode_tree_draw_help_line(ctx, &raw mut gc, ft, *line, item, x, y, w);
        line = line.offset(1);
        y = y + 1;
    }
    mode_tree_draw_help_line(ctx, &raw mut gc, ft, mode_tree_help_end.as_ptr(), item, x, y, w);
    format_free(ft);
}
unsafe extern "C" fn mode_tree_display_help(mut mtd: *mut mode_tree_data) {
    (*mtd).help = 1 as i32;
    mode_tree_draw(mtd);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_key(
    mut mtd: *mut mode_tree_data,
    mut c: *mut client,
    mut key: *mut Key,
    mut m: *mut MouseEvent,
    mut xp: *mut u32,
    mut yp: *mut u32,
) -> i32 {
    let mut line: *mut mode_tree_line = ptr::null_mut();
    let mut current: *mut mode_tree_item = ptr::null_mut();
    let mut parent: *mut mode_tree_item = ptr::null_mut();
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut i: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut py: u32 = 0;
    let mut sx: u32 = 0;
    let mut choice: i32 = 0;
    let mut preview: i32 = 0;
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut redraw: i32 = 0;
    let mut prompt: *mut prompt = ptr::null_mut();
    let mut mtp: *mut mode_tree_prompt = ptr::null_mut();
    if (*mtd).line_size == 0 as u32 {
        *key = Key::NONE;
        return 1 as i32;
    }
    if !(*mtd)
        .prompt
        .is_null()
    {
        redraw = 0 as i32;
        prompt = (*mtd).prompt;
        mtp = (*mtd).prompt_data as *mut mode_tree_prompt;
        if !mtp.is_null() {
            (*mtp).c = c;
        }
        if (*key).is_mouse() {
            if m.is_null()
                || (*m).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
                || (*m).button & MOUSE_MASK_DRAG as u32 != 0
                || (*m).button & MOUSE_MASK_BUTTONS as u32 == 3 as u32
                || cmd_mouse_at((*mtd).wp, m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32
            {
                result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
            } else {
                let screen = &(*mtd).screen;
                let grid = &*screen.grid;
                sx = grid.width;
                if (*mtd).prompt_top != 0 {
                    py = 0 as u32;
                } else {
                    py = grid.height - 1;
                }
                if y == py {
                    result = prompt_mouse(prompt, x, 0 as u32, sx, &raw mut redraw);
                } else {
                    result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
                }
            }
        } else {
            result = prompt_key(prompt, *key, &raw mut redraw);
        }
        if (*mtd).prompt_data == mtp && !mtp.is_null() {
            (*mtp).c = ptr::null_mut();
        }
        if ptr::addr_eq((*mtd).prompt, prompt)
            && (result.0 == prompt_key_result::PROMPT_KEY_CLOSE.0 || prompt_closed(prompt) != 0)
        {
            mode_tree_clear_prompt(mtd);
        }
        if redraw != 0 || !ptr::addr_eq((*mtd).prompt, prompt) {
            mode_tree_draw(mtd);
            let pane = &mut *(*mtd).wp;
            pane.flags
                .insert(crate::mux::window::PaneFlags::REDRAW);
        }
        if result.0 != prompt_key_result::PROMPT_KEY_NOT_HANDLED.0 {
            *key = Key::NONE;
            return 0 as i32;
        }
    }
    if (*mtd).help != 0 {
        if (*key).is_mouse() {
            *key = Key::NONE;
            return 0 as i32;
        }
        if *key == Key::FOCUS_IN || *key == Key::FOCUS_OUT {
            *key = Key::NONE;
            return 0 as i32;
        }
        (*mtd).help = 0 as i32;
        mode_tree_draw(mtd);
        *key = Key::NONE;
        return 0 as i32;
    }
    if (*key).is_mouse() && !m.is_null() {
        if cmd_mouse_at((*mtd).wp, m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32 {
            *key = Key::NONE;
            return 0 as i32;
        }
        if !xp.is_null() {
            *xp = x;
        }
        if !yp.is_null() {
            *yp = y;
        }
        if x > (*mtd).width || y > (*mtd).height {
            preview = (*mtd).preview;
            if *key == Key::MOUSEDOWN3_PANE {
                mode_tree_display_menu(mtd, c, x, y, 1 as i32);
            }
            if preview == mode_tree_preview::MODE_TREE_PREVIEW_OFF.0 as i32 {
                *key = Key::NONE;
            }
            return 0 as i32;
        }
        if (*mtd).offset + y < (*mtd).line_size {
            if *key == Key::MOUSEDOWN1_PANE || *key == Key::MOUSEDOWN3_PANE || *key == Key::DOUBLECLICK1_PANE {
                (*mtd).current = (*mtd).offset + y;
            }
            if *key == Key::DOUBLECLICK1_PANE {
                *key = Key::from_char('\r');
            } else {
                if *key == Key::MOUSEDOWN3_PANE {
                    mode_tree_display_menu(mtd, c, x, y, 0 as i32);
                }
                *key = Key::NONE;
            }
        } else {
            if *key == Key::MOUSEDOWN3_PANE {
                mode_tree_display_menu(mtd, c, x, y, 0 as i32);
            }
            *key = Key::NONE;
        }
        return 0 as i32;
    }
    line = (*mtd)
        .line_list
        .offset((*mtd).current as isize) as *mut mode_tree_line;
    current = (*line).item;
    choice = -1 as i32;
    i = 0 as u32;
    while i < (*mtd).line_size {
        let line_pointer = (*mtd)
            .line_list
            .offset(i as isize);
        let tree_line = &*line_pointer;
        let item = &*tree_line.item;
        if *key == item.key {
            choice = i as i32;
            break;
        } else {
            i = i + 1;
        }
    }
    if choice != -1 as i32 {
        if choice as u32 > (*mtd).line_size - 1 {
            *key = Key::NONE;
            return 0 as i32;
        }
        (*mtd).current = choice as u32;
        *key = Key::from_char('\r');
        return 0 as i32;
    }
    match u64::from(*key) {
        113 | 27 | 35184372088923 | 35184372088935 => return 1 as i32,
        8589934600 | 35184372088936 => {
            mode_tree_display_help(mtd);
        }
        8589934619 | 107 | 38654705664 | 35184372088944 => {
            mode_tree_up(mtd, 1 as i32);
        }
        8589934620 | 106 | 34359738368 | 35184372088942 => {
            mode_tree_down(mtd, 1 as i32);
        }
        70377334112283 | 75 => {
            mode_tree_swap(mtd, -1 as i32);
        }
        70377334112284 | 74 => {
            mode_tree_swap(mtd, 1 as i32);
        }
        8589934617 | 35184372088930 => {
            i = 0 as u32;
            while i < (*mtd).height {
                if (*mtd).current == 0 as u32 {
                    break;
                }
                mode_tree_up(mtd, 1 as i32);
                i = i + 1;
            }
        }
        8589934616 | 35184372088934 => {
            i = 0 as u32;
            while i < (*mtd).height {
                if (*mtd).current == (*mtd).line_size - 1 {
                    break;
                }
                mode_tree_down(mtd, 1 as i32);
                i = i + 1;
            }
        }
        103 | 8589934614 => {
            (*mtd).current = 0 as u32;
            (*mtd).offset = 0 as u32;
        }
        71 | 8589934615 => {
            if (*mtd).line_size == 0 as u32 {
                return 0 as i32;
            }
            (*mtd).current = (*mtd).line_size - 1;
            (*mtd).offset = offset_if_past_window((*mtd).current, (*mtd).height).unwrap_or(0);
        }
        116 => {
            if (*current).no_tag == 0 {
                if (*current).tagged == 0 {
                    parent = (*current).parent;
                    while !parent.is_null() {
                        (*parent).tagged = 0 as i32;
                        parent = (*parent).parent;
                    }
                    mode_tree_clear_tagged(&raw mut (*current).children);
                    (*current).tagged = 1 as i32;
                } else {
                    (*current).tagged = 0 as i32;
                }
                if !m.is_null() {
                    mode_tree_down(mtd, 0 as i32);
                }
            }
        }
        84 => {
            i = 0 as u32;
            while i < (*mtd).line_size {
                let line_pointer = (*mtd)
                    .line_list
                    .offset(i as isize);
                let tree_line = &*line_pointer;
                let item = &mut *tree_line.item;
                item.tagged = 0 as i32;
                i = i + 1;
            }
        }
        35184372088948 => {
            i = 0 as u32;
            while i < (*mtd).line_size {
                let line_pointer = (*mtd)
                    .line_list
                    .offset(i as isize);
                let tree_line = &*line_pointer;
                let item = &mut *tree_line.item;
                let should_tag = if item
                    .parent
                    .is_null()
                {
                    item.no_tag == 0
                } else {
                    let parent = &*item.parent;
                    parent.no_tag != 0
                };
                item.tagged = should_tag as i32;
                i = i + 1;
            }
        }
        79 => {
            sort_next_order(&raw mut (*mtd).sort_crit);
            mode_tree_build(mtd);
        }
        114 => {
            (*mtd)
                .sort_crit
                .reversed = ((*mtd)
                .sort_crit
                .reversed
                == 0) as i32;
            mode_tree_build(mtd);
        }
        8589934621 | 104 | 45 => {
            if (*line).flat != 0 || (*current).expanded == 0 {
                current = (*current).parent;
            }
            if current.is_null() {
                mode_tree_up(mtd, 0 as i32);
            } else {
                (*current).expanded = 0 as i32;
                (*mtd).current = (*current).line;
                mode_tree_build(mtd);
            }
        }
        8589934622 | 108 | 43 => {
            if (*line).flat != 0 || (*current).expanded != 0 {
                mode_tree_down(mtd, 0 as i32);
            } else if (*line).flat == 0 {
                (*current).expanded = 1 as i32;
                mode_tree_build(mtd);
            }
        }
        17592186044461 => {
            mti = (*mtd)
                .children
                .tqh_first as *mut mode_tree_item;
            while !mti.is_null() {
                (*mti).expanded = 0 as i32;
                mti = (*mti)
                    .entry
                    .tqe_next;
            }
            mode_tree_build(mtd);
        }
        17592186044459 => {
            mti = (*mtd)
                .children
                .tqh_first as *mut mode_tree_item;
            while !mti.is_null() {
                (*mti).expanded = 1 as i32;
                mti = (*mti)
                    .entry
                    .tqe_next;
            }
            mode_tree_build(mtd);
        }
        63 | 47 | 35184372088947 => {
            (*mtd).search_dir = mode_tree_search_dir::MODE_TREE_SEARCH_FORWARD;
            mode_tree_set_prompt(
                mtd,
                c,
                b"(search) \0".as_ptr() as *const ::core::ffi::c_char,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                prompt_type::PROMPT_TYPE_SEARCH,
                PROMPT_NOFORMAT,
                Box::new(move |c, s, key| mode_tree_search_callback(c, mtd, s, key)),
                None,
            );
        }
        110 => {
            (*mtd).search_dir = mode_tree_search_dir::MODE_TREE_SEARCH_FORWARD;
            mode_tree_search_set(mtd);
        }
        78 => {
            (*mtd).search_dir = mode_tree_search_dir::MODE_TREE_SEARCH_BACKWARD;
            mode_tree_search_set(mtd);
        }
        102 => {
            mode_tree_set_prompt(
                mtd,
                c,
                b"(filter) \0".as_ptr() as *const ::core::ffi::c_char,
                (*mtd).filter,
                prompt_type::PROMPT_TYPE_SEARCH,
                PROMPT_NOFORMAT,
                Box::new(move |c, s, key| mode_tree_filter_callback(c, mtd, s, key)),
                None,
            );
        }
        99 => {
            mode_tree_clear_prompt(mtd);
            mode_tree_clear_filter(mtd);
        }
        118 => {
            match (*mtd).preview {
                0 => {
                    (*mtd).preview = mode_tree_preview::MODE_TREE_PREVIEW_BIG.0 as i32;
                }
                1 => {
                    (*mtd).preview = mode_tree_preview::MODE_TREE_PREVIEW_OFF.0 as i32;
                }
                2 => {
                    (*mtd).preview = mode_tree_preview::MODE_TREE_PREVIEW_NORMAL.0 as i32;
                }
                _ => {}
            }
            mode_tree_build(mtd);
            if (*mtd).preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF.0 as i32 {
                mode_tree_check_selected(mtd);
            }
        }
        _ => {}
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mode_tree_run_command(
    mut c: *mut client,
    mut fs: *const cmd_find_state,
    mut template: *const ::core::ffi::c_char,
    mut name: *const ::core::ffi::c_char,
) {
    let mut state: *mut cmdq_state = ptr::null_mut();
    let mut command: *mut ::core::ffi::c_char = ptr::null_mut();
    command = cmd_template_replace(template, name, 1 as i32);
    if !command.is_null() && *command as i32 != '\0' as i32 {
        state = cmdq_new_state(fs, ptr::null_mut(), QueueStateFlags::empty());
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
    free(command.cast());
}

#[cfg(test)]
mod tests {
    use super::{add_pane_offset, down_past_window, offset_if_past_window};

    #[test]
    fn zero_height_does_not_scroll_the_current_line() {
        // C's `height - 1` wraps, so the comparison never fires.
        assert_eq!(offset_if_past_window(3, 0), None);
        assert_eq!(offset_if_past_window(0, 5), None);
        assert_eq!(offset_if_past_window(5, 5), Some(1));
    }

    #[test]
    fn zero_height_down_does_not_scroll_from_the_top() {
        assert!(!down_past_window(1, 0, 0));
        assert!(down_past_window(2, 1, 0));
        assert!(down_past_window(5, 0, 4));
    }

    #[test]
    fn negative_pane_offset_does_not_wrap() {
        assert_eq!(add_pane_offset(5, -2), 3);
        assert_eq!(add_pane_offset(1, -4), 0);
        assert_eq!(add_pane_offset(3, 2), 5);
    }
}

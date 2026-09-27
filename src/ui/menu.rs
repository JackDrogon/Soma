use crate::app::core::CoreHandle;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_fn::{server_redraw_window, server_redraw_window_menu};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_from_window};
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_append, cmdq_free_state, cmdq_get_error, cmdq_get_event, cmdq_new_state,
};
pub use crate::command::cmd_queue::{cmdq_item, cmdq_state};
use crate::config::options::{OptionStore, options_get_number};
use crate::format::draw::{format_trim_right, format_width};
pub use crate::format::format_tree;
use crate::format::{format_create_from_state, format_free, format_single, format_single_from_state};
pub use crate::mux::window::window;
use crate::mux::window::window_update_focus;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{ScreenMode, screen_free, screen_init};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_box, screen_write_clearscreen, screen_write_menu};
use crate::terminal::style::{Style, style_apply, style_parse};
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::screen_redraw::redraw_invalidate_scene;
use core::ffi::CStr;
use std::ptr;

pub use crate::config::key_string::Key;
use crate::config::key_string::key_to_cstring;
use crate::platform::libc_bindings::{free, memcpy, strlen};
use crate::platform::xmalloc::{xasprintf, xstrdup};
use std::ffi::CString;

pub struct menu_data {
    pub(crate) core: CoreHandle,
    pub w: *mut window,
    pub flags: i32,
    pub style: *mut ::core::ffi::c_char,
    pub border_style: *mut ::core::ffi::c_char,
    pub selected_style: *mut ::core::ffi::c_char,
    pub style_gc: Cell,
    pub border_style_gc: Cell,
    pub selected_style_gc: Cell,
    pub border_lines: box_lines,
    pub fs: cmd_find_state,
    pub key: Key,
    pub m: MouseEvent,
    pub s: Screen,
    pub px: u32,
    pub py: u32,
    pub menu: *mut menu,
    pub choice: i32,
    pub cb: Option<Box<dyn FnOnce(*mut menu, u32, Key)>>,
}
pub struct menu {
    pub title: *const ::core::ffi::c_char,
    pub items: *mut menu_item,
    pub count: u32,
    pub width: u32,
    _title_owner: CString,
    item_storage: Vec<menu_item>,
    strings: Vec<CString>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct menu_item {
    pub name: *const ::core::ffi::c_char,
    pub key: Key,
    pub command: *const ::core::ffi::c_char,
}
impl menu {
    fn push(&mut self, item: menu_item) {
        self.item_storage
            .push(item);
        self.items = self
            .item_storage
            .as_mut_ptr();
        self.count = self
            .item_storage
            .len() as u32;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct box_lines(pub i32);
impl box_lines {
    pub const BOX_LINES_DEFAULT: Self = Self(-1);
    pub const BOX_LINES_SINGLE: Self = Self(0);
    pub const BOX_LINES_DOUBLE: Self = Self(1);
    pub const BOX_LINES_HEAVY: Self = Self(2);
    pub const BOX_LINES_SIMPLE: Self = Self(3);
    pub const BOX_LINES_ROUNDED: Self = Self(4);
    pub const BOX_LINES_PADDED: Self = Self(5);
    pub const BOX_LINES_NONE: Self = Self(6);
}

pub use crate::platform::libc_bindings::UINT_MAX;
pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_WHEEL_UP: i32 = 64;
pub const MOUSE_WHEEL_DOWN: i32 = 65;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const MENU_NOMOUSE: i32 = 1;
pub const MENU_TAB: i32 = 2;
pub const MENU_STAYOPEN: i32 = 4;
fn menu_clip_position(position: u32, size: u32, container: u32) -> u32 {
    if size >= container {
        return 0;
    }
    position.min(container - size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_add_items(
    menu: *mut menu,
    items: *const menu_item,
    qitem: *mut cmdq_item,
    c: *mut client,
    fs: *const cmd_find_state,
) {
    let mut current = items;
    while !(*current)
        .name
        .is_null()
    {
        menu_add_item(menu, current, qitem, c, fs);
        current = current.add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_add_item(
    mut menu: *mut menu,
    mut item: *const menu_item,
    mut qitem: *mut cmdq_item,
    mut c: *mut client,
    mut fs: *const cmd_find_state,
) {
    // Owns the key name `key` points into until the item name is built.
    let key_name: CString;
    let mut key: *const ::core::ffi::c_char = ptr::null();
    let mut suffix: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let line = if item.is_null() {
        true
    } else {
        let item = &*item;
        item.name
            .is_null()
            || *item.name == 0
    };
    if line
        && (*menu)
            .item_storage
            .is_empty()
    {
        return;
    }
    if line
        && (*menu)
            .item_storage
            .last()
            .is_some_and(|last| {
                last.name
                    .is_null()
            })
    {
        return;
    }
    if line {
        (*menu).push(menu_item {
            name: ptr::null(),
            key: Key::default(),
            command: ptr::null(),
        });
        return;
    }
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    let expand = |text| {
        // SAFETY: a caller's target outlives the item it adds.
        let expanded = match fs.as_ref() {
            Some(target) => format_single_from_state(core, qitem, text, c, target),
            None => format_single(core, qitem, text, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()),
        };
        let owned = CStr::from_ptr(expanded).to_owned();
        free(expanded as *mut ::core::ffi::c_void);
        owned
    };
    let expanded_name = expand((*item).name);
    if expanded_name.is_empty() {
        return;
    }
    // C's unsigned subtraction made a client narrower than four columns leave
    // the label untrimmed; there is no drawable label area to constrain here.
    let mut max_width = (*c)
        .tty
        .width
        .wrapping_sub(4);
    let slen = expanded_name
        .as_bytes()
        .len();
    if expanded_name
        .as_bytes()
        .first()
        != Some(&b'-')
        && (*item).key != Key::UNKNOWN
        && (*item).key != Key::NONE
    {
        key_name = key_to_cstring((*item).key, false);
        key = key_name.as_ptr();
        let keylen = strlen(key) + 3;
        if keylen <= (max_width / 4) as usize {
            max_width -= keylen as u32;
        } else if keylen >= max_width as usize || slen >= max_width as usize - keylen {
            key = ptr::null();
        }
    }
    if slen > max_width as usize {
        // At exactly four client columns C's zero width became UINT_MAX,
        // leaving the item intact before appending the truncation marker.
        max_width = max_width.wrapping_sub(1);
        suffix = b">\0".as_ptr() as *const ::core::ffi::c_char;
    }
    let trimmed = format_trim_right(expanded_name.as_ptr(), max_width);
    if !key.is_null() {
        xasprintf(
            &raw mut name,
            b"%s%s#[default] #[align=right](%s)\0".as_ptr() as *const ::core::ffi::c_char,
            trimmed,
            suffix,
            key,
        );
    } else {
        xasprintf(&raw mut name, b"%s%s\0".as_ptr() as *const ::core::ffi::c_char, trimmed, suffix);
    }
    free(trimmed as *mut ::core::ffi::c_void);
    let owned_name = CStr::from_ptr(name).to_owned();
    free(name as *mut ::core::ffi::c_void);
    let owned_command = if (*item)
        .command
        .is_null()
    {
        None
    } else {
        Some(expand((*item).command))
    };
    let mut width = format_width(owned_name.as_ptr());
    if owned_name
        .as_bytes()
        .first()
        == Some(&b'-')
    {
        width -= 1;
    }
    if width > (*menu).width {
        (*menu).width = width;
    }
    let command_ptr = owned_command
        .as_ref()
        .map_or(ptr::null(), |command| command.as_ptr());
    let name_ptr = owned_name.as_ptr();
    (*menu)
        .strings
        .push(owned_name);
    if let Some(command) = owned_command {
        (*menu)
            .strings
            .push(command);
    }
    (*menu).push(menu_item {
        name: name_ptr,
        key: (*item).key,
        command: command_ptr,
    });
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_create(mut title: *const ::core::ffi::c_char) -> *mut menu {
    let title_owner = CStr::from_ptr(title).to_owned();
    Box::into_raw(Box::new(menu {
        title: title_owner.as_ptr(),
        items: ptr::null_mut(),
        count: 0,
        width: format_width(title),
        _title_owner: title_owner,
        item_storage: Vec::new(),
        strings: Vec::new(),
    }))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_free(mut menu: *mut menu) {
    if !menu.is_null() {
        drop(Box::from_raw(menu));
    }
}
unsafe fn menu_reapply_styles(data: &mut menu_data) {
    let window = &*data.w;
    let mut o: *mut OptionStore = window.options;
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut sytmp: Style = Style::default();
    ft = format_create_from_state(data.core, ptr::null_mut(), ptr::null_mut(), &data.fs);
    memcpy(
        &raw mut data.style_gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(&raw mut data.style_gc, o, b"menu-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    if !data
        .style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if style_parse(&mut sytmp, data.style_gc, CStr::from_ptr(data.style).to_bytes()).is_ok() {
            data.style_gc
                .foreground = sytmp
                .cell
                .foreground;
            data.style_gc
                .background = sytmp
                .cell
                .background;
        }
    }
    memcpy(
        &raw mut data.selected_style_gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(
        &raw mut data.selected_style_gc,
        o,
        b"menu-selected-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    if !data
        .selected_style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if style_parse(&mut sytmp, data.selected_style_gc, CStr::from_ptr(data.selected_style).to_bytes())
            .is_ok()
        {
            data.selected_style_gc
                .foreground = sytmp
                .cell
                .foreground;
            data.selected_style_gc
                .background = sytmp
                .cell
                .background;
        }
    }
    memcpy(
        &raw mut data.border_style_gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(
        &raw mut data.border_style_gc,
        o,
        b"menu-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    if !data
        .border_style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if style_parse(&mut sytmp, data.border_style_gc, CStr::from_ptr(data.border_style).to_bytes()).is_ok() {
            data.border_style_gc
                .foreground = sytmp
                .cell
                .foreground;
            data.border_style_gc
                .background = sytmp
                .cell
                .background;
        }
    }
    format_free(ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_update(mut md: *mut menu_data) {
    let mut s: *mut Screen = &raw mut (*md).s;
    let mut menu: *mut menu = (*md).menu;
    let mut ctx = ScreenWriter::default();
    menu_reapply_styles(&mut *md);
    ctx = ScreenWriter::start(s);
    screen_write_clearscreen(&raw mut ctx, Colour::Default);
    if (*md)
        .border_lines
        .0
        != box_lines::BOX_LINES_NONE.0
    {
        screen_write_box(
            &raw mut ctx,
            (*menu).width + 4,
            (*menu).count + 2,
            (*md).border_lines,
            &raw mut (*md).border_style_gc,
            (*menu).title,
        );
    }
    screen_write_menu(
        &raw mut ctx,
        menu,
        (*md).choice,
        (*md).border_lines,
        &raw mut (*md).style_gc,
        &raw mut (*md).border_style_gc,
        &raw mut (*md).selected_style_gc,
    );
    ctx.finish();
}
unsafe fn menu_free_data(md: *mut menu_data) {
    if md.is_null() {
        return;
    }
    if let Some(callback) = (*md)
        .cb
        .take()
    {
        callback((*md).menu, UINT_MAX, Key::NONE);
    }
    screen_free(&raw mut (*md).s);
    menu_free((*md).menu);
    free((*md).style as *mut ::core::ffi::c_void);
    free((*md).selected_style as *mut ::core::ffi::c_void);
    free((*md).border_style as *mut ::core::ffi::c_void);
    drop(Box::from_raw(md));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_close(mut w: *mut window) {
    if (*w)
        .menu
        .is_null()
    {
        return;
    }
    menu_free_data((*w).menu);
    (*w).menu = ptr::null_mut();
    redraw_invalidate_scene(w);
    window_update_focus(w);
    server_redraw_window(w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_destroy(mut w: *mut window) {
    menu_free_data((*w).menu);
    (*w).menu = ptr::null_mut();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_get_cursor(mut md: *mut menu_data, mut cx: *mut u32, mut cy: *mut u32) {
    *cx = (*md).px + 2;
    if (*md).choice == -1 {
        *cy = (*md).py;
    } else {
        *cy = (*md).py + 1 + (*md).choice as u32;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_screen(mut md: *mut menu_data) -> *mut Screen {
    return &raw mut (*md).s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_width(mut md: *mut menu_data) -> u32 {
    let data = &*md;
    let menu = &*data.menu;
    return menu.width + 4;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_height(mut md: *mut menu_data) -> u32 {
    let data = &*md;
    let menu = &*data.menu;
    return menu.count + 2;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_x(mut md: *mut menu_data) -> u32 {
    return (*md).px;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_y(mut md: *mut menu_data) -> u32 {
    return (*md).py;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_key(mut c: *mut client, mut md: *mut menu_data, mut event: *mut key_event) -> i32 {
    let mut menu: *mut menu = (*md).menu;
    let menu_state = &*menu;
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    let mut i: u32 = 0;
    let mut n: i32 = menu_state.count as i32;
    let mut old: i32 = (*md).choice;
    let mut r#move: i32 = 0;
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut item: *const menu_item = ptr::null();
    let mut saved_event: key_event = key_event {
        client: ptr::null_mut(),
        key: Key::default(),
        m: MouseEvent::default(),
        buf: ptr::null_mut(),
        len: 0,
    };
    let mut state: *mut cmdq_state = ptr::null_mut();
    let mut key = Key::default();
    '_chosen: {
        if (*event)
            .key
            .is_mouse()
        {
            r#move = ((*m).button & MOUSE_MASK_DRAG as u32 != 0 && (*m).button & MOUSE_MASK_BUTTONS as u32 == 3)
                as i32;
            if (*md).flags & MENU_NOMOUSE != 0 {
                if (*m).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32 {
                    return 1;
                }
                return 0;
            }
            if (*m).x < (*md).px
                || u64::from((*m).x) > u64::from((*md).px) + u64::from(menu_state.width) + 4
                || u64::from((*m).y) < u64::from((*md).py) + 1
                || u64::from((*m).y) > u64::from((*md).py) + u64::from(menu_state.count)
            {
                if !(*md).flags & MENU_STAYOPEN != 0 {
                    if r#move == 0 && (*m).button & MOUSE_MASK_BUTTONS as u32 == 3 {
                        return 1;
                    }
                } else if !((*m).button & MOUSE_MASK_BUTTONS as u32 == 3)
                    && !((*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_UP as u32
                        || (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_DOWN as u32)
                    && (*m).button & MOUSE_MASK_DRAG as u32 == 0
                {
                    return 1;
                }
                if (*md).choice != -1 {
                    (*md).choice = -1;
                    server_redraw_window_menu((*md).w);
                }
                return 0;
            }
            if !(*md).flags & MENU_STAYOPEN != 0 {
                if r#move == 0 && (*m).button & MOUSE_MASK_BUTTONS as u32 == 3 {
                    break '_chosen;
                }
            } else if !((*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_UP as u32
                || (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_DOWN as u32)
                && (*m).button & MOUSE_MASK_DRAG as u32 == 0
            {
                break '_chosen;
            }
            (*md).choice = ((*m).y - (*md).py - 1) as i32;
            if (*md).choice != old {
                server_redraw_window_menu((*md).w);
            }
            return 0;
        } else {
            i = 0;
            while i < menu_state.count {
                let item = &*menu_state
                    .items
                    .offset(i as isize);
                name = item.name;
                if !(name.is_null() || *name == b'-' as i8) {
                    key = (*event)
                        .key
                        .without_flags();
                    if key
                        == item
                            .key
                            .without_flags()
                    {
                        (*md).choice = i as i32;
                        break '_chosen;
                    }
                }
                i += 1;
            }
            's_491: {
                match u64::from(
                    (*event)
                        .key
                        .without_flags(),
                ) {
                    8589934618 | 8589934619 | 107 => {
                        if old == -1 {
                            old = 0;
                        }
                        loop {
                            if (*md).choice == -1 || (*md).choice == 0 {
                                (*md).choice = n - 1;
                            } else {
                                (*md).choice -= 1;
                            }
                            let item = &*menu_state
                                .items
                                .offset((*md).choice as isize);
                            name = item.name;
                            if !((name.is_null() || *name == b'-' as i8) && (*md).choice != old) {
                                break;
                            }
                        }
                        server_redraw_window_menu((*md).w);
                        return 0;
                    }
                    8589934599 => {
                        if !(*md).flags & MENU_TAB != 0 {
                            break 's_491;
                        } else {
                            return 1;
                        }
                    }
                    9 => {
                        if !(*md).flags & MENU_TAB != 0 {
                            break 's_491;
                        } else if (*md).choice == n - 1 {
                            return 1;
                        }
                    }
                    8589934620 | 106 => {}
                    8589934617 | 35184372088930 => {
                        if (*md).choice < 6 {
                            (*md).choice = 0;
                        } else {
                            i = 5;
                            while i > 0 {
                                (*md).choice -= 1;
                                let item = &*menu_state
                                    .items
                                    .offset((*md).choice as isize);
                                name = item.name;
                                if (*md).choice != 0 && (!name.is_null() && *name != b'-' as i8) {
                                    i -= 1;
                                } else if (*md).choice == 0 {
                                    break;
                                }
                            }
                        }
                        server_redraw_window_menu((*md).w);
                        break 's_491;
                    }
                    8589934616 => {
                        if (*md).choice > n - 6 {
                            (*md).choice = n - 1;
                            let item = &*menu_state
                                .items
                                .offset((*md).choice as isize);
                            name = item.name;
                        } else {
                            i = 5;
                            while i > 0 {
                                (*md).choice += 1;
                                let item = &*menu_state
                                    .items
                                    .offset((*md).choice as isize);
                                name = item.name;
                                if (*md).choice != n - 1 && (!name.is_null() && *name != b'-' as i8) {
                                    i -= 1;
                                } else if (*md).choice == n - 1 {
                                    break;
                                }
                            }
                        }
                        while (name.is_null() || *name == b'-' as i8) && (*md).choice != 0 {
                            (*md).choice -= 1;
                            let item = &*menu_state
                                .items
                                .offset((*md).choice as isize);
                            name = item.name;
                        }
                        server_redraw_window_menu((*md).w);
                        break 's_491;
                    }
                    103 | 8589934614 => {
                        (*md).choice = 0;
                        let item = &*menu_state
                            .items
                            .offset((*md).choice as isize);
                        name = item.name;
                        while (name.is_null() || *name == b'-' as i8) && (*md).choice != n - 1 {
                            (*md).choice += 1;
                            let item = &*menu_state
                                .items
                                .offset((*md).choice as isize);
                            name = item.name;
                        }
                        server_redraw_window_menu((*md).w);
                        break 's_491;
                    }
                    71 | 8589934615 => {
                        (*md).choice = n - 1;
                        let item = &*menu_state
                            .items
                            .offset((*md).choice as isize);
                        name = item.name;
                        while (name.is_null() || *name == b'-' as i8) && (*md).choice != 0 {
                            (*md).choice -= 1;
                            let item = &*menu_state
                                .items
                                .offset((*md).choice as isize);
                            name = item.name;
                        }
                        server_redraw_window_menu((*md).w);
                        break 's_491;
                    }
                    13 => {
                        break '_chosen;
                    }
                    27 | 35184372088923 | 35184372088931 | 35184372088935 | 113 => {
                        return 1;
                    }
                    35184372088934 | _ => {
                        break 's_491;
                    }
                }
                if old == -1 {
                    old = 0;
                }
                loop {
                    if (*md).choice == -1 || (*md).choice == n - 1 {
                        (*md).choice = 0;
                    } else {
                        (*md).choice += 1;
                    }
                    let item = &*menu_state
                        .items
                        .offset((*md).choice as isize);
                    name = item.name;
                    if !((name.is_null() || *name == b'-' as i8) && (*md).choice != old) {
                        break;
                    }
                }
                server_redraw_window_menu((*md).w);
                return 0;
            }
            return 0;
        }
    }
    if (*md).choice == -1 {
        return 1;
    }
    item = menu_state
        .items
        .offset((*md).choice as isize);
    let chosen_item = &*item;
    if chosen_item
        .name
        .is_null()
        || *chosen_item.name == b'-' as i8
    {
        if (*md).flags & MENU_STAYOPEN != 0 {
            return 0;
        }
        return 1;
    }
    if let Some(callback) = (*md)
        .cb
        .take()
    {
        callback((*md).menu, (*md).choice as u32, chosen_item.key);
        return 1;
    }
    if (*md).key != Key::NONE {
        saved_event.key = (*md).key;
        saved_event.m = (*md).m;
        event = &raw mut saved_event;
    } else {
        event = ptr::null_mut();
    }
    state = cmdq_new_state(&(*md).fs, event, QueueStateFlags::empty());
    if let Err(error) = cmd_parse_and_append(chosen_item.command, ptr::null_mut(), c, state) {
        cmdq_append(
            c,
            cmdq_get_error(
                error
                    .message()
                    .as_ptr(),
            ),
        );
    }
    cmdq_free_state(state);
    return 1;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn menu_resize(mut md: *mut menu_data, mut w: *mut window) {
    if md.is_null() {
        return;
    }
    let data = &*md;
    let menu = &*data.menu;
    (*md).px = menu_clip_position((*md).px, menu.width + 4, (*w).sx);
    (*md).py = menu_clip_position((*md).py, menu.count + 2, (*w).sy);
}
pub unsafe fn menu_display(
    mut menu: *mut menu,
    mut flags: i32,
    mut starting_choice: i32,
    mut item: *mut cmdq_item,
    mut px: u32,
    mut py: u32,
    mut c: *mut client,
    mut lines: box_lines,
    mut style: *const ::core::ffi::c_char,
    mut selected_style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut fs: *const cmd_find_state,
    cb: Option<Box<dyn FnOnce(*mut menu, u32, Key)>>,
) -> i32 {
    let menu_state = &*menu;
    let mut md: *mut menu_data = ptr::null_mut();
    let mut event: *mut key_event = ptr::null_mut();
    let mut choice: i32 = 0;
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut w: *mut window = ptr::null_mut();
    let mut o: *mut OptionStore = ptr::null_mut();
    // SAFETY: the caller's target outlives this call, which copies it.
    let target = fs.as_ref();
    match target {
        Some(target) => w = target.window(),
        None => {
            let client = &*c;
            let session = &*client.session;
            let winlink = &*session.current();
            w = winlink.window();
        }
    }
    o = (*w).options;
    sx = (*menu).width + 4;
    sy = (*menu).count + 2;
    px = menu_clip_position(px, sx, (*w).sx);
    py = menu_clip_position(py, sy, (*w).sy);
    (*w).menu_last_px = px;
    (*w).menu_last_py = py;
    if lines.0 == box_lines::BOX_LINES_DEFAULT.0 {
        lines = box_lines(
            options_get_number(o, b"menu-border-lines\0".as_ptr() as *const ::core::ffi::c_char) as i32
        );
    }
    md = Box::into_raw(Box::new(menu_data {
        core: (*c)
            .core_handle
            .expect("client missing core handle"),
        w,
        flags,
        style: ptr::null_mut(),
        border_style: ptr::null_mut(),
        selected_style: ptr::null_mut(),
        style_gc: Cell::default(),
        border_style_gc: Cell::default(),
        selected_style_gc: Cell::default(),
        border_lines: lines,
        fs: cmd_find_state::default(),
        key: Key::NONE,
        m: MouseEvent::default(),
        s: Screen::default(),
        px,
        py,
        menu,
        choice: -1,
        cb,
    }));
    if !item.is_null() {
        event = cmdq_get_event(item);
        (*md).key = (*event).key;
        (*md).m = (*event).m;
    }
    if !style.is_null() {
        (*md).style = xstrdup(style);
    }
    if !selected_style.is_null() {
        (*md).selected_style = xstrdup(selected_style);
    }
    if !border_style.is_null() {
        (*md).border_style = xstrdup(border_style);
    }
    if let Some(target) = target {
        cmd_find_copy_state(&mut (*md).fs, target);
    } else if cmd_find_from_window(&mut (*md).fs, w, FindFlags::empty()) != 0 {
        cmd_find_clear_state(&mut (*md).fs, FindFlags::empty());
    }
    screen_init(&raw mut (*md).s, sx, sy, 0);
    if !(*md).flags & MENU_NOMOUSE != 0 {
        (*md)
            .s
            .mode |= ScreenMode::MOUSE_ALL | ScreenMode::MOUSE_BUTTON;
    }
    (*md)
        .s
        .mode
        .remove(ScreenMode::CURSOR);
    if (*md).flags & MENU_NOMOUSE != 0 {
        if starting_choice >= (*menu).count as i32 {
            starting_choice = ((*menu).count - 1) as i32;
            choice = starting_choice + 1;
            loop {
                let item = &*menu_state
                    .items
                    .offset((choice - 1) as isize);
                name = item.name;
                if !name.is_null() && *name != b'-' as i8 {
                    (*md).choice = choice - 1;
                    break;
                } else {
                    choice -= 1;
                    if choice == 0 {
                        choice = (*menu).count as i32;
                    }
                    if choice == starting_choice + 1 {
                        break;
                    }
                }
            }
        } else if starting_choice >= 0 {
            choice = starting_choice;
            loop {
                let item = &*menu_state
                    .items
                    .offset(choice as isize);
                name = item.name;
                if !name.is_null() && *name != b'-' as i8 {
                    (*md).choice = choice;
                    break;
                } else {
                    choice += 1;
                    if choice == (*menu).count as i32 {
                        choice = 0;
                    }
                    if choice == starting_choice {
                        break;
                    }
                }
            }
        }
    }
    let window_pointer = (*md).w;
    menu_close(window_pointer);
    let window = &mut *window_pointer;
    window.menu = md as *mut menu_data;
    redraw_invalidate_scene(window_pointer);
    window_update_focus(window_pointer);
    server_redraw_window(window_pointer);
    return 0;
}

#[cfg(test)]
mod tests {
    use super::menu_clip_position;

    #[test]
    fn menu_placement_clips_at_both_client_edges() {
        assert_eq!(menu_clip_position(7, 6, 10), 4);
        assert_eq!(menu_clip_position(0, 6, 10), 0);
        assert_eq!(menu_clip_position(20, 6, 3), 0);
        assert_eq!(menu_clip_position(u32::MAX, 4, 10), 6);
    }
}

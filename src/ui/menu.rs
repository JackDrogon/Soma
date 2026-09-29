use crate::app::core::CoreHandle;
pub use crate::app::server_client::{Client, KeyEvent};
use crate::app::server_fn::{server_redraw_window, server_redraw_window_menu};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_from_window};
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::cmdq_get_error;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags};
use crate::config::options::number as option_number;
pub use crate::format::FormatTree;
use crate::format::draw::{format_trim_right, format_width};
use crate::format::{format_single as expand_single, format_single_from_state as expand_single_from_state};
pub use crate::mux::window::Window;
use crate::mux::window::window_update_focus;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_box, screen_write_clearscreen, screen_write_menu};
use crate::terminal::style::{Style, style_apply};
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::screen_redraw::redraw_invalidate_scene;
use bstr::BString;
use core::ffi::CStr;
use std::{ptr, rc::Rc};

pub use crate::config::key_string::Key;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;
use crate::platform::xmalloc::xstrdup;

pub struct MenuState {
    pub(crate) core: CoreHandle,
    pub flags: i32,
    pub style: *mut ::core::ffi::c_char,
    pub border_style: *mut ::core::ffi::c_char,
    pub selected_style: *mut ::core::ffi::c_char,
    pub style_gc: Cell,
    pub border_style_gc: Cell,
    pub selected_style_gc: Cell,
    pub border_lines: BoxLines,
    pub fs: FindState,
    pub key: Key,
    pub m: MouseEvent,
    pub s: Screen,
    pub px: u32,
    pub py: u32,
    pub menu: *mut Menu,
    pub choice: i32,
    pub cb: Option<Box<dyn FnOnce(*mut Menu, u32, Key)>>,
}

impl MenuState {
    fn window(&self) -> *mut Window {
        self.fs
            .window()
    }
}

impl Drop for MenuState {
    fn drop(&mut self) {
        unsafe {
            let callback = self
                .cb
                .take();
            if let Some(callback) = callback {
                callback(self.menu, UINT_MAX, Key::NONE);
            }
            self.s
                .free();
            menu_free(self.menu);
            let style_pointer = self
                .style
                .cast();
            let selected_style_pointer = self
                .selected_style
                .cast();
            let border_style_pointer = self
                .border_style
                .cast();
            free(style_pointer);
            free(selected_style_pointer);
            free(border_style_pointer);
        }
    }
}

pub struct Menu {
    pub title: *const ::core::ffi::c_char,
    pub items: *mut MenuItem,
    pub count: u32,
    pub width: u32,
    title_bytes: BString,
    item_storage: Vec<MenuEntry>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct MenuItem {
    pub name: *const ::core::ffi::c_char,
    pub key: Key,
    pub command: *const ::core::ffi::c_char,
}

struct MenuEntry {
    name: Option<BString>,
    key: Key,
    command: Option<BString>,
}

impl MenuEntry {
    fn selectable(&self) -> bool {
        self.name
            .as_ref()
            .is_some_and(|name| name.first() != Some(&b'-'))
    }
}

impl Menu {
    fn push(&mut self, item: MenuEntry) {
        self.item_storage
            .push(item);
        self.count = self
            .item_storage
            .len() as u32;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct BoxLines(pub i32);
impl BoxLines {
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

pub unsafe fn menu_add_items(
    menu: *mut Menu,
    items: *const MenuItem,
    qitem: Option<QueueItemId>,
    c: *mut Client,
    fs: *const FindState,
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
pub unsafe fn menu_add_item(
    mut menu: *mut Menu,
    mut item: *const MenuItem,
    qitem: Option<QueueItemId>,
    mut c: *mut Client,
    mut fs: *const FindState,
) {
    let mut key_name = None;
    let mut trimmed_suffix = None;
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
                    .is_none()
            })
    {
        return;
    }
    if line {
        (*menu).push(MenuEntry {
            name: None,
            key: Key::default(),
            command: None,
        });
        return;
    }
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    let expand = |text| {
        // SAFETY: a caller's target outlives the item it adds.
        let format = CStr::from_ptr(text).to_bytes();
        match fs.as_ref() {
            Some(target) => expand_single_from_state(core, qitem, format, c, target),
            None => expand_single(core, qitem, format, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()),
        }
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
    let name_length = expanded_name.len();
    if expanded_name.first() != Some(&b'-') && (*item).key != Key::UNKNOWN && (*item).key != Key::NONE {
        let name = (*item)
            .key
            .name(false);
        let keylen = name.len() + 3;
        if keylen <= (max_width / 4) as usize {
            max_width -= keylen as u32;
            key_name = Some(name);
        } else if keylen >= max_width as usize || name_length >= max_width as usize - keylen {
            key_name = None;
        } else {
            key_name = Some(name);
        }
    }
    if name_length > max_width as usize {
        // At exactly four client columns C's zero width became UINT_MAX,
        // leaving the item intact before appending the truncation marker.
        max_width = max_width.wrapping_sub(1);
        trimmed_suffix = Some(b'>');
    }
    let mut owned_name = format_trim_right(&expanded_name, max_width);
    if let Some(suffix) = trimmed_suffix {
        owned_name.push(suffix);
    }
    if let Some(key_name) = key_name {
        owned_name.extend_from_slice(b"#[default] #[align=right](");
        owned_name.extend_from_slice(&key_name);
        owned_name.push(b')');
    }
    let owned_command = if (*item)
        .command
        .is_null()
    {
        None
    } else {
        Some(expand((*item).command))
    };
    let mut width = format_width(&owned_name);
    if owned_name.first() == Some(&b'-') {
        width -= 1;
    }
    if width > (*menu).width {
        (*menu).width = width;
    }
    (*menu).push(MenuEntry {
        name: Some(owned_name),
        key: (*item).key,
        command: owned_command,
    });
}
pub unsafe fn menu_create(mut title: *const ::core::ffi::c_char) -> *mut Menu {
    let title_bytes = CStr::from_ptr(title).to_bytes();
    Box::into_raw(Box::new(Menu {
        title: ptr::null(),
        items: ptr::null_mut(),
        count: 0,
        width: format_width(title_bytes),
        title_bytes: BString::from(title_bytes),
        item_storage: Vec::new(),
    }))
}
pub unsafe fn menu_free(mut menu: *mut Menu) {
    if !menu.is_null() {
        drop(Box::from_raw(menu));
    }
}
unsafe fn menu_reapply_styles(data: &mut MenuState) {
    let window = &*data.window();
    let core = data
        .core
        .state();
    let options = core.options(window.option_owner());
    let mut sytmp: Style = Style::default();
    let mut ft = FormatTree::from_state(data.core, None, ptr::null_mut(), &data.fs);
    let ft_pointer = ptr::from_mut(&mut *ft);
    data.style_gc = grid_default_cell;
    style_apply(&mut data.style_gc, options, b"menu-style\0".as_ptr() as *const ::core::ffi::c_char, ft_pointer);
    if !data
        .style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if core
            .with_style_hyperlinks(|links| {
                sytmp.parse(links, data.style_gc, CStr::from_ptr(data.style).to_bytes())
            })
            .is_ok()
        {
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
    data.selected_style_gc = grid_default_cell;
    style_apply(
        &mut data.selected_style_gc,
        options,
        b"menu-selected-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft_pointer,
    );
    if !data
        .selected_style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if core
            .with_style_hyperlinks(|links| {
                sytmp.parse(links, data.selected_style_gc, CStr::from_ptr(data.selected_style).to_bytes())
            })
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
    data.border_style_gc = grid_default_cell;
    style_apply(
        &mut data.border_style_gc,
        options,
        b"menu-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft_pointer,
    );
    if !data
        .border_style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if core
            .with_style_hyperlinks(|links| {
                sytmp.parse(links, data.border_style_gc, CStr::from_ptr(data.border_style).to_bytes())
            })
            .is_ok()
        {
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
}
pub unsafe fn menu_update(mut md: *mut MenuState) {
    let mut s: *mut Screen = &raw mut (*md).s;
    let mut menu: *mut Menu = (*md).menu;
    let mut ctx;
    menu_reapply_styles(&mut *md);
    let menu_state = &mut *menu;
    let title = build_c_string_or_fatal(|value| value.bytes(&menu_state.title_bytes));
    let mut names = Vec::with_capacity(
        menu_state
            .item_storage
            .len(),
    );
    let mut items = Vec::with_capacity(
        menu_state
            .item_storage
            .len(),
    );
    for item in &menu_state.item_storage {
        let name_storage = match &item.name {
            Some(name) => Some(build_c_string_or_fatal(|value| value.bytes(name))),
            None => None,
        };
        let name = match &name_storage {
            Some(name) => name.as_ptr(),
            None => ptr::null(),
        };
        items.push(MenuItem {
            name,
            key: item.key,
            command: ptr::null(),
        });
        names.push(name_storage);
    }
    menu_state.title = title.as_ptr();
    menu_state.items = items.as_mut_ptr();
    ctx = ScreenWriter::start(&mut *s);
    screen_write_clearscreen(&mut ctx, Colour::Default);
    if (*md)
        .border_lines
        .0
        != BoxLines::BOX_LINES_NONE.0
    {
        screen_write_box(
            &mut ctx,
            (*menu).width + 4,
            (*menu).count + 2,
            (*md).border_lines,
            &raw mut (*md).border_style_gc,
            (*menu).title,
        );
    }
    screen_write_menu(
        &mut ctx,
        menu,
        (*md).choice,
        (*md).border_lines,
        &raw mut (*md).style_gc,
        &raw mut (*md).border_style_gc,
        &raw mut (*md).selected_style_gc,
    );
    menu_state.title = ptr::null();
    menu_state.items = ptr::null_mut();
    ctx.finish();
}
pub unsafe fn menu_close(mut w: *mut Window) {
    let window = &mut *w;
    if window
        .menu
        .is_none()
    {
        return;
    }
    drop(
        window
            .menu
            .take(),
    );
    redraw_invalidate_scene(w);
    window_update_focus(w);
    server_redraw_window(w);
}
pub unsafe fn menu_destroy(mut w: *mut Window) {
    drop(
        (&mut *w)
            .menu
            .take(),
    );
}
pub unsafe fn menu_get_cursor(mut md: *mut MenuState, mut cx: *mut u32, mut cy: *mut u32) {
    *cx = (*md).px + 2;
    if (*md).choice == -1 {
        *cy = (*md).py;
    } else {
        *cy = (*md).py + 1 + (*md).choice as u32;
    };
}
pub unsafe fn menu_screen(mut md: *mut MenuState) -> *mut Screen {
    return &raw mut (*md).s;
}
pub unsafe fn menu_width(mut md: *mut MenuState) -> u32 {
    let data = &*md;
    let menu = &*data.menu;
    return menu.width + 4;
}
pub unsafe fn menu_height(mut md: *mut MenuState) -> u32 {
    let data = &*md;
    let menu = &*data.menu;
    return menu.count + 2;
}
pub unsafe fn menu_x(mut md: *mut MenuState) -> u32 {
    return (*md).px;
}
pub unsafe fn menu_y(mut md: *mut MenuState) -> u32 {
    return (*md).py;
}
pub unsafe fn menu_key(mut c: *mut Client, mut md: *mut MenuState, event: &mut KeyEvent) -> i32 {
    let mut menu: *mut Menu = (*md).menu;
    let menu_state = &*menu;
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    let mut i: u32 = 0;
    let mut n: i32 = menu_state.count as i32;
    let mut old: i32 = (*md).choice;
    let mut r#move: i32 = 0;
    let mut saved_event = KeyEvent::default();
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
                    server_redraw_window_menu((*md).window());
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
                server_redraw_window_menu((*md).window());
            }
            return 0;
        } else {
            i = 0;
            while i < menu_state.count {
                let item = &menu_state.item_storage[i as usize];
                if item.selectable() {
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
                            let item = &menu_state.item_storage[(*md).choice as usize];
                            if item.selectable() || (*md).choice == old {
                                break;
                            }
                        }
                        server_redraw_window_menu((*md).window());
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
                                let item = &menu_state.item_storage[(*md).choice as usize];
                                if (*md).choice != 0 && item.selectable() {
                                    i -= 1;
                                } else if (*md).choice == 0 {
                                    break;
                                }
                            }
                        }
                        server_redraw_window_menu((*md).window());
                        break 's_491;
                    }
                    8589934616 => {
                        if (*md).choice > n - 6 {
                            (*md).choice = n - 1;
                        } else {
                            i = 5;
                            while i > 0 {
                                (*md).choice += 1;
                                let item = &menu_state.item_storage[(*md).choice as usize];
                                if (*md).choice != n - 1 && item.selectable() {
                                    i -= 1;
                                } else if (*md).choice == n - 1 {
                                    break;
                                }
                            }
                        }
                        while !menu_state.item_storage[(*md).choice as usize].selectable() && (*md).choice != 0 {
                            (*md).choice -= 1;
                        }
                        server_redraw_window_menu((*md).window());
                        break 's_491;
                    }
                    103 | 8589934614 => {
                        (*md).choice = 0;
                        while !menu_state.item_storage[(*md).choice as usize].selectable()
                            && (*md).choice != n - 1
                        {
                            (*md).choice += 1;
                        }
                        server_redraw_window_menu((*md).window());
                        break 's_491;
                    }
                    71 | 8589934615 => {
                        (*md).choice = n - 1;
                        while !menu_state.item_storage[(*md).choice as usize].selectable() && (*md).choice != 0 {
                            (*md).choice -= 1;
                        }
                        server_redraw_window_menu((*md).window());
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
                    let item = &menu_state.item_storage[(*md).choice as usize];
                    if item.selectable() || (*md).choice == old {
                        break;
                    }
                }
                server_redraw_window_menu((*md).window());
                return 0;
            }
            return 0;
        }
    }
    if (*md).choice == -1 {
        return 1;
    }
    let chosen_item = &menu_state.item_storage[(*md).choice as usize];
    if !chosen_item.selectable() {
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
    let queued_event = if (*md).key != Key::NONE {
        saved_event.key = (*md).key;
        saved_event.m = (*md).m;
        Some(&saved_event)
    } else {
        None
    };
    let state = Rc::new(QueueState::new(Some(&(*md).fs), queued_event, QueueStateFlags::empty()));
    let command = match &chosen_item.command {
        Some(command) => Some(build_c_string_or_fatal(|value| value.bytes(command))),
        None => None,
    };
    let command = match &command {
        Some(command) => command.as_ptr(),
        None => ptr::null(),
    };
    if let Err(error) = cmd_parse_and_append(command, ptr::null_mut(), c, Some(state)) {
        let core = (*md).core;
        let item = cmdq_get_error(
            error
                .message()
                .as_ptr(),
        );
        core.state()
            .append(c, item);
    }
    return 1;
}
pub unsafe fn menu_resize(mut md: *mut MenuState, mut w: *mut Window) {
    if md.is_null() {
        return;
    }
    let data = &*md;
    let menu = &*data.menu;
    (*md).px = menu_clip_position((*md).px, menu.width + 4, (*w).sx);
    (*md).py = menu_clip_position((*md).py, menu.count + 2, (*w).sy);
}
pub unsafe fn menu_display(
    mut menu: *mut Menu,
    mut flags: i32,
    mut starting_choice: i32,
    item: Option<QueueItemId>,
    mut px: u32,
    mut py: u32,
    mut c: *mut Client,
    mut lines: BoxLines,
    mut style: *const ::core::ffi::c_char,
    mut selected_style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut fs: *const FindState,
    cb: Option<Box<dyn FnOnce(*mut Menu, u32, Key)>>,
) -> i32 {
    let menu_state = &*menu;
    let mut choice: i32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut w: *mut Window = ptr::null_mut();
    // SAFETY: the caller's target outlives this call, which copies it.
    let target = fs.as_ref();
    match target {
        Some(target) => w = target.window(),
        None => {
            let client = &*c;
            let session = &*client.session();
            let winlink = &*session.current();
            w = winlink.window();
        }
    }
    sx = (*menu).width + 4;
    sy = (*menu).count + 2;
    px = menu_clip_position(px, sx, (*w).sx);
    py = menu_clip_position(py, sy, (*w).sy);
    (*w).menu_last_px = px;
    (*w).menu_last_py = py;
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    if lines.0 == BoxLines::BOX_LINES_DEFAULT.0 {
        lines = BoxLines(option_number(core.state(), (*w).option_owner(), b"menu-border-lines") as i32);
    }
    let mut owned_menu = Box::new(MenuState {
        core,
        flags,
        style: ptr::null_mut(),
        border_style: ptr::null_mut(),
        selected_style: ptr::null_mut(),
        style_gc: Cell::default(),
        border_style_gc: Cell::default(),
        selected_style_gc: Cell::default(),
        border_lines: lines,
        fs: FindState::default(),
        key: Key::NONE,
        m: MouseEvent::default(),
        s: Screen::default(),
        px,
        py,
        menu,
        choice: -1,
        cb,
    });
    let md = owned_menu.as_mut() as *mut MenuState;
    if let Some(item) = item {
        let event = &*core
            .state()
            .queue_item(item)
            .event();
        (*md).key = event.key;
        (*md).m = event.m;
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
    (*md)
        .s
        .init(sx, sy, 0);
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
                let item = &menu_state.item_storage[(choice - 1) as usize];
                if item.selectable() {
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
                let item = &menu_state.item_storage[choice as usize];
                if item.selectable() {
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
    let window_pointer = (*md).window();
    menu_close(window_pointer);
    let window = &mut *window_pointer;
    window.menu = Some(owned_menu);
    redraw_invalidate_scene(window_pointer);
    window_update_focus(window_pointer);
    server_redraw_window(window_pointer);
    return 0;
}

#[cfg(test)]
mod tests {
    use super::{Key, MenuEntry, menu_clip_position};
    use bstr::BString;

    fn entry(name: Option<&[u8]>) -> MenuEntry {
        MenuEntry {
            name: name.map(BString::from),
            key: Key::NONE,
            command: None,
        }
    }

    #[test]
    fn menu_placement_clips_at_both_client_edges() {
        assert_eq!(menu_clip_position(7, 6, 10), 4);
        assert_eq!(menu_clip_position(0, 6, 10), 0);
        assert_eq!(menu_clip_position(20, 6, 3), 0);
        assert_eq!(menu_clip_position(u32::MAX, 4, 10), 6);
    }

    #[test]
    fn menu_selection_uses_owned_name_bytes() {
        assert!(!entry(None).selectable());
        assert!(!entry(Some(b"-disabled")).selectable());
        assert!(entry(Some(b"")).selectable());
        assert!(entry(Some(b"item-\xff")).selectable());
    }
}

use crate::app::core::CoreState;
use crate::app::server::{server_clear_marked, server_set_marked};
pub use crate::app::server_client::Client;
use crate::app::server_fn::{
    server_destroy_session, server_kill_pane, server_kill_window, server_redraw_session_group,
    server_renumber_all,
};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_from_winlink_pane};
use crate::command::cmd_queue::cmdq_get_callback;
use crate::config::options::{OptionOwner, OptionView, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::{format_draw, format_trim_left, format_width};
use crate::format::{format_single as expand_single, format_true};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::Session;
use crate::mux::session::{
    session_destroy, session_find_by_id, session_group, session_group_contains, session_group_synchronize_from,
    session_set_current,
};

use crate::mux::window::{
    ModeCtx, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_count_panes,
    window_has_pane, window_pane_find_by_id, window_pane_index, window_pane_reset_mode, winlink_count,
    winlink_find_by_index, winlink_swap_windows, winlinks_first, winlinks_next,
};
pub use crate::mux::window::{Pane, WinLink};
use crate::mux::{PaneId, SessionId};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_cursormove, screen_write_hline,
    screen_write_preview, screen_write_putc, screen_write_puts, screen_write_vline,
};
use crate::terminal::style::style_apply;
pub use crate::ui::menu::{BoxLines, MenuItem};
pub use crate::ui::prompt::{PromptKeyResult, PromptKind, PromptResult};
pub use crate::ui::sort::{SortCriteria, SortOrder};
use crate::ui::sort::{
    sort_get_panes_window, sort_get_sessions, sort_get_winlinks_session, sort_would_window_tree_swap,
};
use bstr::{BStr, BString};
use std::{
    ffi::{CStr, CString},
    ptr,
};

use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::osdep_linux::osdep_get_name;
use crate::ui::mode_tree::{ModePane, ModeTree, TreeItem, TreeMode, TreeNodeId};

pub use crate::config::key_string::Key;
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strstr, tolower};

macro_rules! c_bytes {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
}

#[repr(C)]
pub struct WindowTreeModeState {
    pub(crate) pane: ModePane,
    pub tree: ModeTree,
    pub format: BString,
    pub key_format: BString,
    pub command: BString,
    pub squash_groups: i32,
    pub hide_preview_this_pane: i32,
    pub preview_is_info: i32,
    pub prompt_flags: i32,
    pub fs: FindState,
    pub r#type: WindowTreeItemKind,
    pub offset: i32,
    pub left: i32,
    pub right: i32,
    pub start: u32,
    pub end: u32,
    pub each: u32,
}

impl WindowTreeModeState {
    fn pane(&self) -> *mut Pane {
        self.pane
            .resolve()
    }

    fn callback_snapshot(&self) -> Self {
        Self {
            pane: self.pane,
            tree: self
                .tree
                .clone(),
            format: self
                .format
                .clone(),
            key_format: self
                .key_format
                .clone(),
            command: self
                .command
                .clone(),
            squash_groups: self.squash_groups,
            hide_preview_this_pane: self.hide_preview_this_pane,
            preview_is_info: self.preview_is_info,
            prompt_flags: self.prompt_flags,
            fs: self.fs,
            r#type: self.r#type,
            offset: self.offset,
            left: self.left,
            right: self.right,
            start: self.start,
            end: self.end,
            each: self.each,
        }
    }

    fn copy_preview_from(&mut self, snapshot: &Self) {
        self.offset = snapshot.offset;
        self.left = snapshot.left;
        self.right = snapshot.right;
        self.start = snapshot.start;
        self.end = snapshot.end;
        self.each = snapshot.each;
    }
}

impl ModeStateScreen for WindowTreeModeState {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        self.tree
            .screen_pointer()
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct WindowTreeItemKind(pub u32);
impl WindowTreeItemKind {
    pub const WINDOW_TREE_NONE: Self = Self(0);
    pub const WINDOW_TREE_SESSION: Self = Self(1);
    pub const WINDOW_TREE_WINDOW: Self = Self(2);
    pub const WINDOW_TREE_PANE: Self = Self(3);
}
#[derive(Copy, Clone, Eq, PartialEq)]
#[repr(C)]
pub struct WindowTreeItem {
    pub r#type: WindowTreeItemKind,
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
pub const WINDOW_TREE_DEFAULT_COMMAND: &CStr = c"switch-client -Zt '%%'";
pub const WINDOW_TREE_DEFAULT_FORMAT: &CStr =
    c"#{?pane_format,#{?pane_marked,#[fg=thememagenta],}#{?pane_floating_flag,#[underscore],}#{pane_current_command}#[fg=themelightgrey]#{pane_flags}#{?#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}},: \"#{pane_title}\",},window_format,#{?window_marked_flag,#[fg=thememagenta],}#{window_name}#[fg=themelightgrey]#{window_flags}#{?#{&&:#{==:#{window_panes},1},#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}}},: \"#{pane_title}\",},#[fg=themelightgrey]#{session_windows} windows#{?session_grouped, (group #{session_group}: #{session_group_list}),}#{?session_attached, (attached),}}";
pub const WINDOW_TREE_DEFAULT_KEY_FORMAT: &CStr =
    c"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
const WINDOW_TREE_MENU_ITEMS: [MenuItem; 13] = [
    MenuItem {
        name: b"Select\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\r'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Expand\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::RIGHT,
        command: ptr::null(),
    },
    MenuItem {
        name: b"Mark\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('m'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    MenuItem {
        name: b"Tag\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('t'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Tag All\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\u{14}'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Tag None\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('T'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    MenuItem {
        name: b"Kill\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('x'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Kill Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('X'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    MenuItem {
        name: b"Cancel\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('q'),
        command: ptr::null(),
    },
    MenuItem {
        name: ptr::null(),
        key: Key::NONE,
        command: ptr::null(),
    },
];
pub static window_tree_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"tree-mode",
        Some(WINDOW_TREE_DEFAULT_FORMAT),
        0,
        window_tree_init,
        window_tree_mode_teardown,
    );
    descriptor.resize = Some(window_tree_mode_resize);
    descriptor.update = Some(window_tree_mode_update);
    descriptor.key = Some(window_tree_mode_key);
    descriptor
};
static WINDOW_TREE_ORDER_SEQUENCE: [SortOrder; 5] = [
    SortOrder::SORT_INDEX,
    SortOrder::SORT_NAME,
    SortOrder::SORT_ACTIVITY,
    SortOrder::SORT_Z,
    SortOrder::SORT_END,
];
const WINDOW_TREE_PANE_INFO_LINES: [*const ::core::ffi::c_char; 8] = [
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
const WINDOW_TREE_WINDOW_INFO_LINES: [*const ::core::ffi::c_char; 6] = [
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
const WINDOW_TREE_SESSION_INFO_LINES: [*const ::core::ffi::c_char; 9] = [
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
unsafe fn window_tree_pull_item(
    core: &CoreState,
    mut item: *mut WindowTreeItem,
    mut sp: *mut *mut Session,
    mut wlp: *mut *mut WinLink,
    mut wp: *mut *mut Pane,
) {
    let item = &*item;
    *wp = ptr::null_mut();
    *wlp = ptr::null_mut();
    *sp = session_find_by_id(core, SessionId::new(item.session as u32));
    if (*sp).is_null() {
        return;
    }
    let session = &mut **sp;
    let item_type = item.r#type;
    if item_type.0 == WindowTreeItemKind::WINDOW_TREE_SESSION.0 {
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
    if item_type.0 == WindowTreeItemKind::WINDOW_TREE_WINDOW.0 {
        let window = &*winlink.window();
        *wp = window.active();
        return;
    }
    *wp = window_pane_find_by_id(core, PaneId::new(item.pane as u32));
    if window_has_pane(winlink.window(), *wp) == 0 {
        *wp = ptr::null_mut();
    }
    if (*wp).is_null() {
        *sp = ptr::null_mut();
        *wlp = ptr::null_mut();
        return;
    }
}
unsafe fn window_tree_build_pane(
    mut s: *mut Session,
    mut wl: *mut WinLink,
    mut wp: *mut Pane,
    data: *mut WindowTreeModeState,
    tree: &ModeTree,
    parent: TreeNodeId,
) {
    let mut idx: u32 = 0;
    window_pane_index(wp, &raw mut idx);
    let item = WindowTreeItem {
        r#type: WindowTreeItemKind::WINDOW_TREE_PANE,
        session: (*s)
            .id
            .get() as i32,
        winlink: (*wl).idx,
        pane: (*wp)
            .id
            .get() as i32,
    };
    let mut ft = FormatTree::new(
        (*wp).model(),
        ptr::null_mut(),
        None,
        (FORMAT_PANE
            | (*wp)
                .id
                .get()) as i32,
        0 as i32,
    );
    ft.defaults(ptr::null_mut(), s, wl, wp);
    let text = ft.expand(&(*data).format);
    let name = idx.to_string();
    let node = tree.add(
        Some(parent),
        TreeItem::Tree(item),
        wp.expose_provenance() as u64,
        name.as_bytes(),
        Some(&text),
        -1 as i32,
    );
    tree.align(node, 1);
}
unsafe fn window_tree_build_window(
    mut s: *mut Session,
    mut wl: *mut WinLink,
    data: *mut WindowTreeModeState,
    tree: &ModeTree,
    sort_crit: *mut SortCriteria,
    parent: TreeNodeId,
    filter: Option<&BStr>,
) -> i32 {
    let mut tag: u64 = FORMAT_NONE as u64;
    let item = WindowTreeItem {
        r#type: WindowTreeItemKind::WINDOW_TREE_WINDOW,
        session: (*s)
            .id
            .get() as i32,
        winlink: (*wl).idx,
        pane: -1,
    };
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
    let mode_pane = &*(*data).pane();
    let core = mode_pane.model();
    let mut ft = FormatTree::new(core, ptr::null_mut(), None, tag as i32, 0 as i32);
    ft.defaults(ptr::null_mut(), s, wl, ptr::null_mut());
    let text = ft.expand(&(*data).format);
    let name = (*wl)
        .idx
        .to_string();
    let expanded = i32::from(!matches!(
        (*data).r#type,
        WindowTreeItemKind::WINDOW_TREE_SESSION | WindowTreeItemKind::WINDOW_TREE_WINDOW
    ));
    let tree_item = tree.add(
        Some(parent),
        TreeItem::Tree(item),
        wl.expose_provenance() as u64,
        name.as_bytes(),
        Some(&text),
        expanded,
    );
    tree.align(tree_item, 1);
    let panes = sort_get_panes_window(window_pointer, sort_crit);
    let mut found = 0;
    for pane in panes {
        let matches = if let Some(filter) = filter {
            let expanded = expand_single((*pane).model(), None, filter, ptr::null_mut(), s, wl, pane);
            format_true(&expanded)
        } else {
            true
        };
        if matches {
            found = found + 1;
            if !((*data).hide_preview_this_pane != 0 && pane == (*data).pane()) {
                window_tree_build_pane(s, wl, pane, data, tree, tree_item);
            }
        }
    }
    if found == 0 as u32 {
        tree.remove(tree_item);
        return 0 as i32;
    }
    return 1 as i32;
}
unsafe fn window_tree_build_session(
    mut s: *mut Session,
    data: *mut WindowTreeModeState,
    tree: &ModeTree,
    sort_crit: *mut SortCriteria,
    filter: Option<&BStr>,
) {
    let session = &*s;
    let wl = session.current();
    let mut tag: u64 = FORMAT_NONE as u64;
    let item = WindowTreeItem {
        r#type: WindowTreeItemKind::WINDOW_TREE_SESSION,
        session: (*s)
            .id
            .get() as i32,
        winlink: -1,
        pane: -1,
    };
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
    let mode_pane = &*(*data).pane();
    let core = mode_pane.model();
    let mut ft = FormatTree::new(core, ptr::null_mut(), None, tag as i32, 0 as i32);
    ft.defaults(ptr::null_mut(), s, ptr::null_mut(), ptr::null_mut());
    let text = ft.expand(&(*data).format);
    let expanded = i32::from((*data).r#type != WindowTreeItemKind::WINDOW_TREE_SESSION);
    let tree_item = tree.add(
        None,
        TreeItem::Tree(item),
        s.expose_provenance() as u64,
        (*s).name
            .as_slice(),
        Some(&text),
        expanded,
    );
    let winlinks = sort_get_winlinks_session(s, sort_crit);
    let n = winlinks.len();
    let mut empty = 0;
    for winlink in winlinks {
        if window_tree_build_window(s, winlink, data, tree, sort_crit, tree_item, filter) == 0 {
            empty = empty + 1;
        }
    }
    if empty as usize == n {
        tree.remove(tree_item);
    }
}
unsafe fn window_tree_build(
    data: *mut WindowTreeModeState,
    tree: &ModeTree,
    sort_crit: *mut SortCriteria,
    mut tag: *mut u64,
    filter: Option<&BStr>,
) {
    let squash_groups = (*data).squash_groups;
    let mut s: *mut Session = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut current: *mut session_group = ptr::null_mut();
    // Building the tree reads the mode's target but never changes it.
    let mode_data = &*data;
    let target = &mode_data.fs;
    let target_session = target.session();
    let target_winlink = target.winlink();
    let target_pane = target.pane();
    current = session_group_contains(target_session);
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
            window_tree_build_session(s, data, tree, sort_crit, filter);
        }
    }
    match (*data).r#type {
        WindowTreeItemKind::WINDOW_TREE_SESSION => {
            *tag = target_session.expose_provenance() as u64;
        }
        WindowTreeItemKind::WINDOW_TREE_WINDOW => {
            *tag = target_winlink.expose_provenance() as u64;
        }
        WindowTreeItemKind::WINDOW_TREE_PANE => {
            let target_winlink_value = &*target_winlink;
            if window_count_panes(target_winlink_value.window(), 1 as i32) == 1 as u32 {
                *tag = target_winlink.expose_provenance() as u64;
            } else {
                *tag = target_pane.expose_provenance() as u64;
            }
        }
        WindowTreeItemKind::WINDOW_TREE_NONE | _ => {}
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

unsafe fn window_tree_draw_label(
    mut ctx: &mut ScreenWriter<'_>,
    mut px: u32,
    mut py: u32,
    mut sx: u32,
    mut sy: u32,
    mut border_gc: *const Cell,
    mut label_gc: *const Cell,
    label: *const ::core::ffi::c_char,
) {
    let mut label_length = 0;
    while *label.add(label_length) != 0 {
        label_length += 1;
    }
    let label = std::slice::from_raw_parts(label.cast(), label_length);
    let mut width = format_width(label);
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    if sx < 5 as u32 || sy < 3 as u32 {
        return;
    }
    let label_limit = sx - 4;
    let trimmed = (width > label_limit).then(|| format_trim_left(label, label_limit));
    let label = match &trimmed {
        Some(trimmed) => trimmed.as_slice(),
        None => label,
    };
    width = format_width(label);
    if width == 0 as u32 {
        return;
    }
    ox = (sx - width + 1) / 2;
    oy = (sy + 1) / 2;
    screen_write_cursormove(ctx, Some(px + ox - 2), Some(py + oy - 1), false);
    screen_write_box(ctx, width + 4, 3 as u32, BoxLines::BOX_LINES_DEFAULT, border_gc, ptr::null());
    screen_write_cursormove(ctx, Some(px + ox - 1), Some(py + oy), false);
    screen_write_clearcharacter(ctx, width + 2, (*border_gc).background);
    screen_write_cursormove(ctx, Some(px + ox), Some(py + oy), false);
    format_draw(&mut *ctx, &*label_gc, width, label, None, false);
}
unsafe fn window_tree_border_cell(gc: *mut Cell, options: OptionView<'_>, tree: Option<&mut FormatTree>) {
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    let formats = match tree {
        Some(tree) => ptr::from_mut(tree),
        None => ptr::null_mut(),
    };
    style_apply(&mut *gc, options, b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char, formats);
}
unsafe fn window_tree_draw_session(
    mut data: *mut WindowTreeModeState,
    mut s: *mut Session,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut wl: *mut WinLink = ptr::null_mut();
    let screen = &*ctx.screen;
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
    let mode_pane = &*(*data).pane();
    let mode_window = &*mode_pane.window();

    let model = mode_pane.model();
    window_tree_border_cell(
        &raw mut gc,
        model
            .state()
            .options(mode_window.option_owner()),
        None,
    );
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
            let window_id = window.id;
            let active_pane_pointer = window.active();
            let mut ft = FormatTree::new(
                model,
                ptr::null_mut(),
                None,
                (FORMAT_WINDOW | window_id.get()) as i32,
                0 as i32,
            );
            ft.defaults(ptr::null_mut(), s, wl, ptr::null_mut());
            let option_view = model
                .state()
                .options(window.option_owner());
            window_tree_border_cell(&raw mut gc, option_view, Some(&mut ft));
            memcpy(
                &raw mut label_gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                size_of::<Cell>(),
            );
            style_apply(
                &mut label_gc,
                option_view,
                b"tree-mode-preview-style\0".as_ptr() as *const ::core::ffi::c_char,
                ptr::from_mut(&mut *ft),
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
            let format = option_string(model.state(), window.option_owner(), b"tree-mode-preview-format");
            if !format.is_empty() {
                let label = ft.expand(&format);
                if !label.is_empty() {
                    let label = build_c_string_or_fatal(|value| value.bytes(&label));
                    window_tree_draw_label(
                        ctx,
                        cx + offset,
                        cy,
                        width,
                        sy,
                        &raw mut gc,
                        &raw mut label_gc,
                        label.as_ptr(),
                    );
                }
            }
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
unsafe fn window_tree_draw_window(
    mut data: *mut WindowTreeModeState,
    mut s: *mut Session,
    mut wl: *mut WinLink,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let winlink = &*wl;
    let window_pointer = winlink.window();
    let mut wp: *mut Pane = ptr::null_mut();
    let screen = &*ctx.screen;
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
    total = window_count_panes(window_pointer, 1 as i32);
    let mode_pane = &*(*data).pane();

    let model = mode_pane.model();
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
        if !((*data).hide_preview_this_pane != 0 && wp == (*data).pane()) {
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
    window_tree_border_cell(
        &raw mut gc,
        model
            .state()
            .options(mode_window.option_owner()),
        None,
    );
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
        if !((*data).hide_preview_this_pane != 0 && wp == (*data).pane()) {
            if r#loop == end {
                break;
            }
            if r#loop < start {
                r#loop = r#loop + 1;
            } else {
                let pane = &*wp;
                let pane_id = pane.id;
                let mut ft =
                    FormatTree::new(model, ptr::null_mut(), None, (FORMAT_PANE | pane_id.get()) as i32, 0);
                ft.defaults(ptr::null_mut(), s, wl, wp);
                let option_view = model
                    .state()
                    .options(OptionOwner::Pane(pane.model_key()));
                window_tree_border_cell(&raw mut gc, option_view, Some(&mut ft));
                memcpy(
                    &raw mut label_gc as *mut ::core::ffi::c_void,
                    &raw const grid_default_cell as *const ::core::ffi::c_void,
                    size_of::<Cell>(),
                );
                style_apply(
                    &mut label_gc,
                    option_view,
                    b"tree-mode-preview-style\0".as_ptr() as *const ::core::ffi::c_char,
                    ptr::from_mut(&mut *ft),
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
                let pane_key = pane.model_key();
                let format =
                    option_string(model.state(), OptionOwner::Pane(pane_key), b"tree-mode-preview-format");
                if !format.is_empty() {
                    let label = ft.expand(&format);
                    if !label.is_empty() {
                        let label = build_c_string_or_fatal(|value| value.bytes(&label));
                        window_tree_draw_label(
                            ctx,
                            cx + offset,
                            cy,
                            width,
                            sy,
                            &raw mut gc,
                            &raw mut label_gc,
                            label.as_ptr(),
                        );
                    }
                }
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
    core: &CoreState,
    mut data: *mut WindowTreeModeState,
    item: *mut WindowTreeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut Screen = ctx.screen;
    let mut sp: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut k: u32 = 0;
    let mut lines: [*const *const ::core::ffi::c_char; 3] = [ptr::null(); 3];
    let mut count: [u32; 3] = [0; 3];
    let mut n: u32 = 0 as u32;
    window_tree_pull_item(core, item, &raw mut sp, &raw mut wl, &raw mut wp);
    if sp.is_null() || wp.is_null() {
        return;
    }
    if (*item)
        .r#type
        .0
        == WindowTreeItemKind::WINDOW_TREE_PANE.0
    {
        lines[n as usize] = WINDOW_TREE_PANE_INFO_LINES.as_ptr();
        let c2rust_fresh0 = n;
        n = n + 1;
        count[c2rust_fresh0 as usize] =
            (size_of::<[*const ::core::ffi::c_char; 8]>() / size_of::<*const ::core::ffi::c_char>()) as u32;
    }
    if (*item)
        .r#type
        .0
        == WindowTreeItemKind::WINDOW_TREE_PANE.0
        || (*item)
            .r#type
            .0
            == WindowTreeItemKind::WINDOW_TREE_WINDOW.0
    {
        lines[n as usize] = WINDOW_TREE_WINDOW_INFO_LINES.as_ptr();
        let c2rust_fresh1 = n;
        n = n + 1;
        count[c2rust_fresh1 as usize] =
            (size_of::<[*const ::core::ffi::c_char; 6]>() / size_of::<*const ::core::ffi::c_char>()) as u32;
    }
    lines[n as usize] = WINDOW_TREE_SESSION_INFO_LINES.as_ptr();
    let c2rust_fresh2 = n;
    n = n + 1;
    count[c2rust_fresh2 as usize] =
        (size_of::<[*const ::core::ffi::c_char; 9]>() / size_of::<*const ::core::ffi::c_char>()) as u32;
    let mode_pane = &*(*data).pane();
    let core = mode_pane.model();
    let mode_window_pointer = mode_pane.window();
    let mode_window = &*mode_window_pointer;
    let options = core
        .state()
        .options(mode_window.option_owner());
    let mut ft = FormatTree::new(core, ptr::null_mut(), None, FORMAT_NONE, 0 as i32);
    ft.defaults(ptr::null_mut(), sp, wl, wp);
    i = 0 as u32;
    j = 0 as u32;
    while j < n {
        if j != 0 as u32 {
            if i == sy {
                break;
            }
            window_tree_border_cell(&raw mut gc, options, None);
            screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
            screen_write_hline(ctx, sx, 0 as i32, 0 as i32, BoxLines::BOX_LINES_DEFAULT, &raw mut gc);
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
            let format = c_bytes!(*lines[j as usize].offset(k as isize));
            let expanded = ft.expand(format);
            screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
            format_draw(&mut *ctx, &grid_default_cell, sx, &expanded, None, false);
            i = i + 1;
            k = k + 1;
        }
        if i == sy {
            break;
        }
        j = j + 1;
    }
    if sx > 14 as u32 && i < sy {
        window_tree_border_cell(&raw mut gc, options, None);
        screen_write_cursormove(ctx, Some(cx + 14), Some(cy + i), false);
        screen_write_vline(ctx, sy - i, 0 as i32, 0 as i32, &raw mut gc);
    }
}
unsafe fn window_tree_draw(
    core: &CoreState,
    data: *mut WindowTreeModeState,
    item: *mut WindowTreeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut sp: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    window_tree_pull_item(core, item, &raw mut sp, &raw mut wl, &raw mut wp);
    if wp.is_null() {
        return;
    }
    if (*data).preview_is_info != 0 {
        window_tree_draw_info(core, data, item, ctx, sx, sy);
        return;
    }
    match (*item).r#type {
        WindowTreeItemKind::WINDOW_TREE_SESSION => {
            window_tree_draw_session(data, sp, ctx, sx, sy);
        }
        WindowTreeItemKind::WINDOW_TREE_WINDOW => {
            window_tree_draw_window(data, sp, wl, ctx, sx, sy);
        }
        WindowTreeItemKind::WINDOW_TREE_PANE => {
            if (*data).hide_preview_this_pane == 0 || wp != (*data).pane() {
                screen_write_preview(ctx, &raw mut (*wp).base, sx, sy);
            }
        }
        WindowTreeItemKind::WINDOW_TREE_NONE | _ => {}
    };
}
unsafe fn window_tree_search(core: &CoreState, item: *mut WindowTreeItem, search: &BStr, mut icase: i32) -> i32 {
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut retval: i32 = 0;
    let search = build_c_string_or_fatal(|value| value.bytes(search));
    window_tree_pull_item(core, item, &raw mut s, &raw mut wl, &raw mut wp);
    match (*item).r#type {
        WindowTreeItemKind::WINDOW_TREE_NONE => return 0 as i32,
        WindowTreeItemKind::WINDOW_TREE_SESSION => {
            if s.is_null() {
                return 0 as i32;
            }
            let session_name = build_c_string_or_fatal(|value| value.bytes(&(*s).name));
            if icase != 0 {
                return !strcasestr(session_name.as_ptr(), search.as_ptr()).is_null() as i32;
            }
            return !strstr(session_name.as_ptr(), search.as_ptr()).is_null() as i32;
        }
        WindowTreeItemKind::WINDOW_TREE_WINDOW => {
            if s.is_null() || wl.is_null() {
                return 0 as i32;
            }
            let winlink = &*wl;
            let window_pointer = winlink.window();
            let window = &*window_pointer;
            let window_name = build_c_string_or_fatal(|value| value.bytes(&window.name));
            if icase != 0 {
                return !strcasestr(window_name.as_ptr(), search.as_ptr()).is_null() as i32;
            }
            return !strstr(window_name.as_ptr(), search.as_ptr()).is_null() as i32;
        }
        WindowTreeItemKind::WINDOW_TREE_PANE => {
            if !(s.is_null() || wl.is_null() || wp.is_null()) {
                let tty = build_c_string_or_fatal(|value| value.bytes(&(*wp).tty));
                cmd = osdep_get_name(
                    crate::mux::window::window_pane_fd(wp).unwrap_or(-1),
                    tty.as_ptr()
                        .cast_mut(),
                );
                if cmd.is_null() || *cmd as i32 == '\0' as i32 {
                    free(cmd as *mut ::core::ffi::c_void);
                    return 0 as i32;
                }
                if icase != 0 {
                    retval = !strcasestr(cmd, search.as_ptr()).is_null() as i32;
                } else {
                    retval = !strstr(cmd, search.as_ptr()).is_null() as i32;
                }
                free(cmd as *mut ::core::ffi::c_void);
                return retval;
            }
        }
        _ => {}
    }
    return 0 as i32;
}
unsafe fn window_tree_get_key(
    core: &CoreState,
    data: &WindowTreeModeState,
    item: &WindowTreeItem,
    mut line: u32,
) -> Key {
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut key = Key::default();
    let mode_pane = &*data.pane();
    let mut ft = FormatTree::new(mode_pane.model(), ptr::null_mut(), None, FORMAT_NONE, 0 as i32);
    window_tree_pull_item(core, ptr::from_ref(item).cast_mut(), &raw mut s, &raw mut wl, &raw mut wp);
    if item
        .r#type
        .0
        == WindowTreeItemKind::WINDOW_TREE_SESSION.0
    {
        ft.defaults(ptr::null_mut(), s, ptr::null_mut(), ptr::null_mut());
    } else if item
        .r#type
        .0
        == WindowTreeItemKind::WINDOW_TREE_WINDOW.0
    {
        ft.defaults(ptr::null_mut(), s, wl, ptr::null_mut());
    } else {
        ft.defaults(ptr::null_mut(), s, wl, wp);
    }
    ft.add(b"line", |message| write!(message, "{line}"));
    let expanded = ft.expand(&data.key_format);
    key = match Key::from_name(&expanded) {
        Some(key) => key,
        None => Key::UNKNOWN,
    };
    key
}
unsafe fn window_tree_swap(
    core: &CoreState,
    cur: *mut WindowTreeItem,
    other: *mut WindowTreeItem,
    mut sort_crit: *mut SortCriteria,
) -> i32 {
    let mut cur_session: *mut Session = ptr::null_mut();
    let mut other_session: *mut Session = ptr::null_mut();
    let mut cur_winlink: *mut WinLink = ptr::null_mut();
    let mut other_winlink: *mut WinLink = ptr::null_mut();
    let mut cur_pane: *mut Pane = ptr::null_mut();
    let mut other_pane: *mut Pane = ptr::null_mut();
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
        != WindowTreeItemKind::WINDOW_TREE_WINDOW.0
    {
        return 0 as i32;
    }
    window_tree_pull_item(core, cur, &raw mut cur_session, &raw mut cur_winlink, &raw mut cur_pane);
    window_tree_pull_item(core, other, &raw mut other_session, &raw mut other_winlink, &raw mut other_pane);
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
fn window_tree_sort(sort: &mut SortCriteria) {
    sort.order_seq = WINDOW_TREE_ORDER_SEQUENCE
        .as_ptr()
        .cast_mut();
    if sort.order == SortOrder::SORT_END {
        sort.order = WINDOW_TREE_ORDER_SEQUENCE[0];
    }
}
const WINDOW_TREE_HELP_LINES: [*const ::core::ffi::c_char; 14] = [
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
fn window_tree_help(width: &mut u32, item: &mut *const ::core::ffi::c_char) -> *mut *const ::core::ffi::c_char {
    *width = 51;
    *item = c"item".as_ptr();
    WINDOW_TREE_HELP_LINES
        .as_ptr()
        .cast_mut()
}
unsafe fn window_tree_init(context: &mut ModeCtx<'_>, mut init: ModeInitArgs<'_>) -> bool {
    let wp = context.pane();
    let target = init
        .target
        .expect("tree mode requires a command target");
    let arguments = init
        .arguments
        .as_deref();
    let tree =
        ModeTree::new::<WindowTreeModeState>(context.id(), wp, arguments, WINDOW_TREE_MENU_ITEMS.as_ptr());
    let mut state = WindowTreeModeState {
        pane: ModePane::new(&*wp),
        tree: tree.clone(),
        format: BString::default(),
        key_format: BString::default(),
        command: BString::default(),
        squash_groups: 0,
        hide_preview_this_pane: 0,
        preview_is_info: 0,
        prompt_flags: 0,
        fs: FindState::default(),
        r#type: WindowTreeItemKind::WINDOW_TREE_NONE,
        offset: 0,
        left: 0,
        right: 0,
        start: 0,
        end: 0,
        each: 0,
    };
    let data = &raw mut state;
    if arguments.is_some_and(|arguments| arguments.flag_count(b's') != 0) {
        (*data).r#type = WindowTreeItemKind::WINDOW_TREE_SESSION;
    } else if arguments.is_some_and(|arguments| arguments.flag_count(b'w') != 0) {
        (*data).r#type = WindowTreeItemKind::WINDOW_TREE_WINDOW;
    } else {
        (*data).r#type = WindowTreeItemKind::WINDOW_TREE_PANE;
    }
    (*data).fs = *target;
    (*data).format = match arguments.and_then(|arguments| arguments.get(b'F')) {
        Some(format) => BString::from(format),
        None => BString::from(WINDOW_TREE_DEFAULT_FORMAT.to_bytes()),
    };
    (*data).key_format = match arguments.and_then(|arguments| arguments.get(b'K')) {
        Some(format) => BString::from(format),
        None => BString::from(WINDOW_TREE_DEFAULT_KEY_FORMAT.to_bytes()),
    };
    (*data).command = match arguments.and_then(|arguments| arguments.string(0)) {
        Some(command) => BString::from(command),
        None => BString::from(WINDOW_TREE_DEFAULT_COMMAND.to_bytes()),
    };
    (*data).squash_groups = (!arguments.is_some_and(|arguments| arguments.flag_count(b'G') != 0)) as i32;
    (*data).hide_preview_this_pane = arguments.is_some_and(|arguments| arguments.flag_count(b'h') != 0) as i32;
    if arguments.is_some_and(|arguments| arguments.flag_count(b'y') != 0) {
        (*data).prompt_flags = PROMPT_ACCEPT;
    }
    let state = context.install_state(state, false);
    let data = state.as_ptr();
    tree.zoom(arguments);
    tree.set_view_name(b"preview");
    tree.rebuild();
    tree.draw();
    (*data).r#type = WindowTreeItemKind::WINDOW_TREE_NONE;
    true
}

impl TreeMode for WindowTreeModeState {
    fn has_preview() -> bool {
        true
    }

    fn has_swap() -> bool {
        true
    }

    unsafe fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut u64,
        filter: Option<&BStr>,
    ) {
        let state = context.state::<WindowTreeModeState>();
        let mut snapshot = state
            .borrow()
            .callback_snapshot();
        window_tree_build(&raw mut snapshot, tree, ptr::from_mut(sort), ptr::from_mut(tag), filter);
    }

    unsafe fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        writer: &mut ScreenWriter<'_>,
        width: u32,
        height: u32,
    ) {
        let state = context.state::<WindowTreeModeState>();
        let mut snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.tree();
        window_tree_draw(
            context.core(),
            &raw mut snapshot,
            ptr::from_ref(&item).cast_mut(),
            writer,
            width,
            height,
        );
        state
            .borrow_mut()
            .copy_preview_from(&snapshot);
    }

    unsafe fn search(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        text: &BStr,
        icase: i32,
    ) -> Option<i32> {
        let item = item.tree();
        Some(window_tree_search(context.core(), ptr::from_ref(&item).cast_mut(), text, icase))
    }

    unsafe fn key(context: &mut ModeCtx<'_>, _tree: &ModeTree, item: TreeItem, line: u32) -> Option<Key> {
        let state = context.state::<WindowTreeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.tree();
        Some(window_tree_get_key(context.core(), &snapshot, &item, line))
    }

    unsafe fn swap(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        current: TreeItem,
        other: TreeItem,
        sort: &mut SortCriteria,
    ) -> Option<i32> {
        let current = current.tree();
        let other = other.tree();
        Some(window_tree_swap(
            context.core(),
            ptr::from_ref(&current).cast_mut(),
            ptr::from_ref(&other).cast_mut(),
            ptr::from_mut(sort),
        ))
    }

    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        window_tree_sort(sort);
    }

    fn help(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        width: &mut u32,
        item: &mut *const i8,
    ) -> Option<*mut *const i8> {
        Some(window_tree_help(width, item))
    }
}
unsafe fn window_tree_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let tree = context
        .state::<WindowTreeModeState>()
        .borrow()
        .tree
        .clone();
    tree.close();
}

unsafe fn window_tree_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<WindowTreeModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(sx, sy);
}

unsafe fn window_tree_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<WindowTreeModeState>();
    let tree = state
        .borrow()
        .tree
        .clone();
    tree.rebuild();
    tree.draw();
    let data = state.as_ptr();
    (*(*data).pane())
        .flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}

unsafe fn window_tree_get_target(
    core: &CoreState,
    item: *mut WindowTreeItem,
    target_state: &mut FindState,
) -> Option<CString> {
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    window_tree_pull_item(core, item, &raw mut s, &raw mut wl, &raw mut wp);
    let target = match (*item).r#type {
        WindowTreeItemKind::WINDOW_TREE_SESSION if !s.is_null() => {
            let session = &*s;
            Some(build_c_string_or_fatal(|value| {
                value.bytes(b"=");
                value.bytes(&session.name);
                value.bytes(b":");
            }))
        }
        WindowTreeItemKind::WINDOW_TREE_WINDOW if !s.is_null() && !wl.is_null() => {
            let session = &*s;
            let idx = (*wl).idx;
            Some(build_c_string_or_fatal(|value| {
                value.bytes(b"=");
                value.bytes(&session.name);
                write!(value, ":{idx}.");
            }))
        }
        WindowTreeItemKind::WINDOW_TREE_PANE if !s.is_null() && !wl.is_null() && !wp.is_null() => {
            let session = &*s;
            let idx = (*wl).idx;
            let id = (*wp)
                .id
                .get();
            Some(build_c_string_or_fatal(|value| {
                value.bytes(b"=");
                value.bytes(&session.name);
                write!(value, ":{idx}.%{id}");
            }))
        }
        _ => None,
    };
    if target.is_none() {
        cmd_find_clear_state(target_state, FindFlags::empty());
    } else {
        cmd_find_from_winlink_pane(target_state, wl, wp, FindFlags::empty());
    }
    target
}
unsafe fn window_tree_append_refresh(context: &mut ModeCtx<'_>, tree: &ModeTree, client: *mut Client) {
    let state = context.state::<WindowTreeModeState>();
    let pane = state
        .borrow()
        .pane
        .resolve();
    let core = (*pane)
        .model()
        .state();
    let tree = tree.clone();
    let callback = cmdq_get_callback(c"window_tree_command_done".as_ptr(), move |_item, _io| {
        tree.refresh_if_live();
        Ok(crate::command::cmd::CmdFlow::Normal)
    });
    core.append(client, callback);
}

unsafe fn window_tree_command_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: *mut Client,
    input: *const i8,
    _key: PromptKeyResult,
) -> PromptResult {
    if input.is_null() || *input == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let template = BString::from(c_bytes!(input));
    let core = context.core();
    tree.each_tagged(
        |item, client, _key| {
            let item = item.tree();
            let mut target = FindState::default();
            let name = window_tree_get_target(core, ptr::from_ref(&item).cast_mut(), &mut target);
            if let Some(name) = name.as_ref() {
                ModeTree::run_command(client, Some(&target), &template, name.as_bytes());
            }
        },
        client,
        Key::NONE,
        true,
    );
    window_tree_append_refresh(context, tree, client);
    PromptResult::PROMPT_CLOSE
}
unsafe fn window_tree_kill_each(core: &CoreState, item: *mut WindowTreeItem, _c: *mut Client, _key: Key) {
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    window_tree_pull_item(core, item, &raw mut s, &raw mut wl, &raw mut wp);
    match (*item).r#type {
        WindowTreeItemKind::WINDOW_TREE_SESSION => {
            if !s.is_null() {
                server_destroy_session(s);
                session_destroy(s, 1 as i32, b"window_tree_kill_each\0".as_ptr() as *const ::core::ffi::c_char);
            }
        }
        WindowTreeItemKind::WINDOW_TREE_WINDOW => {
            if !wl.is_null() {
                let winlink = &*wl;
                server_kill_window(winlink.window(), false);
            }
        }
        WindowTreeItemKind::WINDOW_TREE_PANE => {
            if !wp.is_null() {
                server_kill_pane(wp);
            }
        }
        WindowTreeItemKind::WINDOW_TREE_NONE | _ => {}
    };
}
unsafe fn window_tree_kill_current_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: *mut Client,
    input: *const i8,
    _key: PromptKeyResult,
) -> PromptResult {
    if input.is_null() || *input == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    if tolower(*input as u8 as i32) != 'y' as i32 || *input.add(1) != 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let item = tree
        .current_item()
        .tree();
    window_tree_kill_each(context.core(), ptr::from_ref(&item).cast_mut(), client, Key::NONE);
    server_renumber_all();
    window_tree_append_refresh(context, tree, client);
    PromptResult::PROMPT_CLOSE
}
unsafe fn window_tree_kill_tagged_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: *mut Client,
    input: *const i8,
    _key: PromptKeyResult,
) -> PromptResult {
    if input.is_null() || *input == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    if tolower(*input as u8 as i32) != 'y' as i32 || *input.add(1) != 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let core = context.core();
    tree.each_tagged(
        |item, client, key| {
            let item = item.tree();
            window_tree_kill_each(core, ptr::from_ref(&item).cast_mut(), client, key)
        },
        client,
        Key::NONE,
        true,
    );
    server_renumber_all();
    window_tree_append_refresh(context, tree, client);
    PromptResult::PROMPT_CLOSE
}

#[derive(Clone, Copy)]
enum WindowTreePromptAction {
    Command,
    KillCurrent,
    KillTagged,
}

fn window_tree_prompt_callback(
    action: WindowTreePromptAction,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: *mut Client,
    input: *const i8,
    key: PromptKeyResult,
) -> PromptResult {
    unsafe {
        match action {
            WindowTreePromptAction::Command => window_tree_command_callback(context, tree, client, input, key),
            WindowTreePromptAction::KillCurrent => {
                window_tree_kill_current_callback(context, tree, client, input, key)
            }
            WindowTreePromptAction::KillTagged => {
                window_tree_kill_tagged_callback(context, tree, client, input, key)
            }
        }
    }
}

unsafe fn window_tree_mouse(
    core: &CoreState,
    mut data: *mut WindowTreeModeState,
    tree: &ModeTree,
    mut key: Key,
    mut x: u32,
    mut item: *mut WindowTreeItem,
) -> Key {
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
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
    window_tree_pull_item(core, item, &raw mut s, &raw mut wl, &raw mut wp);
    if (*item)
        .r#type
        .0
        == WindowTreeItemKind::WINDOW_TREE_SESSION.0
    {
        if s.is_null() {
            return Key::NONE;
        }
        tree.expand_current();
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
            tree.set_current(wl.expose_provenance() as u64);
        }
        return Key::from_char('\r');
    }
    if (*item)
        .r#type
        .0
        == WindowTreeItemKind::WINDOW_TREE_WINDOW.0
    {
        if wl.is_null() {
            return Key::NONE;
        }
        tree.expand_current();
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
            tree.set_current(wp.expose_provenance() as u64);
        }
        return Key::from_char('\r');
    }
    return Key::NONE;
}
unsafe fn window_tree_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let client = context.client_pointer(arguments.client);
    let mut key = arguments.key;
    let mouse = arguments
        .mouse
        .map_or(ptr::null_mut(), ptr::from_mut);
    let state = context.state::<WindowTreeModeState>();
    let tree = state
        .borrow()
        .tree
        .clone();
    let data = state.as_ptr();
    let pane = context.pane();
    let mut target_state = FindState::default();
    let mut finished;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut idx: u32 = 0;
    let mut ns: *mut Session = ptr::null_mut();
    let mut nwl: *mut WinLink = ptr::null_mut();
    let mut nwp: *mut Pane = ptr::null_mut();
    let mut item = tree
        .current_item()
        .tree();
    finished = tree.key(client, &mut key, mouse.as_mut(), Some(&mut x), Some(&mut y));
    loop {
        let new_item = tree
            .current_item()
            .tree();
        if item != new_item {
            item = new_item;
            (*data).offset = 0;
        }
        if !(key.is_mouse() && !mouse.is_null()) {
            break;
        }
        key = window_tree_mouse(context.core(), data, &tree, key, x, ptr::from_ref(&item).cast_mut());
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
            tree.expand(session.expose_provenance() as u64);
            let winlink = mode_target.winlink();
            tree.expand(winlink.expose_provenance() as u64);
            if !tree.set_current(
                context
                    .pane()
                    .expose_provenance() as u64,
            ) {
                tree.set_current(winlink.expose_provenance() as u64);
            }
        }
        109 => {
            window_tree_pull_item(
                context.core(),
                ptr::from_ref(&item).cast_mut(),
                &raw mut ns,
                &raw mut nwl,
                &raw mut nwp,
            );
            server_set_marked(ns, nwl, nwp);
            tree.rebuild();
        }
        77 => {
            server_clear_marked();
            tree.rebuild();
        }
        105 => {
            (*data).preview_is_info = ((*data).preview_is_info == 0) as i32;
            if (*data).preview_is_info != 0 {
                tree.set_view_name(b"info");
            } else {
                tree.set_view_name(b"preview");
            }
        }
        120 => {
            window_tree_pull_item(
                context.core(),
                ptr::from_ref(&item).cast_mut(),
                &raw mut ns,
                &raw mut nwl,
                &raw mut nwp,
            );
            let prompt = match item.r#type {
                WindowTreeItemKind::WINDOW_TREE_SESSION if !ns.is_null() => {
                    let session = &*ns;
                    Some(build_c_string_or_fatal(|value| {
                        value.bytes(b"Kill session ");
                        value.bytes(&session.name);
                        value.bytes(b"? ");
                    }))
                }
                WindowTreeItemKind::WINDOW_TREE_WINDOW if !nwl.is_null() => {
                    let idx = (*nwl).idx;
                    Some(build_c_string_or_fatal(|value| write!(value, "Kill window {idx}? ")))
                }
                WindowTreeItemKind::WINDOW_TREE_PANE
                    if !nwp.is_null() && window_pane_index(nwp, &raw mut idx) == 0 =>
                {
                    Some(build_c_string_or_fatal(|value| write!(value, "Kill pane {idx}? ")))
                }
                _ => None,
            };
            if let Some(prompt) = prompt.as_ref() {
                tree.set_prompt(
                    client,
                    prompt.as_bytes(),
                    b"",
                    PromptKind::PROMPT_TYPE_COMMAND,
                    PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                    Box::new(|context, tree, client, input, key| {
                        window_tree_prompt_callback(
                            WindowTreePromptAction::KillCurrent,
                            context,
                            tree,
                            client,
                            input,
                            key,
                        )
                    }),
                );
            }
        }
        88 => {
            let tagged = tree.tagged_count();
            if tagged != 0 {
                let prompt = format!("Kill {tagged} tagged? ");
                tree.set_prompt(
                    client,
                    prompt.as_bytes(),
                    b"",
                    PromptKind::PROMPT_TYPE_COMMAND,
                    PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                    Box::new(|context, tree, client, input, key| {
                        window_tree_prompt_callback(
                            WindowTreePromptAction::KillTagged,
                            context,
                            tree,
                            client,
                            input,
                            key,
                        )
                    }),
                );
            }
        }
        58 => {
            let tagged = tree.tagged_count();
            let owned;
            let prompt: &[u8] = if tagged != 0 {
                owned = format!("({tagged} tagged) ");
                owned.as_bytes()
            } else {
                b"(current) "
            };
            tree.set_prompt(
                client,
                prompt,
                b"",
                PromptKind::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
                Box::new(|context, tree, client, input, key| {
                    window_tree_prompt_callback(
                        WindowTreePromptAction::Command,
                        context,
                        tree,
                        client,
                        input,
                        key,
                    )
                }),
            );
        }
        13 => {
            if let Some(name) =
                window_tree_get_target(context.core(), ptr::from_ref(&item).cast_mut(), &mut target_state)
            {
                ModeTree::run_command(client, None, &(*data).command, name.as_bytes());
            }
            finished = true;
        }
        _ => {}
    }
    if finished {
        window_pane_reset_mode(pane);
    } else {
        tree.draw();
        (*pane)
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
